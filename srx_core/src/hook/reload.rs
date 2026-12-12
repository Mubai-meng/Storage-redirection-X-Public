use crate::config::{SettingsHub, watcher};
use crate::platform::paths;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

const RUNTIME_CONFIG_EVENT_RELOAD_INTERVAL_MS: i64 = 100;

static LAST_RUNTIME_CONFIG_RELOAD_CHECK_MS: AtomicI64 = AtomicI64::new(i64::MIN / 2);
static HAS_PENDING_CONFIG_EVENT: AtomicBool = AtomicBool::new(false);
static IS_CHECKING_CONFIG: AtomicBool = AtomicBool::new(false);

pub(super) enum RuntimeReloadCheck {
    Skipped,
    Checked { did_reload: bool },
}

impl RuntimeReloadCheck {
    pub(super) fn did_reload(&self) -> bool {
        matches!(self, Self::Checked { did_reload: true })
    }
}

pub(super) fn force_after_disk_change() -> Option<bool> {
    SettingsHub::instance().reload_force()
}

pub(super) fn poll_or_check_throttled() -> RuntimeReloadCheck {
    if IS_CHECKING_CONFIG
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return RuntimeReloadCheck::Skipped;
    }
    let _check_guard = CheckGuard;
    if watcher::poll_changed() {
        HAS_PENDING_CONFIG_EVENT.store(true, Ordering::Release);
    }
    let now_ms = paths::monotonic_ms();
    let last_ms = LAST_RUNTIME_CONFIG_RELOAD_CHECK_MS.load(Ordering::Relaxed);
    let has_pending_event = HAS_PENDING_CONFIG_EVENT.load(Ordering::Acquire);
    if has_pending_event {
        if now_ms.saturating_sub(last_ms) < RUNTIME_CONFIG_EVENT_RELOAD_INTERVAL_MS {
            return RuntimeReloadCheck::Skipped;
        }
    } else if !watcher::should_fallback_poll() {
        return RuntimeReloadCheck::Skipped;
    }
    if LAST_RUNTIME_CONFIG_RELOAD_CHECK_MS
        .compare_exchange(last_ms, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return RuntimeReloadCheck::Skipped;
    }

    let did_reload = if HAS_PENDING_CONFIG_EVENT.swap(false, Ordering::AcqRel) {
        match force_after_disk_change() {
            Some(did_reload) => did_reload,
            None => {
                HAS_PENDING_CONFIG_EVENT.store(true, Ordering::Release);
                return RuntimeReloadCheck::Skipped;
            }
        }
    } else {
        SettingsHub::instance().reload_if_changed()
    };
    RuntimeReloadCheck::Checked { did_reload }
}

struct CheckGuard;

impl Drop for CheckGuard {
    fn drop(&mut self) {
        IS_CHECKING_CONFIG.store(false, Ordering::Release);
    }
}
