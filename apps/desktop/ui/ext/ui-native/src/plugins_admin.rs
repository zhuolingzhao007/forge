//! `/plugins` and `/plugins/set` routes: list installed plugins and toggle them.

use super::*;

fn plugin_json(
    registry: &forge_plugins::PluginRegistry,
    entry: &forge_plugins::PluginEntry,
) -> Value {
    let manifest = &entry.manifest;
    let source = match entry.source {
        forge_plugins::PluginSource::Builtin => "builtin",
        forge_plugins::PluginSource::User => "user",
    };
    let tools: Vec<Value> = manifest
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "readonly": tool.readonly,
                "requiresExec": tool.requires_exec,
            })
        })
        .collect();
    let isolation = manifest.isolation.as_ref().map(|isolation| {
        let available = if isolation.protocol == "layerfs-cli" {
            forge_workspace::find_layerfs().is_some()
        } else {
            true
        };
        json!({
            "mode": isolation.mode,
            "protocol": isolation.protocol,
            "aliases": isolation.aliases,
            "priority": isolation.priority,
            "available": available,
        })
    });
    json!({
        "id": manifest.id,
        "name": manifest.name,
        "version": manifest.version,
        "description": manifest.description,
        "category": manifest.category,
        "enabled": registry.is_enabled(&manifest.id),
        "defaultEnabled": manifest.default_enabled,
        "source": source,
        "tools": tools,
        "isolation": isolation,
    })
}

/// JSON route response for listing installed plugins and their capabilities.
pub(crate) fn list_json(data_dir: &Path) -> Result<String, String> {
    let registry = forge_plugins::PluginRegistry::load(data_dir);
    let plugins: Vec<Value> = registry
        .list()
        .iter()
        .map(|entry| plugin_json(&registry, entry))
        .collect();
    Ok(json!({"plugins": plugins, "errors": registry.errors()}).to_string())
}

/// Toggle a plugin's enabled state and return the updated plugin list.
pub(crate) fn set_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = params
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing plugin id".to_string())?;
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| "missing enabled flag".to_string())?;
    forge_plugins::set_plugin_enabled(data_dir, id, enabled)?;
    list_json(data_dir)
}
