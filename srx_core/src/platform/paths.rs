use std::borrow::Cow;
use std::string::String;

pub fn normalize(path: &str) -> String {
    normalize_cow(path).into_owned()
}

// 合并斜杠、去尾斜杠后，各存储别名只会命中一种前缀。
pub fn normalize_cow(path: &str) -> Cow<'_, str> {
    let result = normalize_slashes(path);
    let alias = resolve_sdcard_alias(&result)
        .or_else(|| resolve_self_primary_alias(&result))
        .or_else(|| resolve_mnt_user_primary_alias(&result))
        .or_else(|| resolve_mnt_runtime_alias(&result))
        .or_else(|| resolve_mnt_emulated_alias(&result))
        .or_else(|| resolve_data_media_alias(&result));
    alias.map(Cow::Owned).unwrap_or(result)
}

fn normalize_slashes(path: &str) -> Cow<'_, str> {
    let Some(first_duplicate) = path.find("//") else {
        if path.len() > 1 && path.ends_with('/') {
            return Cow::Borrowed(&path[..path.len() - 1]);
        }
        return Cow::Borrowed(path);
    };

    let mut result = String::with_capacity(path.len());
    result.push_str(&path[..first_duplicate]);
    let mut remaining = &path[first_duplicate..];
    while let Some(slash) = remaining.find('/') {
        result.push_str(&remaining[..=slash]);
        remaining = remaining[slash + 1..].trim_start_matches('/');
    }
    result.push_str(remaining);
    if result.len() > 1 && result.ends_with('/') {
        result.pop();
    }
    Cow::Owned(result)
}

pub fn resolve_user_path(path: &str, user_id: i32) -> String {
    if user_id == 0 {
        return path.to_string();
    }

    let mut resolved = path.to_string();
    let user_str = user_id.to_string();
    resolved = resolved.replace(
        "/storage/emulated/0/",
        &format!("/storage/emulated/{}/", user_str),
    );
    if resolved == "/storage/emulated/0" {
        resolved = format!("/storage/emulated/{}", user_str);
    }

    resolved = resolved.replace("/data/user/0/", &format!("/data/user/{}/", user_str));
    resolved
}

// 替换 ${APP_DATA_DIR} / ${REDIRECT_TARGET} 占位符
pub fn resolve_placeholders(path: &str, app_data_dir: &str, redirect_target: &str) -> String {
    let mut resolved = path.to_string();
    if !app_data_dir.is_empty() {
        resolved = resolved.replace("${APP_DATA_DIR}", app_data_dir);
        resolved = resolved.replace("$APP_DATA_DIR", app_data_dir);
    }

    if !redirect_target.is_empty() {
        resolved = resolved.replace("${REDIRECT_TARGET}", redirect_target);
        resolved = resolved.replace("$REDIRECT_TARGET", redirect_target);
    }

    resolved
}

pub fn starts_with(path: &str, prefix: &str) -> bool {
    path.starts_with(prefix)
}

// is_recursive 允许 target 深入 rule 之下任意层级
pub fn matches(rule_path: &str, target_path: &str, is_recursive: bool) -> bool {
    if rule_path.is_empty() || target_path.is_empty() {
        return false;
    }
    if !rule_path.contains('*') && !rule_path.contains('?') {
        return match_plain_path(rule_path, target_path, is_recursive);
    }

    let rule_segments: Vec<&str> = rule_path.split('/').filter(|s| !s.is_empty()).collect();
    let target_segments: Vec<&str> = target_path.split('/').filter(|s| !s.is_empty()).collect();
    if rule_segments.is_empty() || target_segments.len() < rule_segments.len() {
        return false;
    }

    for (rule_segment, target_segment) in rule_segments.iter().zip(target_segments.iter()) {
        if !match_segment_pattern(rule_segment, target_segment) {
            return false;
        }
    }

    if target_segments.len() == rule_segments.len() {
        return true;
    }

    is_recursive
}

