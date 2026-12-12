use super::{RawUserEnabledState, SettingsHub};
use crate::platform::{module_paths, paths};
use once_cell::sync::Lazy;
use serde_json::Value;
use std::fs;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

const SELF_PACKAGE_NAME: &str = "com.storage.redirect.x";
const RAW_PROBE_LOG_STEP: u64 = 256;
const RAW_CACHE_TTL_MS: i64 = 1000;
const RAW_CACHE_CAP: usize = 128;

static RAW_PROBE_COUNT: AtomicU64 = AtomicU64::new(0);
static RAW_CACHE: Lazy<RwLock<Vec<CacheEntry>>> = Lazy::new(|| RwLock::new(Vec::new()));

struct CacheEntry {
    package_name: String,
    user_id: i32,
    config_version: u64,
    cached_at_ms: i64,
    state: RawUserEnabledState,
}

impl SettingsHub {
    pub fn get_user_enabled_in_raw_config(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> RawUserEnabledState {
        if package_name.is_empty() || user_id < 0 || package_name == SELF_PACKAGE_NAME {
            return RawUserEnabledState::Unavailable;
        }

        let config_version = self.config_version();
        let now_ms = paths::monotonic_ms();
        if let Some(cached) = lookup_cached(package_name, user_id, config_version, now_ms) {
            return cached;
        }

        let config_dir = {
            let state = self.state.lock().unwrap_or_else(|err| err.into_inner());
            state.config_dir.clone()
        };
        if config_dir.is_empty() {
            return RawUserEnabledState::Unavailable;
        }

        let config_path = format!("{}/apps/{}.json", config_dir, package_name);
        let fallback_path = format!("{}/apps/{}.json", module_paths::CONFIG_DIR, package_name);
        let resolved_path = if fs::metadata(&config_path).is_ok() {
            Some(config_path.as_str())
        } else if config_path != fallback_path && fs::metadata(&fallback_path).is_ok() {
            log_probe(&format!(
                "raw config fallback pkg={} shared={} module={}",
                package_name, config_path, fallback_path
            ));
            Some(fallback_path.as_str())
        } else {
            log_probe(&format!(
                "raw config stat failed pkg={} shared={} module={}",
                package_name, config_path, fallback_path
            ));
            None
        };

        let raw_state = match resolved_path {
            Some(path) => read_enabled_state(package_name, user_id, path),
            None => RawUserEnabledState::Unavailable,
        };
        if self.config_version() == config_version {
            upsert_entry(CacheEntry {
                package_name: package_name.to_string(),
                user_id,
                config_version,
                cached_at_ms: now_ms,
                state: raw_state,
            });
        }
        raw_state
    }
}

fn read_enabled_state(package_name: &str, user_id: i32, path: &str) -> RawUserEnabledState {
    let mut is_too_large = false;
    let content = super::source::read_file(path, &mut is_too_large);
    if content.is_empty() {
        return RawUserEnabledState::Disabled;
    }
    let json = match serde_json::from_str::<Value>(&content) {
        Ok(json) => json,
        Err(error) => {
            log_probe(&format!(
                "raw config parse failed pkg={} path={} err={}",
                package_name, path, error
            ));
            return RawUserEnabledState::Disabled;
        }
    };
    let Some(user) = json
        .get("users")
        .and_then(Value::as_object)
        .and_then(|users| users.get(&user_id.to_string()))
        .and_then(Value::as_object)
    else {
        return RawUserEnabledState::Disabled;
    };
    match user.get("enabled") {
        None => RawUserEnabledState::Enabled,
        Some(value) if value.as_bool().unwrap_or(false) => RawUserEnabledState::Enabled,
        Some(_) => RawUserEnabledState::Disabled,
    }
}

fn lookup_cached(
    package_name: &str,
    user_id: i32,
    config_version: u64,
    now_ms: i64,
) -> Option<RawUserEnabledState> {
    let cache = RAW_CACHE.read().unwrap_or_else(|err| err.into_inner());
    cache
        .iter()
        .find(|entry| {
            entry.user_id == user_id
                && entry.package_name == package_name
                && entry.config_version == config_version
                && now_ms.saturating_sub(entry.cached_at_ms) <= RAW_CACHE_TTL_MS
        })
        .map(|entry| entry.state)
}

fn upsert_entry(entry: CacheEntry) {
    let mut cache = RAW_CACHE.write().unwrap_or_else(|err| err.into_inner());
    cache.retain(|cached| {
        cached.config_version == entry.config_version
            && entry.cached_at_ms.saturating_sub(cached.cached_at_ms) <= RAW_CACHE_TTL_MS
    });
    if let Some(slot) = cache
        .iter_mut()
        .find(|cached| cached.user_id == entry.user_id && cached.package_name == entry.package_name)
    {
        *slot = entry;
        return;
    }
    if cache.len() >= RAW_CACHE_CAP {
        cache.remove(0);
    }
    cache.push(entry);
}

fn log_probe(message: &str) {
    let count = RAW_PROBE_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if count == 1 || count.is_multiple_of(RAW_PROBE_LOG_STEP) {
        log::debug!("{}", message);
    }
}
