// Hooker 类全局引用 + LSPlant native trampoline 绑定

use super::lsplant;
use crate::hook::{
    access_mode_for_caller, finish_cursor_query, prepare_cursor_query,
    resolve_redirect_target_for_caller, rewrite_cursor_storage_path_for_caller,
    rewrite_prepared_cursor_storage_path,
};
use crate::zygisk::jni::{new_global_ref, new_jstring_utf8, register_natives};
use jni_sys::{_jobject, JNIEnv, JNINativeMethod, jclass, jobject, jstring};
use std::sync::atomic::{AtomicPtr, Ordering};

static HOOKER_CLASS_GLOBAL: AtomicPtr<_jobject> = AtomicPtr::new(std::ptr::null_mut());
const HIDDEN_ROW_SENTINEL: &str = "\u{1F}SRX_HIDDEN_ROW";

const DO_HOOK_NAME: &[u8] = b"doHook\0";
const DO_HOOK_SIG: &[u8] =
    b"(Ljava/lang/reflect/Member;Ljava/lang/reflect/Method;)Ljava/lang/reflect/Method;\0";
const DO_UNHOOK_NAME: &[u8] = b"doUnhook\0";
const DO_UNHOOK_SIG: &[u8] = b"(Ljava/lang/reflect/Member;)Z\0";
const FILTER_PATH_NAME: &[u8] = b"filterPath\0";
const FILTER_PATH_SIG: &[u8] = b"(Ljava/lang/String;IZ)Ljava/lang/String;\0";
const RESOLVE_REDIRECT_PATH_NAME: &[u8] = b"resolveRedirectPath\0";
const RESOLVE_REDIRECT_PATH_SIG: &[u8] = b"(Ljava/lang/String;I)Ljava/lang/String;\0";

unsafe extern "C" fn refresh_provider_libraries(_env: *mut JNIEnv, _class: jclass) {
    crate::hook::refresh_provider_libraries();
}

unsafe extern "C" fn capture_fuse_caller(_env: *mut JNIEnv, _class: jclass, uid: jni_sys::jint) {
    crate::hook::capture_fuse_caller(uid);
}

unsafe extern "C" fn fuse_caller_pid(
    _env: *mut JNIEnv,
    _class: jclass,
    uid: jni_sys::jint,
) -> jni_sys::jint {
    crate::hook::fuse_caller_pid(uid)
}

pub fn init(env: *mut JNIEnv, hooker_class: jclass) -> bool {
    if env.is_null() || hooker_class.is_null() {
        return false;
    }
    if !lsplant::init(env) {
        return false;
    }

    let methods = [
        JNINativeMethod {
            name: c"captureFuseCaller".as_ptr() as *mut _,
            signature: c"(I)V".as_ptr() as *mut _,
            fnPtr: capture_fuse_caller as *mut _,
        },
        JNINativeMethod {
            name: c"fuseCallerPid".as_ptr() as *mut _,
            signature: c"(I)I".as_ptr() as *mut _,
            fnPtr: fuse_caller_pid as *mut _,
        },
        JNINativeMethod {
            name: c"refreshProviderLibraries".as_ptr() as *mut _,
            signature: c"()V".as_ptr() as *mut _,
            fnPtr: refresh_provider_libraries as *mut _,
        },
        JNINativeMethod {
            name: DO_HOOK_NAME.as_ptr() as *mut _,
            signature: DO_HOOK_SIG.as_ptr() as *mut _,
            fnPtr: do_hook as *mut _,
        },
        JNINativeMethod {
            name: DO_UNHOOK_NAME.as_ptr() as *mut _,
            signature: DO_UNHOOK_SIG.as_ptr() as *mut _,
            fnPtr: do_unhook as *mut _,
        },
        JNINativeMethod {
            name: c"prepareQuery".as_ptr() as *mut _,
            signature: c"(I)J".as_ptr() as *mut _,
            fnPtr: prepare_query as *mut _,
        },
        JNINativeMethod {
            name: c"filterPreparedPath".as_ptr() as *mut _,
            signature: c"(JLjava/lang/String;Z)Ljava/lang/String;".as_ptr() as *mut _,
            fnPtr: filter_prepared_path as *mut _,
        },
        JNINativeMethod {
            name: c"finishQuery".as_ptr() as *mut _,
            signature: c"(J)V".as_ptr() as *mut _,
            fnPtr: finish_query as *mut _,
        },
        JNINativeMethod {
            name: FILTER_PATH_NAME.as_ptr() as *mut _,
            signature: FILTER_PATH_SIG.as_ptr() as *mut _,
            fnPtr: filter_path as *mut _,
        },
        JNINativeMethod {
            name: RESOLVE_REDIRECT_PATH_NAME.as_ptr() as *mut _,
            signature: RESOLVE_REDIRECT_PATH_SIG.as_ptr() as *mut _,
            fnPtr: resolve_redirect_path as *mut _,
        },
        JNINativeMethod {
            name: c"accessMode".as_ptr() as *mut _,
            signature: c"(Ljava/lang/String;IZ)I".as_ptr() as *mut _,
            fnPtr: access_mode as *mut _,
        },
    ];
    if !register_natives(env, hooker_class, &methods) {
        log::warn!("java hook register natives failed");
        return false;
    }

    let gref = new_global_ref(env, hooker_class);
    if gref.is_null() {
        return false;
    }
    HOOKER_CLASS_GLOBAL.store(gref, Ordering::Release);
    true
}

