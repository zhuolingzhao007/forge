//! `/plugins` and `/plugins/set` routes: list installed plugins and toggle them.

use serde_json::{Value, json};
use std::path::Path;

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
    let runtime = if manifest.runtime.is_some() {
        "process"
    } else {
        "builtin"
    };
    let settings: Vec<Value> = manifest
        .settings
        .iter()
        .map(|setting| {
            json!({
                "key": setting.key,
                "label": setting.label,
                "description": setting.description,
                "kind": setting.kind,
                "default": setting.default,
                "options": setting.options,
                "secret": setting.secret,
            })
        })
        .collect();
    let config = registry.config_for(&manifest.id);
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
        "runtime": runtime,
        "permissions": manifest.permissions,
        "compatible": registry.is_compatible(&manifest.id),
        "incompatibleReason": registry.incompatible_reason(&manifest.id),
        "settings": settings,
        "config": config,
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
    if id == "codegraph" {
        if let Ok(forge) = crate::host_runtime::forge_for(data_dir) {
            if let Ok(projects) = forge.projects.list() {
                for project in projects {
                    let _ = forge.prepare_project(forge_protocol::project::ProjectPrepareRequest {
                        project_id: project.id.to_string(),
                        action: Some(forge_protocol::project::ProjectAction::Check),
                        module: None,
                        collapsed: None,
                        provider: None,
                    });
                }
            }
        }
    }
    list_json(data_dir)
}

/// Validate and persist one plugin setting value, returning the updated list.
pub(crate) fn config_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_string(params, "id", "missing plugin id")?;
    let key = required_string(params, "key", "missing plugin setting key")?;
    let value = params
        .get("value")
        .cloned()
        .ok_or_else(|| "missing plugin setting value".to_string())?;
    forge_plugins::set_plugin_config(data_dir, &id, &key, value)?;
    list_json(data_dir)
}

/// Install a local plugin directory, returning the updated plugin list.
pub(crate) fn install_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let path = required_string(params, "path", "missing plugin source path")?;
    forge_plugins::install_plugin_from_dir(data_dir, Path::new(&path))?;
    list_json(data_dir)
}

/// Remove an installed user plugin, returning the updated plugin list.
pub(crate) fn remove_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_string(params, "id", "missing plugin id")?;
    forge_plugins::remove_plugin(data_dir, &id)?;
    list_json(data_dir)
}

fn required_string(params: &Value, field: &str, missing: &str) -> Result<String, String> {
    params
        .get(field)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| missing.to_string())
}
