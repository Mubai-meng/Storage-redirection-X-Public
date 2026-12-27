// 路径路由器：重定向决策核心，处理映射、允许列表、排除列表
mod matching;
mod perf;

use crate::domain::PathMapping;
use crate::platform::{self, paths};
use matching::{
    generate_redirected_path, is_blacklisted_path, map_path_to_target, matches_real_path,
};
use once_cell::sync::Lazy;
use perf::{log_router_perf, should_log_step};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const REDIRECT_LOG_STEP: u64 = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RedirectAction {
    Allow,
    Redirect,
    Deny,
}

#[derive(Clone)]
pub struct RedirectDecision {
    pub action: RedirectAction,
    pub new_path: String,
}

impl RedirectDecision {
    fn allow() -> Self {
        Self {
            action: RedirectAction::Allow,
            new_path: String::new(),
        }
    }

    fn deny() -> Self {
        Self {
            action: RedirectAction::Deny,
            new_path: String::new(),
        }
    }

    pub fn is_redirect(&self) -> bool {
        matches!(self.action, RedirectAction::Redirect)
    }

    pub fn is_denied(&self) -> bool {
        matches!(self.action, RedirectAction::Deny)
    }
}

struct RouterState {
    current_package: String,
    user_id: i32,
    storage_root: String,
    redirect_target: String,
    is_sandbox_enabled: bool,
    is_sandbox_default_enabled: bool,
    sandbox_paths: Vec<String>,
    allowed_real_paths: Vec<String>,
    excluded_real_paths: Vec<String>,
    denied_real_paths: Vec<String>,
    path_mappings: Vec<PathMapping>,
}

impl RouterState {
    fn new() -> Self {
        Self {
            current_package: String::new(),
            user_id: 0,
            storage_root: String::new(),
            redirect_target: String::new(),
            is_sandbox_enabled: true,
            is_sandbox_default_enabled: true,
            sandbox_paths: Vec::new(),
            allowed_real_paths: Vec::new(),
            excluded_real_paths: Vec::new(),
            denied_real_paths: Vec::new(),
            path_mappings: Vec::new(),
        }
    }
}

struct RouterStats {
    total_checks: AtomicU64,
    redirected: AtomicU64,
    allowed: AtomicU64,
}

impl RouterStats {
    fn new() -> Self {
        Self {
            total_checks: AtomicU64::new(0),
            redirected: AtomicU64::new(0),
            allowed: AtomicU64::new(0),
        }
    }
}

pub struct PathRouter {
    state: RwLock<RouterState>,
    stats: RouterStats,
    initialized: AtomicBool,
}

impl PathRouter {
    fn new() -> Self {
        Self {
            state: RwLock::new(RouterState::new()),
            stats: RouterStats::new(),
            initialized: AtomicBool::new(false),
        }
    }