// 支持 * 和 ? 通配，单段匹配不跨 /
fn match_segment_pattern(pattern: &str, text: &str) -> bool {
    if !pattern.contains('*') && !pattern.contains('?') {
        return pattern == text;
    }

    let pattern_chars: Vec<char> = pattern.chars().collect();
    let text_chars: Vec<char> = text.chars().collect();
    let mut pattern_idx = 0usize;
    let mut text_idx = 0usize;
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while text_idx < text_chars.len() {
        if pattern_idx < pattern_chars.len()
            && (pattern_chars[pattern_idx] == '?'
                || pattern_chars[pattern_idx] == text_chars[text_idx])
        {
            pattern_idx += 1;
            text_idx += 1;
            continue;
        }

        if pattern_idx < pattern_chars.len() && pattern_chars[pattern_idx] == '*' {
            star_idx = Some(pattern_idx);
            match_idx = text_idx;
            pattern_idx += 1;
            continue;
        }

        if let Some(star_pos) = star_idx {
            pattern_idx = star_pos + 1;
            match_idx += 1;
            text_idx = match_idx;
            continue;
        }

        return false;
    }

    while pattern_idx < pattern_chars.len() && pattern_chars[pattern_idx] == '*' {
        pattern_idx += 1;
    }

    pattern_idx == pattern_chars.len()
}

fn match_plain_path(rule_path: &str, target_path: &str, is_recursive: bool) -> bool {
    if rule_path == target_path {
        return true;
    }
    if !is_recursive {
        return false;
    }

    if rule_path == "/" {
        return target_path.starts_with('/');
    }

    target_path
        .strip_prefix(rule_path)
        .is_some_and(|suffix| suffix.starts_with('/'))
}

// 存在 . 或 .. 段视为不安全
pub fn has_unsafe_segments(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }

    let mut start = 0usize;
    let bytes = path.as_bytes();
    while start <= bytes.len() {
        let end = match path[start..].find('/') {
            Some(idx) => start + idx,
            None => path.len(),
        };
        let segment = &path[start..end];
        if segment == "." || segment == ".." {
            return true;
        }
        if end == path.len() {
            break;
        }
        start = end + 1;
    }

    false
}

pub fn join(base: &str, relative: &str) -> String {
    if base.is_empty() {
        return relative.to_string();
    }
    if relative.is_empty() {
        return base.to_string();
    }
    if relative.starts_with('/') {
        return relative.to_string();
    }

    let mut result = base.to_string();
    if !result.ends_with('/') {
        result.push('/');
    }
    result.push_str(relative);
    result
}

pub fn parent(path: &str) -> String {
    if path.is_empty() || path == "/" {
        return path.to_string();
    }

    let normalized = normalize(path);
    if let Some(pos) = normalized.rfind('/') {
        if pos == 0 {
            return "/".to_string();
        }
        return normalized[..pos].to_string();
    }

    String::new()
}

pub fn is_sqlite_database_or_sidecar_path(path: &str) -> bool {
    let file_name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    [
        ".db",
        ".db-shm",
        ".db-wal",
        ".db-journal",
        ".sqlite",
        ".sqlite-shm",
        ".sqlite-wal",
        ".sqlite-journal",
        ".sqlite3",
        ".sqlite3-shm",
        ".sqlite3-wal",
        ".sqlite3-journal",
    ]
    .iter()
    .any(|suffix| file_name.ends_with(suffix))
}

pub fn extract_android_private_path_owner(path: &str) -> String {
    let normalized = normalize(path);
    let Some(user_id) = storage_user_segment(&normalized) else {
        return String::new();
    };
    let prefix = format!("/storage/emulated/{}/Android/", user_id);
    let Some(relative) = normalized.strip_prefix(&prefix) else {
        return String::new();
    };

    let mut segments = relative.split('/');
    let Some(category) = segments.next() else {
        return String::new();
    };
    if !matches!(category, "data" | "media" | "obb") {
        return String::new();
    }
    segments.next().unwrap_or_default().to_string()
}

pub fn is_absolute(path: &str) -> bool {
    !path.is_empty() && path.starts_with('/')
}

