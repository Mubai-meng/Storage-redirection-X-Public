use super::monitor;
use super::path::{is_storage_path_fast, resolve_dirfd_path, resolve_path_for_dirfd};
use super::stats::InterceptHub;
use crate::logging::should_log_sample;
use crate::platform::paths;
use crate::redirect::{RedirectAction, RedirectDecision};
use std::sync::atomic::{AtomicU64, Ordering};

const FAST_BYPASS_LOG_STEP: u64 = 2048;
const RELATIVE_BYPASS_LOG_STEP: u64 = 256;
const DIAG_LOG_STEP: u64 = 64;
const DIAG_IMPORTANT_LOG_STEP: u64 = 16;

static FAST_BYPASS_COUNT: AtomicU64 = AtomicU64::new(0);
static RELATIVE_BYPASS_COUNT: AtomicU64 = AtomicU64::new(0);
static DIAG_LOG_COUNT: AtomicU64 = AtomicU64::new(0);
static DIAG_IMPORTANT_LOG_COUNT: AtomicU64 = AtomicU64::new(0);
static REDIRECT_LOG_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOW_LOG_COUNT: AtomicU64 = AtomicU64::new(0);
static RENAME_LOG_COUNT: AtomicU64 = AtomicU64::new(0);

pub fn log_diag_path_event(hub: &InterceptHub, op_name: &str, stage: &str, path: &str, flags: i32) {
    if !log::log_enabled!(log::Level::Debug) || path.is_empty() || !is_storage_path_fast(path) {
        return;
    }

    let is_important =
        monitor::has_write_intent_flags(flags) || op_name == "unlink" || op_name == "rename";
    if is_important {
        if !should_log_sample(
            log::Level::Debug,
            &DIAG_IMPORTANT_LOG_COUNT,
            DIAG_IMPORTANT_LOG_STEP,
        ) {
            return;
        }
    } else if !should_log_sample(log::Level::Debug, &DIAG_LOG_COUNT, DIAG_LOG_STEP) {
        return;
    }

    if flags >= 0 {
        log::debug!(
            "diag path stage={} pkg={} op={} path={} flags=0x{:x}",
            stage,
            hub.get_package_name(),
            op_name,
            path,
            flags,
        );
    } else {
        log::debug!(
            "diag path stage={} pkg={} op={} path={}",
            stage,
            hub.get_package_name(),
            op_name,
            path,
        );
    }
}

pub fn log_diag_redirect_decision(
    hub: &InterceptHub,
    op_name: &str,
    from_path: &str,
    redirect_result: &RedirectDecision,
) {
    let is_redirected = matches!(redirect_result.action, RedirectAction::Redirect);
    let level = if is_redirected {
        log::Level::Info
    } else {
        log::Level::Debug
    };
    let counter = if is_redirected {
        &REDIRECT_LOG_COUNT
    } else {
        &ALLOW_LOG_COUNT
    };
    if !should_log_sample(level, counter, DIAG_LOG_STEP) {
        return;
    }

    if !from_path.is_empty()
        && !is_storage_path_fast(from_path)
        && !is_storage_path_fast(&redirect_result.new_path)
    {
        return;
    }

    let action_text = match redirect_result.action {
        RedirectAction::Redirect => "redirect",
        RedirectAction::Deny => "deny",
        RedirectAction::Allow => "allow",
    };
    let target_path = if redirect_result.new_path.is_empty() {
        "<none>"
    } else {
        redirect_result.new_path.as_str()
    };
    let safe_from = if from_path.is_empty() {
        "<null>"
    } else {
        from_path
    };
    log::log!(
        level,
        "diag redirect pkg={} op={} action={} from={} to={}",
        hub.get_package_name(),
        op_name,
        action_text,
        safe_from,
        target_path
    );
}

pub fn log_diag_rename_decision(
    hub: &InterceptHub,
    oldpath: &str,
    newpath: &str,
    final_oldpath: &str,
    final_newpath: &str,
) {
    let is_old_changed = !oldpath.is_empty() && oldpath != final_oldpath;
    let is_new_changed = !newpath.is_empty() && newpath != final_newpath;
    let level = if is_old_changed || is_new_changed {
        log::Level::Info
    } else {
        log::Level::Debug
    };
    if !should_log_sample(level, &RENAME_LOG_COUNT, DIAG_IMPORTANT_LOG_STEP) {
        return;
    }

    log::log!(
        level,
        "diag rename pkg={} old={} new={} final_old={} final_new={}",
        hub.get_package_name(),
        if oldpath.is_empty() {
            "<null>"
        } else {
            oldpath
        },
        if newpath.is_empty() {
            "<null>"
        } else {
            newpath
        },
        if final_oldpath.is_empty() {
            "<null>"
        } else {
            final_oldpath
        },
        if final_newpath.is_empty() {
            "<null>"
        } else {
            final_newpath
        },
    );
}

pub fn record_fast_bypass(op_name: &str, pathname: &str) {
    if !log::log_enabled!(log::Level::Debug) {
        return;
    }
    let current = FAST_BYPASS_COUNT
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1);
    if current == 1 || current.is_multiple_of(FAST_BYPASS_LOG_STEP) {
        let normalized = paths::normalize(pathname);
        let is_absolute = pathname.starts_with('/');
        let is_storage =
            !normalized.is_empty() && paths::starts_with(&normalized, "/storage/emulated/");
        log::debug!(
            "diag fast-bypass op={} n={} raw={} norm={} abs={} storage={}",
            op_name,
            current,
            if pathname.is_empty() {
                "<null>"
            } else {
                pathname
            },
            if normalized.is_empty() {
                "<empty>"
            } else {
                normalized.as_str()
            },
            is_absolute,
            is_storage
        );
    }
}

pub fn log_relative_path_bypass(
    hub: &InterceptHub,
    op_name: &str,
    dirfd: i32,
    pathname: &str,
    flags: i32,
) {
    if !log::log_enabled!(log::Level::Info) || pathname.is_empty() || pathname.starts_with('/') {
        return;
    }

    let current = RELATIVE_BYPASS_COUNT
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1);
    if !(current == 1 || current.is_multiple_of(RELATIVE_BYPASS_LOG_STEP)) {
        return;
    }

    let dirfd_path = resolve_dirfd_path(dirfd);
    let resolved_path = resolve_path_for_dirfd(dirfd, pathname);
    let is_storage =
        !resolved_path.is_empty() && paths::starts_with(&resolved_path, "/storage/emulated/");

    if flags >= 0 {
        log::info!(
            "diag rel-bypass pkg={} op={} n={} dirfd={} base={} rel={} resolved={} storage={} flags=0x{:x}",
            hub.get_package_name(),
            op_name,
            current,
            dirfd,
            if dirfd_path.is_empty() {
                "<empty>"
            } else {
                dirfd_path.as_str()
            },
            pathname,
            if resolved_path.is_empty() {
                "<empty>"
            } else {
                resolved_path.as_str()
            },
            is_storage,
            flags,
        );
    } else {
        log::info!(
            "diag rel-bypass pkg={} op={} n={} dirfd={} base={} rel={} resolved={} storage={}",
            hub.get_package_name(),
            op_name,
            current,
            dirfd,
            if dirfd_path.is_empty() {
                "<empty>"
            } else {
                dirfd_path.as_str()
            },
            pathname,
            if resolved_path.is_empty() {
                "<empty>"
            } else {
                resolved_path.as_str()
            },
            is_storage,
        );
    }
}
