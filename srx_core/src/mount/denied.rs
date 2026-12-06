use super::MountPlanner;
use super::rules::reduce_real_path_rules;
use crate::platform::fs;
use std::path::PathBuf;

impl MountPlanner {
    // 不可访问目录在允许恢复、排除与映射之后应用，确保空覆盖成为最上层
    pub(super) fn apply_denied_real_paths(
        &self,
        denied_rules: &[String],
        storage_path: &str,
    ) -> bool {
        let denied_paths = self.expand_storage_view_rules(denied_rules, storage_path, "denied");
        for denied in reduce_real_path_rules(denied_paths) {
            // 目录不存在时建空占位，避免应用在真实存储中创建同名目录
            if !fs::is_directory(&denied) {
                if !fs::create_directory(&denied, -1) {
                    // 已存在的普通文件或不可创建路径无法做空覆盖，跳过以免整个挂载失败
                    log::warn!("denied target not a directory, skip: {}", denied);
                    continue;
                }
                log::info!("denied placeholder created {}", denied);
            }
            if !self.apply_denied_aliases(&denied) {
                return false;
            }
            log::info!("denied applied {}", denied);
        }
        true
    }

    fn apply_denied_aliases(&self, denied: &str) -> bool {
        let mut handled_targets: Vec<PathBuf> = Vec::new();
        for alias in self.expand_storage_alias_paths(denied) {
            let is_primary = alias == denied;
            if !is_primary && !fs::is_directory(&alias) {
                continue;
            }
            // /storage/self/primary 等别名是符号链接，与主路径是同一个挂载点
            let resolved = std::fs::canonicalize(&alias).unwrap_or_else(|_| PathBuf::from(&alias));
            if handled_targets.contains(&resolved) {
                continue;
            }
            if let Err(errno) = self.mount_deny_tmpfs(&alias) {
                if is_primary {
                    log::error!("denied apply failed: {} errno={}", alias, errno);
                    return false;
                }
                log::warn!("denied alias apply failed: {} errno={}", alias, errno);
                continue;
            }
            handled_targets.push(resolved);
        }
        true
    }
}