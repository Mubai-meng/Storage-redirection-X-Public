use super::super::stats::InterceptHub;
use super::types::{FILE_SCHEME_PREFIX, STORAGE_PREFIXES};
use crate::config::SettingsHub;
use crate::platform::ANDROID_USER_ID_OFFSET;
use crate::redirect::{
    CallerRealPathMatch, classify_path_by_caller_real_paths, policy, process_redirect_path,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};

const ROW_SUMMARY_LOG_STEP: u32 = 4096;
static THUMBNAIL_FILTER_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static EMPTY_TARGET_FILTER_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static MISSING_TARGET_FILTER_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static REWRITE_ROW_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static NEXT_QUERY_TOKEN: AtomicI64 = AtomicI64::new(1);

thread_local! {
    static PREPARED_QUERIES: RefCell<HashMap<i64, QueryCaller>> = RefCell::new(HashMap::new());
}

struct QueryCaller {
    uid: i32,
    config_version: u64,
    packages: Vec<String>,
    enabled_package: String,
}

impl QueryCaller {
    fn new(uid: i32) -> Self {
        let config_version = SettingsHub::instance().config_version();
        let packages = caller_packages(uid);
        let mut enabled = packages
            .iter()
            .filter(|package| SettingsHub::instance().should_redirect(package, uid));
        let enabled_package = match (enabled.next(), enabled.next()) {
            (Some(package), None) => package.clone(),
            _ => String::new(),
        };
        Self {
            uid,
            config_version,
            packages,
            enabled_package,
        }
    }

    fn resolve(&mut self, path: &str) -> String {
        if self.config_version != SettingsHub::instance().config_version() {
            *self = Self::new(self.uid);
        }
        if self.packages.len() == 1 {
            return self.packages[0].clone();
        }
        let inferred =
            SettingsHub::instance().resolve_redirect_package_by_path_for_user(self.uid, path);
        if !inferred.is_empty() {
            return inferred;
        }
        self.enabled_package.clone()
    }
}

pub(crate) fn prepare_cursor_query(caller_uid: i32) -> i64 {
    crate::hook::refresh_runtime_config_throttled();
    if caller_uid < 0 {
        return 0;
    }
    let token = NEXT_QUERY_TOKEN.fetch_add(1, Ordering::Relaxed);
    PREPARED_QUERIES.with(|queries| {
        queries
            .borrow_mut()
            .insert(token, QueryCaller::new(caller_uid));
    });
    token
}

pub(crate) fn finish_cursor_query(token: i64) {
    PREPARED_QUERIES.with(|queries| {
        queries.borrow_mut().remove(&token);
    });
}

pub(crate) fn rewrite_prepared_cursor_storage_path(
    token: i64,
    original_text: &str,
    preserve_missing_target: bool,
) -> Option<String> {
    crate::hook::refresh_runtime_config_throttled();
    let (path_text, _) = split_storage_path(original_text)?;
    let (caller_uid, caller_package) = PREPARED_QUERIES.with(|queries| {
        let mut queries = queries.borrow_mut();
        let caller = queries.get_mut(&token)?;
        Some((caller.uid, caller.resolve(path_text)))
    })?;
    rewrite_cursor_path_for_package(
        original_text,
        path_text,
        caller_uid,
        &caller_package,
        preserve_missing_target,
    )
}

// 路径命中重定向且目标不存在时返回空字符串，避免展示无效媒体行
pub(crate) fn rewrite_cursor_storage_path_for_caller(
    original_text: &str,
    caller_uid: i32,
    preserve_missing_target: bool,
) -> Option<String> {
    crate::hook::refresh_runtime_config_throttled();
    if caller_uid < 0 {
        return None;
    }
    let (path_text, _) = split_storage_path(original_text)?;
    let caller_package = resolve_caller_package(caller_uid, path_text);
    rewrite_cursor_path_for_package(
        original_text,
        path_text,
        caller_uid,
        &caller_package,
        preserve_missing_target,
    )
}

fn rewrite_cursor_path_for_package(
    original_text: &str,
    path_text: &str,
    caller_uid: i32,
    caller_package: &str,
    preserve_missing_target: bool,
) -> Option<String> {
    if caller_package.is_empty() {
        return None;
    }
    let caller_match = classify_path_by_caller_real_paths(path_text, caller_package, caller_uid);
    // 不可访问目录的真实条目没有可用副本，查询结果一律隐藏
    if matches!(caller_match, CallerRealPathMatch::Denied) {
        sample_row_log(
            "denied",
            path_text,
            "",
            original_text.starts_with(FILE_SCHEME_PREFIX),
            true,
        );
        return Some(String::new());
    }
    // 只读目录的真实条目在沙盒中没有副本，不能当作缺失目标隐藏
    let can_hide_rows =
        !preserve_missing_target && !matches!(caller_match, CallerRealPathMatch::ReadOnly);
    with_caller(caller_package, caller_uid, || {
        rewrite_cursor_storage_path_with_mode(original_text, can_hide_rows)
    })
}

