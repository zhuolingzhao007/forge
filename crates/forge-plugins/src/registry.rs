//! Plugin registry: discovers manifests, tracks enabled state, and exposes
//! contributions (tools, instructions, isolation modes) for enabled plugins.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::manifest::{
    builtin_manifests, parse_manifest, validate_manifests, PluginIsolationDecl, PluginManifest,
};

/// Where a plugin manifest came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSource {
    Builtin,
    User,
}

/// A discovered plugin plus its origin.
#[derive(Debug, Clone)]
pub struct PluginEntry {
    pub manifest: PluginManifest,
    pub source: PluginSource,
    pub path: Option<String>,
}

/// Isolation mode contributed by a plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginIsolationMode {
    pub plugin_id: String,
    pub mode: String,
    pub aliases: Vec<String>,
    pub protocol: String,
    pub priority: u32,
    pub enabled: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PluginState {
    #[serde(default)]
    enabled: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    config: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
}

pub(crate) static TOGGLE_LOCK: Mutex<()> = Mutex::new(());

/// Path to the persisted plugin enable-state file.
pub fn plugin_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("plugins.json")
}

/// Directory scanned for user plugin folders (`<data_dir>/plugins/<id>/plugin.toml`).
pub fn user_plugins_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("plugins")
}

/// Per-plugin persistent key-value storage written through `host/storage/*`.
pub fn plugin_data_path(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("plugin-data").join(format!("{id}.json"))
}

/// Per-plugin log file written through `host/log`.
pub fn plugin_log_path(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("plugin-logs").join(format!("{id}.log"))
}

/// Loaded plugins and their enable state. Single writer for plugin toggles.
#[derive(Debug, Clone, Default)]
pub struct PluginRegistry {
    pub(crate) entries: Vec<PluginEntry>,
    pub(crate) enabled: BTreeMap<String, bool>,
    pub(crate) config: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    pub(crate) errors: Vec<String>,
    pub(crate) data_dir: PathBuf,
}

