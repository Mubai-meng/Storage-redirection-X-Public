// 系统代写与共享 UID 策略
use crate::platform::module_paths::{
    MODULE_SYSTEM_PACKAGES_FILE, MODULE_SYSTEM_WRITER_UIDS_FILE, SHARED_SYSTEM_PACKAGES_FILE,
    SHARED_SYSTEM_WRITER_UIDS_FILE,
};
use crate::platform::paths;
use once_cell::sync::Lazy;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::sync::{Mutex, RwLock};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::UNIX_EPOCH;

const MEDIA_PROVIDER_GOOGLE: &str = "com.google.android.providers.media.module";
const MEDIA_PROVIDER_AOSP: &str = "com.android.providers.media.module";
const MEDIA_PROVIDER_LEGACY: &str = "com.android.providers.media";
const DOWNLOAD_PROVIDER: &str = "com.android.providers.downloads";
const DOWNLOAD_PROVIDER_UI: &str = "com.android.providers.downloads.ui";
const EXTERNAL_STORAGE_PROVIDER: &str = "com.android.externalstorage";
const MTP_PACKAGE: &str = "com.android.mtp";
const UID_MISS_REFRESH_INTERVAL_MS: i64 = 250;
const SYSTEM_WRITER_UID_FILE_CANDIDATES: [&str; 2] = [
    SHARED_SYSTEM_WRITER_UIDS_FILE,
    MODULE_SYSTEM_WRITER_UIDS_FILE,
];
const SYSTEM_PACKAGE_FILE_CANDIDATES: [&str; 2] =
    [SHARED_SYSTEM_PACKAGES_FILE, MODULE_SYSTEM_PACKAGES_FILE];

#[derive(Default)]
struct SystemPackageState {
    packages: HashSet<String>,
    last_fingerprint: u64,
}

static SYSTEM_PACKAGES: Lazy<RwLock<SystemPackageState>> = Lazy::new(|| {
    RwLock::new(load_system_packages(compute_file_fingerprint(
        &SYSTEM_PACKAGE_FILE_CANDIDATES,
    )))
});

#[derive(Default)]
struct SharedUidState {
    uid_by_package: HashMap<String, i32>,
    packages_by_uid: HashMap<i32, Vec<String>>,
    system_writer_shared_uids: HashSet<i32>,
    last_fingerprint: u64,
    generation: u64,
}

static NEXT_UID_MISS_REFRESH_MS: AtomicI64 = AtomicI64::new(0);
static SHARED_UID_STATE: Lazy<Mutex<SharedUidState>> = Lazy::new(|| {
    let state = load_shared_uid_cache(compute_file_fingerprint(&SYSTEM_WRITER_UID_FILE_CANDIDATES));
    NEXT_UID_MISS_REFRESH_MS.store(
        paths::monotonic_ms() + UID_MISS_REFRESH_INTERVAL_MS,
        Ordering::Relaxed,
    );
    Mutex::new(state)
});

pub fn is_system_writer_package(package_name: &str) -> bool {
    is_system_writer_candidate(package_name)
}

pub fn is_media_provider_package(package_name: &str) -> bool {
    is_media_provider_candidate(package_name)
}

// 媒体链路中间进程：MediaProvider、代写 provider/service，以及系统文件/照片选择 UI。
pub fn is_media_intermediate_package(package_name: &str) -> bool {
    if package_name.is_empty() {
        return false;
    }

    if is_media_provider_candidate(package_name) {
        return true;
    }

    package_name == DOWNLOAD_PROVIDER
        || package_name == MTP_PACKAGE
        || package_name == EXTERNAL_STORAGE_PROVIDER
        || is_file_monitor_ui_package(package_name)
}