// 创建或扫描时按调用方求实际落盘路径，不要求目标已存在；caller_uid 未知时按重定向落点反推应用
pub(crate) fn resolve_redirect_target_for_caller(path: &str, caller_uid: i32) -> Option<String> {
    crate::hook::refresh_runtime_config_throttled();
    let (caller_package, caller_uid) = if caller_uid >= 0 {
        (resolve_caller_package(caller_uid, path), caller_uid)
    } else {
        infer_caller_by_mapping_path(path)?
    };
    if caller_package.is_empty() {
        return None;
    }
    let hub = InterceptHub::instance();
    let decision = with_caller(&caller_package, caller_uid, || {
        process_redirect_path(hub, path)
    });
    // 只接受映射到公共目录的结果；回落到应用私有沙盒时不改索引，保持原有隐藏行为
    if !decision.is_redirect()
        || decision.new_path.is_empty()
        || decision.new_path.contains("/Android/")
    {
        return None;
    }
    Some(decision.new_path)
}

// 只读保护只针对真实已有文件，不可访问保护不受存在性和监视开关影响。
pub(crate) fn access_mode_for_caller(path: &str, caller_uid: i32, check_readonly: bool) -> i32 {
    crate::hook::refresh_runtime_config_throttled();
    if caller_uid < 0 {
        return 0;
    }
    let caller_package = resolve_caller_package(caller_uid, path);
    if caller_package.is_empty() {
        return 0;
    }
    match classify_path_by_caller_real_paths(path, &caller_package, caller_uid) {
        CallerRealPathMatch::Denied => return 2,
        CallerRealPathMatch::ReadOnly if check_readonly => {}
        _ => return 0,
    }
    // 命中映射时写入改到公共目录，不受只读限制
    let hub = InterceptHub::instance();
    let decision = with_caller(&caller_package, caller_uid, || {
        process_redirect_path(hub, path)
    });
    if decision.is_redirect() && !decision.new_path.contains("/Android/") {
        return 0;
    }
    i32::from(path_exists_by_syscall(path))
}

// 旧扫描广播没有发送方身份，只接受唯一命中映射请求路径的应用，并换算到本进程所在用户
fn infer_caller_by_mapping_path(path: &str) -> Option<(String, i32)> {
    let self_uid = unsafe { libc::getuid() } as i32;
    let package = SettingsHub::instance().resolve_redirect_package_by_path_for_user(self_uid, path);
    let package_uid = policy::get_uid_for_package(&package);
    if package_uid < 0 {
        return None;
    }
    let user_base = self_uid - self_uid % ANDROID_USER_ID_OFFSET;
    Some((package, user_base + package_uid % ANDROID_USER_ID_OFFSET))
}

struct CallerScope {
    package: String,
    uid: i32,
}

impl Drop for CallerScope {
    fn drop(&mut self) {
        crate::hook::context::swap_current_caller_package(std::mem::take(&mut self.package));
        crate::hook::context::set_current_caller_uid(self.uid);
    }
}

fn with_caller<T>(caller_package: &str, caller_uid: i32, f: impl FnOnce() -> T) -> T {
    let _scope = CallerScope {
        package: crate::hook::context::swap_current_caller_package(caller_package.to_string()),
        uid: crate::hook::context::get_current_caller_uid(),
    };
    crate::hook::context::set_current_caller_uid(caller_uid);
    f()
}

fn rewrite_cursor_storage_path_with_mode(
    original_text: &str,
    can_hide_rows: bool,
) -> Option<String> {
    let hub = InterceptHub::instance();
    rewrite_cursor_storage_path_inner(original_text, can_hide_rows, |path_text| {
        process_redirect_path(hub, path_text)
    })
}