impl PluginRegistry {
    /// Load builtin manifests, user plugin manifests under `data_dir`, and the
    /// persisted enable state from `plugins.json`. Never fails; problems are
    /// collected in [`Self::errors`].
    pub fn load(data_dir: &Path) -> Self {
        let mut errors = Vec::new();
        let mut entries: BTreeMap<String, PluginEntry> = BTreeMap::new();

        for manifest in builtin_manifests() {
            entries.insert(
                manifest.id.clone(),
                PluginEntry {
                    manifest,
                    source: PluginSource::Builtin,
                    path: None,
                },
            );
        }

        let user_dir = user_plugins_dir(data_dir);
        let mut user_manifests: Vec<(PluginEntry, PathBuf)> = Vec::new();
        match fs::read_dir(&user_dir) {
            Ok(read_dir) => {
                let mut dirs: Vec<PathBuf> = read_dir
                    .filter_map(|entry| entry.ok().map(|e| e.path()))
                    .filter(|path| path.is_dir())
                    .collect();
                dirs.sort();
                for dir in dirs {
                    let manifest_path = dir.join("plugin.toml");
                    if !manifest_path.is_file() {
                        continue;
                    }
                    let text = match fs::read_to_string(&manifest_path) {
                        Ok(text) => text,
                        Err(err) => {
                            errors.push(format!(
                                "failed to read plugin manifest {}: {err}",
                                manifest_path.display()
                            ));
                            continue;
                        }
                    };
                    match parse_manifest(&text) {
                        Ok(manifest) => user_manifests.push((
                            PluginEntry {
                                manifest,
                                source: PluginSource::User,
                                path: Some(manifest_path.to_string_lossy().into_owned()),
                            },
                            manifest_path,
                        )),
                        Err(err) => errors.push(format!(
                            "failed to load plugin manifest {}: {err}",
                            manifest_path.display()
                        )),
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => errors.push(format!(
                "failed to scan user plugin directory {}: {err}",
                user_dir.display()
            )),
        }

        for (entry, manifest_path) in user_manifests {
            let id = entry.manifest.id.clone();
            if let Some(existing) = entries.get(&id) {
                if existing.source == PluginSource::User {
                    errors.push(format!(
                        "duplicate user plugin id `{id}` at {}",
                        manifest_path.display()
                    ));
                    continue;
                }
            }
            entries.insert(id, entry);
        }

        let entries: Vec<PluginEntry> = entries.into_values().collect();
        let manifests: Vec<PluginManifest> = entries.iter().map(|e| e.manifest.clone()).collect();
        errors.extend(validate_manifests(&manifests));

        let mut enabled: BTreeMap<String, bool> = entries
            .iter()
            .map(|entry| (entry.manifest.id.clone(), entry.manifest.default_enabled))
            .collect();

        let state_path = plugin_state_path(data_dir);
        let mut saved_ids: BTreeSet<String> = BTreeSet::new();
        let mut config: BTreeMap<String, BTreeMap<String, serde_json::Value>> = BTreeMap::new();
        match fs::read_to_string(&state_path) {
            Ok(text) => match serde_json::from_str::<PluginState>(&text) {
                Ok(state) => {
                    config = state.config;
                    for (id, on) in &state.enabled {
                        saved_ids.insert(id.clone());
                        if let Some(slot) = enabled.get_mut(id) {
                            *slot = *on;
                        }
                    }
                }
                Err(err) => errors.push(format!(
                    "failed to parse plugin state {}: {err}",
                    state_path.display()
                )),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => errors.push(format!(
                "failed to read plugin state {}: {err}",
                state_path.display()
            )),
        }

        // Legacy Forge stored Context Mode in `ui-settings.json`; seed the plugin
        // state from it when `plugins.json` has no explicit entry.
        let mut migrated_legacy = false;
        if !saved_ids.contains("context-mode") && enabled.contains_key("context-mode") {
            if let Some(legacy) = legacy_context_mode(data_dir) {
                migrated_legacy =
                    enabled.insert("context-mode".to_string(), legacy) != Some(legacy);
            }
        }

        let registry = Self {
            entries,
            enabled,
            config,
            errors,
            data_dir: data_dir.to_path_buf(),
        };
        if migrated_legacy {
            let _ = registry.save();
        }
        registry
    }

    /// Builtin manifests only, with explicit enable overrides (no disk state).
    /// Listed ids are enabled; unlisted ids use their manifest `default_enabled`.
    pub fn builtin_with_enabled(enabled_ids: &[&str]) -> Self {
        let entries: Vec<PluginEntry> = builtin_manifests()
            .into_iter()
            .map(|manifest| PluginEntry {
                manifest,
                source: PluginSource::Builtin,
                path: None,
            })
            .collect();
        let listed: BTreeSet<&str> = enabled_ids.iter().copied().collect();
        let enabled = entries
            .iter()
            .map(|entry| {
                let id = entry.manifest.id.as_str();
                let on = if listed.contains(id) {
                    true
                } else {
                    entry.manifest.default_enabled
                };
                (entry.manifest.id.clone(), on)
            })
            .collect();
        Self {
            entries,
            enabled,
            config: BTreeMap::new(),
            errors: Vec::new(),
            data_dir: PathBuf::new(),
        }
    }

    /// All discovered plugins sorted by id.
    pub fn list(&self) -> &[PluginEntry] {
        &self.entries
    }

    /// Problems encountered while loading manifests. Never fatal.
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Look up a plugin by id.
    pub fn get(&self, id: &str) -> Option<&PluginEntry> {
        self.entries.iter().find(|e| e.manifest.id == id)
    }

    /// Whether a plugin is enabled (unknown ids are disabled).
    pub fn is_enabled(&self, id: &str) -> bool {
        self.enabled.get(id).copied().unwrap_or(false) && self.is_compatible(id)
    }

    /// Persist the enable state to `<data_dir>/plugins.json`.
    pub fn save(&self) -> Result<(), String> {
        let state = PluginState {
            enabled: self
                .entries
                .iter()
                .map(|e| (e.manifest.id.clone(), self.is_enabled(&e.manifest.id)))
                .collect(),
            config: self.config.clone(),
        };
        let text = serde_json::to_string_pretty(&state)
            .map_err(|e| format!("failed to serialize plugin state: {e}"))?;
        let path = plugin_state_path(&self.data_dir);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        let tmp = path.with_file_name(format!(
            "plugins.json.tmp.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::write(&tmp, format!("{text}\n"))
            .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
        if let Err(err) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("failed to replace {}: {err}", path.display()));
        }
        Ok(())
    }

    /// Tool names declared by enabled plugins. When `allow_exec` is false,
    /// tools with `requires_exec` are skipped.
    pub fn declared_tools(&self, allow_exec: bool) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut names = Vec::new();
        for entry in &self.entries {
            if !self.is_enabled(&entry.manifest.id) {
                continue;
            }
            for tool in &entry.manifest.tools {
                if !allow_exec && tool.requires_exec {
                    continue;
                }
                if seen.insert(tool.name.clone()) {
                    names.push(tool.name.clone());
                }
            }
        }
        names
    }

    /// Plugin entry declaring the given tool (enabled or not).
    pub fn tool_owner(&self, tool: &str) -> Option<&PluginEntry> {
        self.entries
            .iter()
            .find(|entry| entry.manifest.tool(tool).is_some())
    }

    /// Disabled error codes declared by manifest contributions (for retry filters).
    pub fn enabled_disabled_codes(&self) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut codes = Vec::new();
        for entry in &self.entries {
            if self.is_enabled(&entry.manifest.id) {
                continue;
            }
            let code = entry.manifest.disabled_code.trim();
            if !code.is_empty() && seen.insert(code.to_string()) {
                codes.push(code.to_string());
            }
        }
        codes
    }

    /// Concatenated instructions of enabled plugins (`\n\n` separated).
    pub fn enabled_instructions(&self) -> String {
        self.entries
            .iter()
            .filter(|entry| self.is_enabled(&entry.manifest.id))
            .map(|entry| entry.manifest.instructions.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Isolation modes from all discovered plugins (enabled or not).
    pub fn isolation_modes(&self) -> Vec<PluginIsolationMode> {
        self.entries
            .iter()
            .filter_map(|entry| {
                let decl = entry.manifest.isolation.as_ref()?;
                Some(PluginIsolationMode {
                    plugin_id: entry.manifest.id.clone(),
                    mode: decl.mode.clone(),
                    aliases: decl.aliases.clone(),
                    protocol: decl.protocol.clone(),
                    priority: decl.priority,
                    enabled: self.is_enabled(&entry.manifest.id),
                })
            })
            .collect()
    }

    /// Isolation declarations of enabled plugins.
    pub fn enabled_isolation(&self) -> Vec<(&PluginEntry, &PluginIsolationDecl)> {
        self.entries
            .iter()
            .filter(|entry| self.is_enabled(&entry.manifest.id))
            .filter_map(|entry| entry.manifest.isolation.as_ref().map(|decl| (entry, decl)))
            .collect()
    }

    /// Data directory this registry was loaded from.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

/// Atomically toggle one plugin and persist `plugins.json`.
pub fn set_plugin_enabled(
    data_dir: &Path,
    id: &str,
    enabled: bool,
) -> Result<PluginRegistry, String> {
    let _guard = TOGGLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut registry = PluginRegistry::load(data_dir);
    registry.set_enabled(id, enabled)?;
    registry.save()?;
    Ok(registry)
}

/// Legacy `ui-settings.json` persisted Context Mode as a top-level `contextMode` boolean.
fn legacy_context_mode(data_dir: &Path) -> Option<bool> {
    let text = fs::read_to_string(data_dir.join("ui-settings.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("contextMode")
        .and_then(serde_json::Value::as_bool)
}
