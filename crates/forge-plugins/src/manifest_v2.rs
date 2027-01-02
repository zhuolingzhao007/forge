//! Manifest v2 validation and compatibility helpers.

use std::collections::BTreeSet;

use crate::manifest::{
    host_version, is_valid_slug, PluginManifest, PluginSettingDecl, ALLOWED_PERMISSIONS,
    ALLOWED_SETTING_KINDS,
};

/// Parse a `major.minor.patch` version triple with digit-only components.
fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let mut parts = value.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    let patch = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let parse = |part: &str| -> Option<u64> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    };
    Some((parse(major)?, parse(minor)?, parse(patch)?))
}

impl PluginManifest {
    /// Check `engines.forge` against the running host version.
    pub fn compatible(&self) -> Result<(), String> {
        let Some(required) = self.engines.forge.as_deref() else {
            return Ok(());
        };
        let required_version = parse_version(required).ok_or_else(|| {
            format!("invalid engines.forge version `{required}`: expected major.minor.patch")
        })?;
        let host = host_version();
        let host_triple = parse_version(host).unwrap_or((0, 0, 0));
        if host_triple < required_version {
            return Err(format!(
                "requires Forge >= {required}, host is {host}"
            ));
        }
        Ok(())
    }

    /// Whether the manifest declares the given permission.
    pub fn permission_granted(&self, permission: &str) -> bool {
        self.permissions.iter().any(|p| p == permission)
    }

    /// Parsed JSON Schema for a declared tool, when present.
    pub fn input_schema_for(&self, tool: &str) -> Option<serde_json::Value> {
        let decl = self.tool(tool)?;
        let text = decl.input_schema.as_deref()?;
        serde_json::from_str(text).ok()
    }

    /// Look up a declared setting by key.
    pub fn setting(&self, key: &str) -> Option<&PluginSettingDecl> {
        self.settings.iter().find(|s| s.key == key)
    }
}

/// Validate and normalize v2 manifest fields in place.
pub(crate) fn validate_manifest_v2(manifest: &mut PluginManifest) -> Result<(), String> {
    validate_permissions(manifest)?;
    validate_engines(manifest)?;
    validate_tools(manifest)?;
    validate_runtime(manifest)?;
    validate_settings(manifest)?;
    Ok(())
}

fn validate_permissions(manifest: &mut PluginManifest) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::new();
    for raw in &manifest.permissions {
        let permission = raw.trim().to_string();
        if !ALLOWED_PERMISSIONS.contains(&permission.as_str()) {
            return Err(format!(
                "plugin `{}` declares unknown permission `{permission}`",
                manifest.id
            ));
        }
        if seen.insert(permission.clone()) {
            normalized.push(permission);
        }
    }
    manifest.permissions = normalized;
    Ok(())
}

fn validate_engines(manifest: &mut PluginManifest) -> Result<(), String> {
    if let Some(version) = &mut manifest.engines.forge {
        *version = version.trim().to_string();
        if parse_version(version).is_none() {
            return Err(format!(
                "plugin `{}` has invalid engines.forge version `{version}`: expected major.minor.patch",
                manifest.id
            ));
        }
    }
    Ok(())
}

fn validate_tools(manifest: &mut PluginManifest) -> Result<(), String> {
    for tool in &manifest.tools {
        if let Some(schema) = tool.input_schema.as_deref() {
            validate_input_schema(manifest, &tool.name, schema)?;
        }
    }
    Ok(())
}

fn validate_input_schema(
    manifest: &PluginManifest,
    tool_name: &str,
    schema: &str,
) -> Result<(), String> {
    let value: serde_json::Value = serde_json::from_str(schema).map_err(|err| {
        format!(
            "plugin `{}` tool `{tool_name}` has invalid input_schema JSON: {err}",
            manifest.id
        )
    })?;
    let object = value.as_object().ok_or_else(|| {
        format!(
            "plugin `{}` tool `{tool_name}` input_schema must be a JSON object",
            manifest.id
        )
    })?;
    if object.get("type").and_then(serde_json::Value::as_str) != Some("object") {
        return Err(format!(
            "plugin `{}` tool `{tool_name}` input_schema must have \"type\":\"object\"",
            manifest.id
        ));
    }
    Ok(())
}

fn validate_runtime(manifest: &mut PluginManifest) -> Result<(), String> {
    let Some(runtime) = &mut manifest.runtime else {
        return Ok(());
    };
    runtime.kind = runtime.kind.trim().to_string();
    if runtime.kind != "process" {
        return Err(format!(
            "plugin `{}` has unsupported runtime kind `{}`",
            manifest.id, runtime.kind
        ));
    }
    runtime.command = runtime.command.trim().to_string();
    if runtime.command.is_empty() {
        return Err(format!(
            "plugin `{}` runtime command must not be empty",
            manifest.id
        ));
    }
    if !(100..=600_000).contains(&runtime.timeout_ms) {
        return Err(format!(
            "plugin `{}` runtime timeout_ms {} is out of range 100..=600000",
            manifest.id, runtime.timeout_ms
        ));
    }
    if manifest.tools.is_empty() {
        return Err(format!(
            "plugin `{}` declares a runtime but no tools",
            manifest.id
        ));
    }
    if !manifest.permissions.iter().any(|p| p == "tools") {
        return Err(format!(
            "plugin `{}` declares a runtime but not the `tools` permission",
            manifest.id
        ));
    }
    for tool in &manifest.tools {
        let schema = tool.input_schema.as_deref().ok_or_else(|| {
            format!(
                "plugin `{}` runtime tool `{}` is missing input_schema",
                manifest.id, tool.name
            )
        })?;
        validate_input_schema(manifest, &tool.name, schema)?;
    }
    Ok(())
}

fn validate_settings(manifest: &mut PluginManifest) -> Result<(), String> {
    let mut seen_keys = BTreeSet::new();
    let id = manifest.id.clone();
    for setting in &mut manifest.settings {
        setting.key = setting.key.trim().to_string();
        if !is_valid_slug(&setting.key) {
            return Err(format!(
                "plugin `{}` declares invalid setting key `{}`",
                id, setting.key
            ));
        }
        if !seen_keys.insert(setting.key.clone()) {
            return Err(format!(
                "plugin `{}` declares duplicate setting key `{}`",
                id, setting.key
            ));
        }
        if setting.label.trim().is_empty() {
            setting.label = setting.key.clone();
        }
        setting.kind = setting.kind.trim().to_string();
        if !ALLOWED_SETTING_KINDS.contains(&setting.kind.as_str()) {
            return Err(format!(
                "plugin `{}` setting `{}` has invalid kind `{}`",
                id, setting.key, setting.kind
            ));
        }
        if setting.kind == "select" && setting.options.is_empty() {
            return Err(format!(
                "plugin `{}` select setting `{}` must declare options",
                id, setting.key
            ));
        }
        validate_setting_default(&id, setting)?;
    }
    Ok(())
}

fn validate_setting_default(
    plugin_id: &str,
    setting: &PluginSettingDecl,
) -> Result<(), String> {
    let Some(default) = &setting.default else {
        return Ok(());
    };
    let valid = match setting.kind.as_str() {
        "string" => default.is_string(),
        "boolean" => default.is_boolean(),
        "number" => default.is_number(),
        "select" => default
            .as_str()
            .map(|value| setting.options.iter().any(|option| option == value))
            .unwrap_or(false),
        _ => false,
    };
    if !valid {
        return Err(format!(
            "plugin `{}` setting `{}` default does not match kind `{}`",
            plugin_id, setting.key, setting.kind
        ));
    }
    Ok(())
}
