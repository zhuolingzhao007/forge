//! Registry v2 behavior: compatibility gating, config resolution and plugin dirs.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::registry::{PluginRegistry, PluginSource};

impl PluginRegistry {
    /// Whether a plugin satisfies the host `engines.forge` requirement.
    pub fn is_compatible(&self, id: &str) -> bool {
        self.get(id)
            .map(|entry| entry.manifest.compatible().is_ok())
            .unwrap_or(false)
    }

    /// Why a plugin is incompatible with the running host, if it is.
    pub fn incompatible_reason(&self, id: &str) -> Option<String> {
        let entry = self.get(id)?;
        entry.manifest.compatible().err()
    }

    /// Effective config for a plugin: manifest defaults overlaid with saved values,
    /// filtered to declared setting keys.
    pub fn config_for(&self, id: &str) -> BTreeMap<String, serde_json::Value> {
        let Some(entry) = self.get(id) else {
            return BTreeMap::new();
        };
        let mut config = BTreeMap::new();
        for setting in &entry.manifest.settings {
            if let Some(default) = &setting.default {
                config.insert(setting.key.clone(), default.clone());
            }
        }
        if let Some(saved) = self.config.get(id) {
            for setting in &entry.manifest.settings {
                if let Some(value) = saved.get(&setting.key) {
                    config.insert(setting.key.clone(), value.clone());
                }
            }
        }
        config
    }

    /// Plugin directory for user plugins (None for builtin plugins).
    pub fn plugin_dir(&self, id: &str) -> Option<PathBuf> {
        let entry = self.get(id)?;
        if entry.source != PluginSource::User {
            return None;
        }
        let manifest_path = entry.path.as_ref()?;
        PathBuf::from(manifest_path)
            .parent()
            .map(std::path::Path::to_path_buf)
    }

    /// Ids of enabled, compatible plugins, sorted.
    pub fn enabled_ids(&self) -> Vec<String> {
        self.enabled
            .keys()
            .filter(|id| self.is_enabled(id))
            .cloned()
            .collect()
    }

    /// Toggle a known plugin. Unknown ids and enabling incompatible plugins are errors.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let entry = self.get(id).ok_or_else(|| format!("unknown plugin: {id}"))?;
        if enabled {
            if let Err(reason) = entry.manifest.compatible() {
                return Err(format!("plugin `{id}` is incompatible: {reason}"));
            }
        }
        self.enabled.insert(id.to_string(), enabled);
        Ok(())
    }
}
