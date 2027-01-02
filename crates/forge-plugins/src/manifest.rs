//! Plugin manifest schema, parsing, validation and builtin manifests.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::manifest_v2::validate_manifest_v2;

pub const DEFAULT_DISABLED_CODE: &str = "PLUGIN_DISABLED";
pub const DEFAULT_DISABLED_MESSAGE: &str = "plugin is disabled for this run";
/// Permissions a plugin manifest may declare.
pub const ALLOWED_PERMISSIONS: &[&str] = &["tools", "host.storage", "host.config", "host.log"];
/// Supported setting value kinds for plugin settings schema.
pub const ALLOWED_SETTING_KINDS: &[&str] = &["string", "boolean", "number", "select"];
/// External plugin JSON-RPC protocol version.
pub const PROTOCOL_VERSION: &str = "1.0";

/// Host Forge version used for `engines.forge` compatibility checks.
pub fn host_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Builtin plugin manifests compiled into the host binary.
pub const BUILTIN_MANIFESTS: &[(&str, &str)] = &[
    (
        "context-mode",
        include_str!("../../../resources/plugins/context-mode/plugin.toml"),
    ),
    (
        "layerfs",
        include_str!("../../../resources/plugins/layerfs/plugin.toml"),
    ),
    (
        "codegraph",
        include_str!("../../../resources/plugins/codegraph/plugin.toml"),
    ),
];

fn default_version() -> String {
    "1.0.0".to_string()
}

/// One tool declared by a plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginToolDecl {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub requires_exec: bool,
    #[serde(default)]
    pub input_schema: Option<String>,
}

/// Minimum host version requirements declared by a plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginEngines {
    #[serde(default)]
    pub forge: Option<String>,
}

/// External process runtime declaration for a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRuntimeDecl {
    #[serde(default = "default_runtime_kind")]
    pub kind: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

fn default_runtime_kind() -> String {
    "process".to_string()
}

fn default_timeout_ms() -> u64 {
    30_000
}

/// One setting declared in a plugin's settings schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginSettingDecl {
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_setting_kind")]
    pub kind: String,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub secret: bool,
}

fn default_setting_kind() -> String {
    "string".to_string()
}

/// Optional isolation mode declared by a plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginIsolationDecl {
    /// Isolation mode id (normalized lowercase, e.g. `layerfs`).
    pub mode: String,
    /// Provider protocol adapter the host uses (`layerfs-cli`, ...).
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub priority: u32,
}

/// Parsed `plugin.toml`: what the plugin contributes and how it is configured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub default_enabled: bool,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub disabled_code: String,
    #[serde(default)]
    pub disabled_message: String,
    #[serde(default)]
    pub tools: Vec<PluginToolDecl>,
    #[serde(default)]
    pub isolation: Option<PluginIsolationDecl>,
    #[serde(default)]
    pub engines: PluginEngines,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub runtime: Option<PluginRuntimeDecl>,
    #[serde(default)]
    pub settings: Vec<PluginSettingDecl>,
}

impl PluginManifest {
    /// Look up a tool declaration by name.
    pub fn tool(&self, name: &str) -> Option<&PluginToolDecl> {
        self.tools.iter().find(|t| t.name == name)
    }
}