fn rewrite_cursor_storage_path_inner<F>(
    original_text: &str,
    can_hide_rows: bool,
    decide: F,
) -> Option<String>
where
    F: FnOnce(&str) -> crate::redirect::RedirectDecision,
{
    let (path_text, has_file_scheme) = split_storage_path(original_text)?;
    if path_text.is_empty() {
        return None;
    }
    // MediaStore 缩略图缓存条目指向 FUSE 内部路径，重定向后不可达
    if path_text.contains("/.thumbnails/") {
        if can_hide_rows {
            sample_row_log("thumbnails", path_text, "", has_file_scheme, true);
            return Some(String::new());
        }
        return None;
    }

    let decision = decide(path_text);
    if !decision.is_redirect() {
        return None;
    }
    if decision.new_path.is_empty() {
        if can_hide_rows {
            sample_row_log("empty_target", path_text, "", has_file_scheme, true);
            return Some(String::new());
        }
        return None;
    }
    if path_exists_by_syscall(&decision.new_path) {
        let rewritten = if has_file_scheme {
            format!("{}{}", FILE_SCHEME_PREFIX, decision.new_path)
        } else {
            decision.new_path
        };
        sample_row_log("rewrite", path_text, &rewritten, has_file_scheme, false);
        return Some(rewritten);
    }
    if can_hide_rows {
        sample_row_log(
            "missing_target",
            path_text,
            &decision.new_path,
            has_file_scheme,
            true,
        );
        return Some(String::new());
    }
    None
}

fn caller_packages(caller_uid: i32) -> Vec<String> {
    let mut packages = policy::get_packages_for_uid(caller_uid);
    if packages.is_empty() {
        policy::refresh_shared_uid_cache_on_miss();
        packages = policy::get_packages_for_uid(caller_uid);
    }
    packages.retain(|pkg| !pkg.is_empty() && !policy::is_system_writer_package(pkg));
    packages
}

fn resolve_caller_package(caller_uid: i32, path_text: &str) -> String {
    let packages = caller_packages(caller_uid);
    if packages.len() == 1 {
        return packages[0].clone();
    }
    let inferred =
        SettingsHub::instance().resolve_redirect_package_by_path_for_user(caller_uid, path_text);
    if !inferred.is_empty() {
        return inferred;
    }
    let mut enabled = packages
        .into_iter()
        .filter(|pkg| SettingsHub::instance().should_redirect(pkg, caller_uid))
        .collect::<Vec<_>>();
    if enabled.len() == 1 {
        return enabled.remove(0);
    }
    String::new()
}

// 通过 syscall 检查路径是否存在，避免走 Hook 链路
fn path_exists_by_syscall(path: &str) -> bool {
    let Ok(c_path) = CString::new(path) else {
        return false;
    };

    let ret = unsafe {
        libc::syscall(
            libc::SYS_faccessat,
            libc::AT_FDCWD,
            c_path.as_ptr(),
            libc::F_OK,
            0,
        ) as libc::c_int
    };
    ret == 0
}

// 高并发查询只保留摘要样本，避免 running.log 被游标重写刷满
pub(super) fn sample_row_log(
    reason: &str,
    before: &str,
    after: &str,
    has_file_scheme: bool,
    is_filter: bool,
) {
    let count = row_reason_counter(reason, is_filter).fetch_add(1, Ordering::Relaxed) + 1;
    if !should_log_row_summary(count) {
        return;
    }

    let hub = InterceptHub::instance();
    if is_filter {
        log::debug!(
            "row summary filter reason={} caller={} uid={} count={} sample_path={} sample_target={} file_scheme={}",
            reason,
            hub.get_current_caller_package(),
            hub.get_current_caller_uid(),
            count,
            before,
            if after.is_empty() { "empty" } else { after },
            has_file_scheme
        );
    } else {
        log::debug!(
            "row summary rewrite reason={} caller={} uid={} count={} sample_from={} sample_to={} file_scheme={}",
            reason,
            hub.get_current_caller_package(),
            hub.get_current_caller_uid(),
            count,
            before,
            after,
            has_file_scheme
        );
    }
}

fn row_reason_counter(reason: &str, is_filter: bool) -> &'static AtomicU32 {
    match (is_filter, reason) {
        (true, "thumbnails") => &THUMBNAIL_FILTER_LOG_COUNT,
        (true, "empty_target") => &EMPTY_TARGET_FILTER_LOG_COUNT,
        (true, "missing_target") => &MISSING_TARGET_FILTER_LOG_COUNT,
        (false, _) => &REWRITE_ROW_LOG_COUNT,
        (true, _) => &MISSING_TARGET_FILTER_LOG_COUNT,
    }
}

fn should_log_row_summary(count: u32) -> bool {
    count == 1 || count.is_multiple_of(ROW_SUMMARY_LOG_STEP)
}

fn split_storage_path(text: &str) -> Option<(&str, bool)> {
    if text.is_empty() {
        return None;
    }

    if let Some(path_text) = text.strip_prefix(FILE_SCHEME_PREFIX)
        && STORAGE_PREFIXES
            .iter()
            .any(|prefix| path_text.starts_with(prefix))
    {
        return Some((path_text, true));
    }

    if STORAGE_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        return Some((text, false));
    }
    None
}
