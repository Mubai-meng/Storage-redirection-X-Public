use crate::platform::paths;
use libc::{
    IN_CLOSE_WRITE, IN_CREATE, IN_DELETE, IN_DELETE_SELF, IN_MOVE_SELF, IN_MOVED_FROM, IN_MOVED_TO,
    c_int, inotify_add_watch, inotify_event, inotify_init1,
};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};

const EVENT_MASK: u32 = IN_CREATE
    | IN_DELETE
    | IN_CLOSE_WRITE
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_DELETE_SELF
    | IN_MOVE_SELF;
const FALLBACK_POLL_INTERVAL_MS: i64 = 500;
const RECONCILE_INTERVAL_MS: i64 = 30_000;

static INOTIFY_FD: AtomicI32 = AtomicI32::new(-1);
static FALLBACK_POLL_ENABLED: AtomicBool = AtomicBool::new(false);
static LAST_FALLBACK_POLL_MS: AtomicI64 = AtomicI64::new(0);

// pre_app_specialize 阶段保留 root 权限，fd 随后由 Zygisk exempt。
pub fn init(config_dir: &str) -> i32 {
    LAST_FALLBACK_POLL_MS.store(paths::monotonic_ms(), Ordering::Relaxed);
    let fd = unsafe { inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        FALLBACK_POLL_ENABLED.store(true, Ordering::Release);
        log::warn!("inotify init failed");
        return -1;
    }

    let mut fallback_poll_enabled = false;
    if !add_watch(fd, config_dir) {
        fallback_poll_enabled = true;
        log::warn!("watch config dir failed {}", config_dir);
    }

    let apps_dir = format!("{}/apps", config_dir);
    if !add_watch(fd, &apps_dir) {
        fallback_poll_enabled = true;
        log::debug!("apps dir missing or unwatchable");
    }

    INOTIFY_FD.store(fd, Ordering::Release);
    FALLBACK_POLL_ENABLED.store(fallback_poll_enabled, Ordering::Release);
    log::info!("config watcher ready fd={}", fd);
    fd
}

pub fn poll_changed() -> bool {
    let fd = INOTIFY_FD.load(Ordering::Acquire);
    if fd < 0 {
        return false;
    }

    let mut buf = [0u8; 4096];
    let mut changed = false;
    loop {
        let len = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if len <= 0 {
            if len == 0
                || (len < 0
                    && !matches!(unsafe { *libc::__errno() }, libc::EAGAIN | libc::EINTR))
            {
                enable_fallback_poll();
            }
            return changed;
        }
        let mut offset = 0;
        while offset + std::mem::size_of::<inotify_event>() <= len as usize {
            let event = unsafe {
                std::ptr::read_unaligned(buf.as_ptr().add(offset).cast::<inotify_event>())
            };
            let name_offset = offset + std::mem::size_of::<inotify_event>();
            let event_end = name_offset + event.len as usize;
            if event_end > len as usize {
                enable_fallback_poll();
                return true;
            }
            if event.mask
                & (libc::IN_Q_OVERFLOW | libc::IN_IGNORED | IN_DELETE_SELF | IN_MOVE_SELF)
                != 0
            {
                enable_fallback_poll();
                changed = true;
            } else if is_config_event(&event, &buf[name_offset..event_end]) {
                changed = true;
            }
            offset = event_end;
        }
    }
}

pub fn enable_fallback_poll() {
    FALLBACK_POLL_ENABLED.store(true, Ordering::Release);
}

pub(crate) fn should_fallback_poll() -> bool {
    let interval_ms = if FALLBACK_POLL_ENABLED.load(Ordering::Acquire)
        || INOTIFY_FD.load(Ordering::Acquire) < 0
    {
        FALLBACK_POLL_INTERVAL_MS
    } else {
        RECONCILE_INTERVAL_MS
    };
    let now_ms = paths::monotonic_ms();
    let last_ms = LAST_FALLBACK_POLL_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last_ms) < interval_ms {
        return false;
    }

    LAST_FALLBACK_POLL_MS
        .compare_exchange(last_ms, now_ms, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
}

fn add_watch(fd: c_int, path: &str) -> bool {
    let Ok(c_path) = CString::new(path) else {
        return false;
    };
    let wd = unsafe { inotify_add_watch(fd, c_path.as_ptr(), EVENT_MASK) };
    wd >= 0
}

fn is_config_event(event: &inotify_event, name: &[u8]) -> bool {
    let name = std::str::from_utf8(name)
        .unwrap_or("")
        .trim_end_matches('\0');
    if event.mask & libc::IN_ISDIR != 0 {
        if name == "apps" {
            enable_fallback_poll();
            return true;
        }
        return false;
    }
    name.is_empty() || name.ends_with(".json")
}