pub fn hooker_class() -> jclass {
    HOOKER_CLASS_GLOBAL.load(Ordering::Acquire)
}

unsafe extern "C" fn do_hook(
    env: *mut JNIEnv,
    thiz: jobject,
    target: jobject,
    callback: jobject,
) -> jobject {
    lsplant::hook(env, target, thiz, callback)
}

unsafe extern "C" fn do_unhook(
    env: *mut JNIEnv,
    _thiz: jobject,
    target: jobject,
) -> jni_sys::jboolean {
    if lsplant::unhook(env, target) {
        jni_sys::JNI_TRUE
    } else {
        jni_sys::JNI_FALSE
    }
}

unsafe extern "C" fn prepare_query(
    _env: *mut JNIEnv,
    _class: jclass,
    caller_uid: jni_sys::jint,
) -> jni_sys::jlong {
    prepare_cursor_query(caller_uid)
}

unsafe extern "C" fn finish_query(
    _env: *mut JNIEnv,
    _class: jclass,
    query_token: jni_sys::jlong,
) {
    finish_cursor_query(query_token);
}

unsafe extern "C" fn filter_prepared_path(
    env: *mut JNIEnv,
    _class: jclass,
    query_token: jni_sys::jlong,
    path: jstring,
    preserve_missing_target: jni_sys::jboolean,
) -> jstring {
    if env.is_null() || path.is_null() {
        return std::ptr::null_mut();
    }
    let original = crate::zygisk::jni::get_jstring_utf8(env, path);
    let Some(rewritten) = rewrite_prepared_cursor_storage_path(
        query_token,
        &original,
        preserve_missing_target == jni_sys::JNI_TRUE,
    ) else {
        return path;
    };
    if rewritten.is_empty() {
        return new_jstring_utf8(env, HIDDEN_ROW_SENTINEL);
    }
    new_jstring_utf8(env, &rewritten)
}

unsafe extern "C" fn filter_path(
    env: *mut JNIEnv,
    _class: jclass,
    path: jstring,
    caller_uid: jni_sys::jint,
    preserve_missing_target: jni_sys::jboolean,
) -> jstring {
    if env.is_null() || path.is_null() {
        return std::ptr::null_mut();
    }
    let original = crate::zygisk::jni::get_jstring_utf8(env, path);
    let Some(rewritten) = rewrite_cursor_storage_path_for_caller(
        &original,
        caller_uid,
        preserve_missing_target == jni_sys::JNI_TRUE,
    ) else {
        return path;
    };
    if rewritten.is_empty() {
        return new_jstring_utf8(env, HIDDEN_ROW_SENTINEL);
    }
    new_jstring_utf8(env, &rewritten)
}

// 未命中重定向时返回 null，由 Java 侧保留原路径
unsafe extern "C" fn resolve_redirect_path(
    env: *mut JNIEnv,
    _class: jclass,
    path: jstring,
    caller_uid: jni_sys::jint,
) -> jstring {
    if env.is_null() || path.is_null() {
        return std::ptr::null_mut();
    }
    let original = crate::zygisk::jni::get_jstring_utf8(env, path);
    match resolve_redirect_target_for_caller(&original, caller_uid) {
        Some(target) => new_jstring_utf8(env, &target),
        None => std::ptr::null_mut(),
    }
}

unsafe extern "C" fn access_mode(
    env: *mut JNIEnv,
    _class: jclass,
    path: jstring,
    caller_uid: jni_sys::jint,
    check_readonly: jni_sys::jboolean,
) -> jni_sys::jint {
    if env.is_null() || path.is_null() {
        return 0;
    }
    let original = crate::zygisk::jni::get_jstring_utf8(env, path);
    access_mode_for_caller(&original, caller_uid, check_readonly == jni_sys::JNI_TRUE)
}