    pub fn instance() -> &'static PathRouter {
        &PATH_ROUTER
    }

    // 幂等，只首调打印
    pub fn init(&self) -> bool {
        if self.initialized.load(Ordering::Relaxed) {
            return true;
        }
        log::info!("path router init");
        self.initialized.store(true, Ordering::Relaxed);
        true
    }

    // 配置重定向上下文：包名、允许/排除/不可访问路径与映射
    #[allow(clippy::too_many_arguments)]
    pub fn configure(
        &self,
        package_name: &str,
        app_uid: i32,
        redirect_target: &str,
        is_sandbox_enabled: bool,
        is_sandbox_default_enabled: bool,
        sandbox_paths: &[String],
        allowed_real_paths: &[String],
        excluded_real_paths: &[String],
        denied_real_paths: &[String],
        path_mappings: &[PathMapping],
    ) {
        let mut state = self.state.write().unwrap_or_else(|err| err.into_inner());
        state.current_package = package_name.to_string();
        state.user_id = platform::user_id_from_uid(app_uid);
        state.storage_root = format!("/storage/emulated/{}", state.user_id);
        state.redirect_target =
            paths::resolve_user_path(&paths::normalize(redirect_target), state.user_id);
        state.is_sandbox_enabled = is_sandbox_enabled;
        state.is_sandbox_default_enabled = is_sandbox_default_enabled;

        state.sandbox_paths =
            normalize_router_real_paths(sandbox_paths, state.user_id, &state.storage_root);
        state.allowed_real_paths =
            normalize_router_real_paths(allowed_real_paths, state.user_id, &state.storage_root);
        state.excluded_real_paths =
            normalize_router_real_paths(excluded_real_paths, state.user_id, &state.storage_root);
        state.denied_real_paths =
            normalize_router_real_paths(denied_real_paths, state.user_id, &state.storage_root);

        state.path_mappings.clear();
        for mapping in path_mappings {
            let current_path =
                paths::resolve_user_path(&paths::normalize(&mapping.request_path), state.user_id);
            let target_path =
                paths::resolve_user_path(&paths::normalize(&mapping.final_path), state.user_id);
            if paths::has_unsafe_segments(&current_path) || paths::has_unsafe_segments(&target_path)
            {
                continue;
            }
            if current_path.is_empty() || target_path.is_empty() {
                continue;
            }
            if current_path == state.storage_root || target_path == state.storage_root {
                continue;
            }
            if !paths::starts_with(&current_path, &format!("{}/", state.storage_root))
                || !paths::starts_with(&target_path, &format!("{}/", state.storage_root))
            {
                continue;
            }
            if current_path == target_path {
                continue;
            }
            state
                .path_mappings
                .push(PathMapping::new(current_path, target_path));
        }

        state.path_mappings.sort_by(|a, b| {
            if a.request_path.len() != b.request_path.len() {
                b.request_path.len().cmp(&a.request_path.len())
            } else {
                a.request_path.cmp(&b.request_path)
            }
        });
        state
            .path_mappings
            .dedup_by(|a, b| a.request_path == b.request_path);

        log::info!(
            "router cfg pkg={} user={} sandbox={} sandbox_default={} sandbox_paths={} allow={} excl={} deny={} map={}",
            state.current_package,
            state.user_id,
            state.is_sandbox_enabled,
            state.is_sandbox_default_enabled,
            state.sandbox_paths.len(),
            state.allowed_real_paths.len(),
            state.excluded_real_paths.len(),
            state.denied_real_paths.len(),
            state.path_mappings.len()
        );
    }

    // 对路径执行重定向决策：映射优先，其次允许列表，最后默认重定向
    pub fn process_path(&self, original_path: &str) -> RedirectDecision {
        let perf_started_ms = paths::monotonic_ms();
        self.stats.total_checks.fetch_add(1, Ordering::Relaxed);

        let normalized_started_ms = paths::monotonic_ms();
        let normalized = paths::normalize(original_path);
        let normalize_ms = paths::monotonic_ms().saturating_sub(normalized_started_ms);
        if normalized.is_empty() {
            self.stats.allowed.fetch_add(1, Ordering::Relaxed);
            let decision = RedirectDecision::allow();
            log_router_perf(
                "empty",
                original_path,
                &normalized,
                "",
                0,
                0,
                0,
                normalize_ms,
                0,
                0,
                0,
                perf_started_ms,
                &decision,
            );
            return decision;
        }

        if is_blacklisted_path(&normalized) {
            log::trace!("path blacklisted, skip: {}", normalized);
            self.stats.allowed.fetch_add(1, Ordering::Relaxed);
            let decision = RedirectDecision::allow();
            log_router_perf(
                "blacklist",
                original_path,
                &normalized,
                "",
                0,
                0,
                0,
                normalize_ms,
                0,
                0,
                0,
                perf_started_ms,
                &decision,
            );
            return decision;
        }

        if !paths::is_storage_path(&normalized) {
            self.stats.allowed.fetch_add(1, Ordering::Relaxed);
            let decision = RedirectDecision::allow();
            log_router_perf(
                "non_storage",
                original_path,
                &normalized,
                "",
                0,
                0,
                0,
                normalize_ms,
                0,
                0,
                0,
                perf_started_ms,
                &decision,
            );
            return decision;
        }

        let lock_started_ms = paths::monotonic_ms();
        let state = self.state.read().unwrap_or_else(|err| err.into_inner());
        let lock_ms = paths::monotonic_ms().saturating_sub(lock_started_ms);
        let resolved = paths::resolve_user_path(&normalized, state.user_id);
        let map_count = state.path_mappings.len();
        let allow_count = state.allowed_real_paths.len();
        let excl_count = state.excluded_real_paths.len();

        // 不可访问优先于映射与允许规则，由挂载层或文件 Hook 拒绝
        if matches_real_path(&state.denied_real_paths, &resolved, &state.storage_root) {
            let decision = RedirectDecision::deny();
            log_router_perf(
                "denied",
                original_path,
                &normalized,
                &resolved,
                map_count,
                allow_count,
                excl_count,
                normalize_ms,
                lock_ms,
                0,
                0,
                perf_started_ms,
                &decision,
            );
            return decision;
        }

        let map_started_ms = paths::monotonic_ms();
        if let Some(mapped) = map_path_to_target(&state.path_mappings, &resolved) {
            let map_ms = paths::monotonic_ms().saturating_sub(map_started_ms);
            self.stats.redirected.fetch_add(1, Ordering::Relaxed);
            log::debug!("map {} -> {}", resolved, mapped);
            let decision = RedirectDecision {
                action: RedirectAction::Redirect,
                new_path: mapped,
            };
            log_router_perf(
                "mapping",
                original_path,
                &normalized,
                &resolved,
                map_count,
                allow_count,
                excl_count,
                normalize_ms,
                lock_ms,
                map_ms,
                0,
                perf_started_ms,
                &decision,
            );
            return decision;
        }
        let map_ms = paths::monotonic_ms().saturating_sub(map_started_ms);

        let allow_started_ms = paths::monotonic_ms();
        if matches_real_path(&state.excluded_real_paths, &resolved, &state.storage_root) {
            let redirected =
                generate_redirected_path(&state.storage_root, &state.redirect_target, &resolved);
            let allow_ms = paths::monotonic_ms().saturating_sub(allow_started_ms);
            if redirected != resolved {
                let hit = self.stats.redirected.fetch_add(1, Ordering::Relaxed) + 1;
                if should_log_step(hit, REDIRECT_LOG_STEP) {
                    log::debug!("excl redirect count={} {} -> {}", hit, resolved, redirected);
                }
                let decision = RedirectDecision {
                    action: RedirectAction::Redirect,
                    new_path: redirected,
                };
                log_router_perf(
                    "excluded",
                    original_path,
                    &normalized,
                    &resolved,
                    map_count,
                    allow_count,
                    excl_count,
                    normalize_ms,
                    lock_ms,
                    map_ms,
                    allow_ms,
                    perf_started_ms,
                    &decision,
                );
                return decision;
            }
        }

        // 默认规则关闭时自定义沙盒路径优先于允许规则，确保挂载与 Hook 判定一致
        let is_sandbox_path_hit = state.is_sandbox_enabled
            && !state.is_sandbox_default_enabled
            && matches_real_path(&state.sandbox_paths, &resolved, &state.storage_root);
        if !is_sandbox_path_hit
            && matches_real_path(&state.allowed_real_paths, &resolved, &state.storage_root)
        {
            let allow_ms = paths::monotonic_ms().saturating_sub(allow_started_ms);
            self.stats.allowed.fetch_add(1, Ordering::Relaxed);
            let decision = RedirectDecision::allow();
            log_router_perf(
                "allowed",
                original_path,
                &normalized,
                &resolved,
                map_count,
                allow_count,
                excl_count,
                normalize_ms,
                lock_ms,
                map_ms,
                allow_ms,
                perf_started_ms,
                &decision,
            );
            return decision;
        }
        let allow_ms = paths::monotonic_ms().saturating_sub(allow_started_ms);

        let redirected =
            generate_redirected_path(&state.storage_root, &state.redirect_target, &resolved);
        let should_redirect = state.is_sandbox_enabled
            && (state.is_sandbox_default_enabled || is_sandbox_path_hit);
        if !should_redirect || redirected == resolved {
            self.stats.allowed.fetch_add(1, Ordering::Relaxed);
            let decision = RedirectDecision::allow();
            log_router_perf(
                if !state.is_sandbox_enabled {
                    "sandbox_off"
                } else if !state.is_sandbox_default_enabled && !is_sandbox_path_hit {
                    "sandbox_custom_miss"
                } else {
                    "same"
                },
                original_path,
                &normalized,
                &resolved,
                map_count,
                allow_count,
                excl_count,
                normalize_ms,
                lock_ms,
                map_ms,
                allow_ms,
                perf_started_ms,
                &decision,
            );
            return decision;
        }

        let hit = self.stats.redirected.fetch_add(1, Ordering::Relaxed) + 1;
        if should_log_step(hit, REDIRECT_LOG_STEP) {
            log::debug!("redirect count={} {} -> {}", hit, resolved, redirected);
        }
        let decision = RedirectDecision {
            action: RedirectAction::Redirect,
            new_path: redirected,
        };
        log_router_perf(
            "fallback",
            original_path,
            &normalized,
            &resolved,
            map_count,
            allow_count,
            excl_count,
            normalize_ms,
            lock_ms,
            map_ms,
            allow_ms,
            perf_started_ms,
            &decision,
        );
        decision
    }
}

fn normalize_router_real_paths(
    rules: &[String],
    user_id: i32,
    storage_root: &str,
) -> Vec<String> {
    let prefix = format!("{}/", storage_root);
    let mut resolved_paths = Vec::new();
    for rule in rules {
        let mut resolved = paths::normalize(rule);
        if paths::has_unsafe_segments(&resolved) {
            continue;
        }
        resolved = paths::resolve_user_path(&resolved, user_id);
        if resolved.is_empty()
            || resolved == storage_root
            || !paths::starts_with(&resolved, &prefix)
        {
            continue;
        }
        resolved_paths.push(resolved);
    }
    resolved_paths.sort();
    resolved_paths.dedup();
    resolved_paths
}

static PATH_ROUTER: Lazy<PathRouter> = Lazy::new(PathRouter::new);