pub fn is_file_monitor_ui_package(package_name: &str) -> bool {
    if package_name.is_empty() {
        return false;
    }

    let normalized = package_name.to_ascii_lowercase();
    normalized == DOWNLOAD_PROVIDER_UI
        || normalized.contains(".documentsui")
        || normalized.contains(".photopicker")
        || normalized.contains(".filemanager")
        || normalized.contains("fileexplorer")
        || normalized.ends_with(".myfiles")
}

pub fn get_system_writer_name(_package_name: &str) -> &'static str {
    "MediaProvider"
}

// 显式刷新保持即时检查，安装与配置刷新不受缺失查询的冷却时间影响。
pub fn refresh_shared_uid_cache() {
    refresh_system_packages_cache();
    loop {
        let (last_fingerprint, generation) = {
            let state = SHARED_UID_STATE
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            (state.last_fingerprint, state.generation)
        };
        let fingerprint = compute_file_fingerprint(&SYSTEM_WRITER_UID_FILE_CANDIDATES);
        if fingerprint == last_fingerprint {
            return;
        }
        let mut refreshed = load_shared_uid_cache(fingerprint);
        let previous = {
            let mut state = SHARED_UID_STATE
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            if state.generation != generation {
                if state.last_fingerprint == fingerprint {
                    return;
                }
                continue;
            }
            refreshed.generation = generation.wrapping_add(1);
            std::mem::replace(&mut *state, refreshed)
        };
        drop(previous);
        return;
    }
}

pub fn refresh_shared_uid_cache_on_miss() {
    Lazy::force(&SHARED_UID_STATE);
    let now = paths::monotonic_ms();
    let next_refresh = NEXT_UID_MISS_REFRESH_MS.load(Ordering::Relaxed);
    if now < next_refresh
        || NEXT_UID_MISS_REFRESH_MS
            .compare_exchange(
                next_refresh,
                now + UID_MISS_REFRESH_INTERVAL_MS,
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_err()
    {
        return;
    }
    refresh_shared_uid_cache();
}

pub fn get_shared_group_members(package_name: &str) -> Vec<String> {
    let state = SHARED_UID_STATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let Some(uid) = state.uid_by_package.get(package_name) else {
        return vec![];
    };
    if !is_shared_uid(*uid, &state.packages_by_uid) {
        return vec![];
    }
    state.packages_by_uid.get(uid).cloned().unwrap_or_default()
}

pub fn is_shared_group_package(package_name: &str) -> bool {
    let state = SHARED_UID_STATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let Some(uid) = state.uid_by_package.get(package_name) else {
        return false;
    };
    is_shared_uid(*uid, &state.packages_by_uid)
}

pub fn get_packages_for_uid(uid: i32) -> Vec<String> {
    if uid < 0 {
        return vec![];
    }
    let state = SHARED_UID_STATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    state.packages_by_uid.get(&uid).cloned().unwrap_or_default()
}

pub fn get_uid_for_package(package_name: &str) -> i32 {
    if package_name.is_empty() {
        return -1;
    }
    let state = SHARED_UID_STATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    state
        .uid_by_package
        .get(package_name)
        .copied()
        .unwrap_or(-1)
}

pub fn is_shared_uid_process(uid: i32) -> bool {
    if uid < 0 {
        return false;
    }
    let state = SHARED_UID_STATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    state.system_writer_shared_uids.contains(&uid)
}

// 系统应用默认关闭沙盒兜底，包列表由模块脚本在开机与刷新 UID 映射时写出。
pub fn is_system_package(package_name: &str) -> bool {
    if package_name.is_empty() {
        return false;
    }
    let state = SYSTEM_PACKAGES
        .read()
        .unwrap_or_else(|err| err.into_inner());
    state.packages.contains(package_name)
}

fn refresh_system_packages_cache() {
    let fingerprint = compute_file_fingerprint(&SYSTEM_PACKAGE_FILE_CANDIDATES);
    let mut state = SYSTEM_PACKAGES
        .write()
        .unwrap_or_else(|err| err.into_inner());
    if state.last_fingerprint != fingerprint {
        *state = load_system_packages(fingerprint);
    }
}

fn load_system_packages(fingerprint: u64) -> SystemPackageState {
    let file = SYSTEM_PACKAGE_FILE_CANDIDATES
        .iter()
        .find_map(|path| File::open(path).ok());
    let Some(file) = file else {
        return SystemPackageState {
            last_fingerprint: fingerprint,
            ..SystemPackageState::default()
        };
    };
    let mut packages = HashSet::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let name = trim_ascii(&line);
        if name.is_empty() || name.starts_with('#') {
            continue;
        }
        packages.insert(name.to_string());
    }
    SystemPackageState {
        packages,
        last_fingerprint: fingerprint,
    }
}