fn storage_user_segment(path: &str) -> Option<&str> {
    const PREFIX: &str = "/storage/emulated/";
    let suffix = path.strip_prefix(PREFIX)?;
    let end = suffix.find('/').unwrap_or(suffix.len());
    if end == 0 {
        return None;
    }
    let user_id = &suffix[..end];
    if user_id.chars().all(|ch| ch.is_ascii_digit()) {
        Some(user_id)
    } else {
        None
    }
}

pub fn is_storage_path(path: &str) -> bool {
    let normalized = normalize(path);
    starts_with(&normalized, "/storage/emulated/") || normalized == "/storage/emulated"
}

// /sdcard -> /storage/emulated/0
fn resolve_sdcard_alias(path: &str) -> Option<String> {
    path.strip_prefix("/sdcard")
        .map(|suffix| format!("/storage/emulated/0{}", suffix))
}

// /storage/self/primary -> /storage/emulated/0
fn resolve_self_primary_alias(path: &str) -> Option<String> {
    path.strip_prefix("/storage/self/primary")
        .map(|suffix| format!("/storage/emulated/0{}", suffix))
}

// /mnt/user/N/primary -> /storage/emulated/N
fn resolve_mnt_user_primary_alias(path: &str) -> Option<String> {
    let relative = path.strip_prefix("/mnt/user/")?;
    let (user_id, suffix) = relative.split_once('/')?;
    if user_id.is_empty() || !user_id.bytes().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let suffix = suffix.strip_prefix("primary")?;
    Some(format!("/storage/emulated/{}{}", user_id, suffix))
}

// /mnt/runtime/{default,read,write,full}/emulated/N -> /storage/emulated/N
fn resolve_mnt_runtime_alias(path: &str) -> Option<String> {
    let relative = path.strip_prefix("/mnt/runtime/")?;
    let (tier, suffix) = relative.split_once('/')?;
    if !matches!(tier, "default" | "read" | "write" | "full") {
        return None;
    }
    let suffix = suffix.strip_prefix("emulated/")?;
    resolve_emulated_user_suffix(suffix)
}

// /mnt/{user,installer,androidwritable,pass_through}/OWNER/emulated/N -> /storage/emulated/N
fn resolve_mnt_emulated_alias(path: &str) -> Option<String> {
    const PREFIXES: [&str; 4] = [
        "/mnt/user/",
        "/mnt/installer/",
        "/mnt/androidwritable/",
        "/mnt/pass_through/",
    ];

    let relative = PREFIXES
        .iter()
        .find_map(|prefix| path.strip_prefix(*prefix))?;
    let (owner_id, suffix) = relative.split_once('/')?;
    if owner_id.is_empty() || !owner_id.bytes().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let suffix = suffix.strip_prefix("emulated/")?;
    resolve_emulated_user_suffix(suffix)
}

// /data/media/N -> /storage/emulated/N
fn resolve_data_media_alias(path: &str) -> Option<String> {
    resolve_emulated_user_suffix(path.strip_prefix("/data/media/")?)
}

fn resolve_emulated_user_suffix(suffix: &str) -> Option<String> {
    let user_id = suffix.split('/').next()?;
    if user_id.is_empty() || !user_id.bytes().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    Some(format!("/storage/emulated/{}", suffix))
}

// 解析 /storage/emulated/<user_id>/... 中的 user_id，失败返回 -1
pub fn extract_user_id_from_storage_path(path: &str) -> i32 {
    const PREFIX: &str = "/storage/emulated/";
    if !path.starts_with(PREFIX) {
        return -1;
    }

    let user_start = PREFIX.len();
    let user_end = path[user_start..]
        .find('/')
        .map(|idx| user_start + idx)
        .unwrap_or(path.len());
    if user_start >= user_end {
        return -1;
    }

    if !path[user_start..user_end]
        .chars()
        .all(|ch| ch.is_ascii_digit())
    {
        return -1;
    }

    path[user_start..user_end].parse().unwrap_or(-1)
}

pub fn monotonic_ms() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts as *mut _);
    }
    ts.tv_sec * 1000 + ts.tv_nsec / 1_000_000
}
