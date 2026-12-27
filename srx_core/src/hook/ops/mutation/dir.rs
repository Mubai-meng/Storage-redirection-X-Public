use crate::hook::diagnostic;
use crate::hook::path as path_utils;
use crate::hook::runtime;
use crate::hook::stats::InterceptHub;
use crate::hook::util::c_str_to_string;
use crate::redirect::{process_redirect_path, record_redirect_hit};
use libc::{AT_FDCWD, EACCES, c_char, c_int, c_void, mode_t};
use std::borrow::Cow;
use std::ffi::CString;

pub unsafe extern "C" fn hooked_mkdir(pathname: *const c_char, mode: mode_t) -> c_int {
    let self_ptr = hooked_mkdir as *mut c_void;
    runtime::with_hook_guard(
        || {
            runtime::call_prev(
                self_ptr,
                || libc::mkdir(pathname, mode),
                |prev| {
                    let f: unsafe extern "C" fn(*const c_char, mode_t) -> c_int =
                        std::mem::transmute(prev);
                    f(pathname, mode)
                },
            )
        },
        |hub| {
            hub.increment_mkdir_calls();
            handle_mkdir_like(hub, "mkdir", AT_FDCWD, pathname, mode, |call_path| {
                runtime::call_prev(
                    self_ptr,
                    || libc::mkdir(call_path, mode),
                    |prev| {
                        let f: unsafe extern "C" fn(*const c_char, mode_t) -> c_int =
                            std::mem::transmute(prev);
                        f(call_path, mode)
                    },
                )
            })
        },
    )
}

pub unsafe extern "C" fn hooked_mkdirat(
    dirfd: c_int,
    pathname: *const c_char,
    mode: mode_t,
) -> c_int {
    let self_ptr = hooked_mkdirat as *mut c_void;
    runtime::with_hook_guard(
        || {
            runtime::call_prev(
                self_ptr,
                || libc::mkdirat(dirfd, pathname, mode),
                |prev| {
                    let f: unsafe extern "C" fn(c_int, *const c_char, mode_t) -> c_int =
                        std::mem::transmute(prev);
                    f(dirfd, pathname, mode)
                },
            )
        },
        |hub| {
            hub.increment_mkdir_calls();
            handle_mkdir_like(hub, "mkdirat", dirfd, pathname, mode, |call_path| {
                runtime::call_prev(
                    self_ptr,
                    || libc::mkdirat(dirfd, call_path, mode),
                    |prev| {
                        let f: unsafe extern "C" fn(c_int, *const c_char, mode_t) -> c_int =
                            std::mem::transmute(prev);
                        f(dirfd, call_path, mode)
                    },
                )
            })
        },
    )
}

pub unsafe extern "C" fn hooked_unlink(pathname: *const c_char) -> c_int {
    let self_ptr = hooked_unlink as *mut c_void;
    runtime::with_hook_guard(
        || {
            runtime::call_prev(
                self_ptr,
                || libc::unlink(pathname),
                |prev| {
                    let f: unsafe extern "C" fn(*const c_char) -> c_int = std::mem::transmute(prev);
                    f(pathname)
                },
            )
        },
        |hub| {
            hub.increment_unlink_calls();
            handle_unlink_like(hub, "unlink", AT_FDCWD, pathname, -1, false, |call_path| {
                runtime::call_prev(
                    self_ptr,
                    || libc::unlink(call_path),
                    |prev| {
                        let f: unsafe extern "C" fn(*const c_char) -> c_int =
                            std::mem::transmute(prev);
                        f(call_path)
                    },
                )
            })
        },
    )
}

pub unsafe extern "C" fn hooked_unlinkat(
    dirfd: c_int,
    pathname: *const c_char,
    flags: c_int,
) -> c_int {
    let self_ptr = hooked_unlinkat as *mut c_void;
    let call_original = |call_path: *const c_char| -> c_int {
        runtime::call_prev(
            self_ptr,
            || unsafe { libc::syscall(libc::SYS_unlinkat, dirfd, call_path, flags) as c_int },
            |prev| {
                let f: unsafe extern "C" fn(c_int, *const c_char, c_int) -> c_int =
                    unsafe { std::mem::transmute(prev) };
                unsafe { f(dirfd, call_path, flags) }
            },
        )
    };

    runtime::with_hook_guard(
        || call_original(pathname),
        |hub| {
            hub.increment_unlink_calls();
            handle_unlink_like(hub, "unlinkat", dirfd, pathname, flags, true, call_original)
        },
    )
}