fn is_media_provider_candidate(package_name: &str) -> bool {
    package_name == MEDIA_PROVIDER_GOOGLE
        || package_name == MEDIA_PROVIDER_AOSP
        || package_name == MEDIA_PROVIDER_LEGACY
}

// 仅 MediaProvider 是 FUSE 服务端，DP/MTP 作为客户端写入最终经过 MediaProvider
fn is_system_writer_candidate(package_name: &str) -> bool {
    is_media_provider_candidate(package_name)
}

fn trim_ascii(value: &str) -> String {
    let trimmed = value.trim_matches(|c| c == ' ' || c == '\t' || c == '\n' || c == '\r');
    trimmed.to_string()
}

// 格式: "包名:UID"
fn parse_line(line: &str) -> Option<(String, i32)> {
    let trimmed = trim_ascii(line);
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let separator = trimmed.find(':')?;
    let package_value = trim_ascii(&trimmed[..separator]);
    let uid_value = trim_ascii(&trimmed[separator + 1..]);
    if package_value.is_empty() || uid_value.is_empty() {
        return None;
    }

    if !uid_value.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    let uid = uid_value.parse::<i32>().ok()?;
    if uid < 0 {
        return None;
    }
    Some((package_value, uid))
}

fn is_shared_uid(uid: i32, packages_by_uid: &HashMap<i32, Vec<String>>) -> bool {
    packages_by_uid
        .get(&uid)
        .map(|packages| packages.len() >= 2)
        .unwrap_or(false)
}

// 基于首个存在文件的大小与 mtime
fn compute_file_fingerprint(candidates: &[&str]) -> u64 {
    for (index, path) in candidates.iter().enumerate() {
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        let size = meta.len();
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        return size ^ modified ^ ((index as u64 + 1) << 60);
    }
    0
}

fn load_shared_uid_cache(fingerprint: u64) -> SharedUidState {
    let file = SYSTEM_WRITER_UID_FILE_CANDIDATES
        .iter()
        .find_map(|path| File::open(path).ok());
    let Some(file) = file else {
        return SharedUidState {
            last_fingerprint: fingerprint,
            ..SharedUidState::default()
        };
    };

    let mut uid_by_package = HashMap::new();
    let mut packages_by_uid: HashMap<i32, Vec<String>> = HashMap::new();

    let reader = BufReader::new(file);
    for line in reader.lines().map_while(Result::ok) {
        let Some((package, uid)) = parse_line(&line) else {
            continue;
        };
        uid_by_package.insert(package.clone(), uid);
        packages_by_uid.entry(uid).or_default().push(package);
    }

    for packages in packages_by_uid.values_mut() {
        packages.sort();
        packages.dedup();
    }

    let mut system_writer_shared_uids = HashSet::new();
    for (uid, packages) in &packages_by_uid {
        if packages.len() < 2 {
            continue;
        }
        if packages.iter().any(|name| is_system_writer_candidate(name)) {
            system_writer_shared_uids.insert(*uid);
        }
    }

    SharedUidState {
        uid_by_package,
        packages_by_uid,
        system_writer_shared_uids,
        last_fingerprint: fingerprint,
        generation: 0,
    }
}