/// Slug rule shared by plugin ids, tool names and isolation modes/aliases:
/// `[a-z0-9][a-z0-9_-]*`.
pub(crate) fn is_valid_slug(value: &str) -> bool {
    let mut bytes = value.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Parse and validate a single plugin manifest from TOML text.
pub fn parse_manifest(text: &str) -> Result<PluginManifest, String> {
    let mut manifest: PluginManifest =
        toml::from_str(text).map_err(|e| format!("invalid plugin manifest TOML: {e}"))?;

    if !is_valid_slug(&manifest.id) {
        return Err(format!(
            "invalid plugin id `{}`: must match [a-z0-9][a-z0-9_-]*",
            manifest.id
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err(format!("plugin `{}` has an empty name", manifest.id));
    }
    if manifest.disabled_code.trim().is_empty() {
        manifest.disabled_code = DEFAULT_DISABLED_CODE.to_string();
    }
    if manifest.disabled_message.trim().is_empty() {
        manifest.disabled_message = DEFAULT_DISABLED_MESSAGE.to_string();
    }

    let mut seen_tools = BTreeSet::new();
    for tool in &mut manifest.tools {
        tool.name = tool.name.trim().to_string();
        if !is_valid_slug(&tool.name) {
            return Err(format!(
                "plugin `{}` declares invalid tool name `{}`",
                manifest.id, tool.name
            ));
        }
        if !seen_tools.insert(tool.name.clone()) {
            return Err(format!(
                "plugin `{}` declares duplicate tool name `{}`",
                manifest.id, tool.name
            ));
        }
    }

    if let Some(isolation) = &mut manifest.isolation {
        isolation.mode = isolation.mode.trim().to_ascii_lowercase();
        isolation.protocol = isolation.protocol.trim().to_string();
        if !is_valid_slug(&isolation.mode) {
            return Err(format!(
                "plugin `{}` declares invalid isolation mode `{}`",
                manifest.id, isolation.mode
            ));
        }
        let mut seen_aliases = BTreeSet::new();
        for alias in &mut isolation.aliases {
            *alias = alias.trim().to_ascii_lowercase();
            if !is_valid_slug(alias) {
                return Err(format!(
                    "plugin `{}` declares invalid isolation alias `{}`",
                    manifest.id, alias
                ));
            }
            if !seen_aliases.insert(alias.clone()) {
                return Err(format!(
                    "plugin `{}` declares duplicate isolation alias `{}`",
                    manifest.id, alias
                ));
            }
        }
    }

    validate_manifest_v2(&mut manifest)?;

    Ok(manifest)
}

/// Parse the builtin manifests compiled into the host.
pub fn builtin_manifests() -> Vec<PluginManifest> {
    let mut manifests: Vec<PluginManifest> = BUILTIN_MANIFESTS
        .iter()
        .map(|(id, text)| {
            parse_manifest(text)
                .unwrap_or_else(|err| panic!("invalid builtin plugin manifest `{id}`: {err}"))
        })
        .collect();
    manifests.sort_by(|a, b| a.id.cmp(&b.id));
    manifests
}

/// Cross-manifest validation: unique plugin ids, unique tool names, unique
/// isolation modes and aliases. Returns human-readable problems.
pub fn validate_manifests(manifests: &[PluginManifest]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut seen_ids: BTreeMap<&str, usize> = BTreeMap::new();
    let mut seen_tools: BTreeMap<&str, &str> = BTreeMap::new();
    let mut seen_names: BTreeMap<&str, &str> = BTreeMap::new();

    for manifest in manifests {
        if !is_valid_slug(&manifest.id) {
            errors.push(format!(
                "invalid plugin id `{}`: must match [a-z0-9][a-z0-9_-]*",
                manifest.id
            ));
        }
        if manifest.name.trim().is_empty() {
            errors.push(format!("plugin `{}` has an empty name", manifest.id));
        }
        if let Some(previous) = seen_ids.insert(&manifest.id, 1) {
            let _ = previous;
            errors.push(format!("duplicate plugin id `{}`", manifest.id));
        }

        let mut local_tools: BTreeSet<&str> = BTreeSet::new();
        for tool in &manifest.tools {
            if !is_valid_slug(&tool.name) {
                errors.push(format!(
                    "plugin `{}` declares invalid tool name `{}`",
                    manifest.id, tool.name
                ));
            }
            if !local_tools.insert(&tool.name) {
                errors.push(format!(
                    "plugin `{}` declares duplicate tool name `{}`",
                    manifest.id, tool.name
                ));
            }
            if let Some(owner) = seen_tools.get(tool.name.as_str()) {
                if *owner != manifest.id {
                    errors.push(format!(
                        "duplicate tool name `{}` declared by plugins `{}` and `{}`",
                        tool.name, owner, manifest.id
                    ));
                }
            } else {
                seen_tools.insert(&tool.name, &manifest.id);
            }
        }

        if let Some(isolation) = &manifest.isolation {
            if !is_valid_slug(&isolation.mode) {
                errors.push(format!(
                    "plugin `{}` declares invalid isolation mode `{}`",
                    manifest.id, isolation.mode
                ));
            }
            if let Some(owner) = seen_names.get(isolation.mode.as_str()) {
                errors.push(format!(
                    "duplicate isolation mode `{}` declared by plugins `{}` and `{}`",
                    isolation.mode, owner, manifest.id
                ));
            } else {
                seen_names.insert(&isolation.mode, &manifest.id);
            }
            for alias in &isolation.aliases {
                if !is_valid_slug(alias) {
                    errors.push(format!(
                        "plugin `{}` declares invalid isolation alias `{}`",
                        manifest.id, alias
                    ));
                }
                if let Some(owner) = seen_names.get(alias.as_str()) {
                    errors.push(format!(
                        "duplicate isolation alias/mode `{}` declared by plugins `{}` and `{}`",
                        alias, owner, manifest.id
                    ));
                } else {
                    seen_names.insert(alias, &manifest.id);
                }
            }
        }
    }

    errors
}