fn handle_mkdir_like<F>(
    hub: &InterceptHub,
    op_name: &str,
    dirfd: c_int,
    pathname: *const c_char,
    mode: mode_t,
    call_original: F,
) -> c_int
where
    F: FnOnce(*const c_char) -> c_int,
{
    if pathname.is_null() {
        return call_original(pathname);
    }

    let path_text = unsafe { c_str_to_string(pathname) };
    if path_text.is_empty() {
        return call_original(pathname);
    }

    let mut path_for_decision: Cow<'_, str> = Cow::Borrowed(path_text.as_str());
    if !path_text.starts_with('/') {
        diagnostic::log_relative_path_bypass(hub, op_name, dirfd, &path_text, mode as i32);
        let resolved = path_utils::resolve_path_for_dirfd(dirfd, &path_text);
        if resolved.is_empty() || !path_utils::is_relevant_storage_path(&resolved) {
            return call_original(pathname);
        }
        path_for_decision = Cow::Owned(resolved);
    }

    diagnostic::log_diag_path_event(
        hub,
        op_name,
        "input",
        path_for_decision.as_ref(),
        mode as i32,
    );

    if !path_utils::is_relevant_storage_path(path_for_decision.as_ref()) {
        diagnostic::record_fast_bypass(op_name, path_for_decision.as_ref());
        return call_original(pathname);
    }

    if runtime::should_resolve_caller_context(hub) {
        crate::hook::caller::update_caller_package_for_current_thread(hub);
    }
    let redirect_result = process_redirect_path(hub, path_for_decision.as_ref());
    diagnostic::log_diag_redirect_decision(
        hub,
        op_name,
        path_for_decision.as_ref(),
        &redirect_result,
    );

    if redirect_result.is_denied() {
        unsafe { *libc::__errno() = EACCES };
        return -1;
    }
    if redirect_result.is_redirect() {
        record_redirect_hit(
            hub,
            op_name,
            path_for_decision.as_ref(),
            &redirect_result.new_path,
        );
        runtime::ensure_redirect_parent_dirs(&redirect_result.new_path, mode);
        if let Ok(c_path) = CString::new(redirect_result.new_path.as_str()) {
            call_original(c_path.as_ptr())
        } else {
            call_original(pathname)
        }
    } else {
        call_original(pathname)
    }
}

fn handle_unlink_like<F>(
    hub: &InterceptHub,
    op_name: &str,
    dirfd: c_int,
    pathname: *const c_char,
    flags: i32,
    should_preserve_errno: bool,
    call_original: F,
) -> c_int
where
    F: FnOnce(*const c_char) -> c_int,
{
    if pathname.is_null() {
        return call_original(pathname);
    }

    let path_text = unsafe { c_str_to_string(pathname) };
    if path_text.is_empty() || !path_text.starts_with('/') {
        diagnostic::log_relative_path_bypass(hub, op_name, dirfd, &path_text, flags);
        return call_original(pathname);
    }

    diagnostic::log_diag_path_event(hub, op_name, "input", &path_text, flags);

    if !path_utils::is_relevant_storage_path(&path_text) {
        diagnostic::record_fast_bypass(op_name, &path_text);
        return call_original(pathname);
    }

    if runtime::should_resolve_caller_context(hub) {
        crate::hook::caller::update_caller_package_for_current_thread(hub);
    }
    let redirect_result = process_redirect_path(hub, &path_text);
    diagnostic::log_diag_redirect_decision(hub, op_name, &path_text, &redirect_result);

    let result = if redirect_result.is_denied() {
        unsafe { *libc::__errno() = EACCES };
        -1
    } else if redirect_result.is_redirect() {
        record_redirect_hit(hub, op_name, &path_text, &redirect_result.new_path);
        if let Ok(c_path) = CString::new(redirect_result.new_path) {
            call_original(c_path.as_ptr())
        } else {
            call_original(pathname)
        }
    } else {
        call_original(pathname)
    };
    let current_errno = unsafe { *libc::__errno() };
    if should_preserve_errno {
        unsafe { *libc::__errno() = current_errno };
    }
    result
}
