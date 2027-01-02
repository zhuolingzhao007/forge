//! Plugin config validation and persistence.

use std::path::Path;

use serde_json::Value;

use crate::manifest::PluginSettingDecl;
use crate::registry::{PluginRegistry, TOGGLE_LOCK};

/// Validate one value against a declared setting kind and select options.
pub(crate) fn validate_setting_value(
    setting: &PluginSettingDecl,
    value: &Value,
) -> Result<(), String> {
    let valid = match setting.kind.as_str() {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "select" => value
            .as_str()
            .map(|text| setting.options.iter().any(|option| option == text))
            .unwrap_or(false),
        _ => false,
    };
    if !valid {
        return Err(format!(
            "invalid value for setting `{}` of kind `{}`",
            setting.key, setting.kind
        ));
    }
    Ok(())
}

/// Validate and persist one plugin setting value.
pub fn set_plugin_config(
    data_dir: &Path,
    id: &str,
    key: &str,
    value: Value,
) -> Result<PluginRegistry, String> {
    let _guard = TOGGLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut registry = PluginRegistry::load(data_dir);
    let setting = registry
        .get(id)
        .ok_or_else(|| format!("unknown plugin: {id}"))?
        .manifest
        .setting(key)
        .cloned()
        .ok_or_else(|| format!("plugin `{id}` has no setting `{key}`"))?;
    validate_setting_value(&setting, &value)?;
    registry
        .config
        .entry(id.to_string())
        .or_default()
        .insert(key.to_string(), value);
    registry.save()?;
    Ok(registry)
}
