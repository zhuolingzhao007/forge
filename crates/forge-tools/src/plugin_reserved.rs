//! Reserved tool-name guards: core tools and builtin-provider tools always win
//! over declarations from user/external plugins.

use std::collections::BTreeSet;

use forge_plugins::PluginEntry;
use forge_protocol::runtime::CustomToolSchema;

use crate::plugin_tools::{PluginTools, ToolPlugin};

pub(crate) fn core_tool(name: &str) -> bool {
    crate::TOOL_NAMES.contains(&name)
}

pub(crate) fn builtin_provider_owner<'a>(
    providers: &'a std::collections::BTreeMap<String, std::sync::Arc<dyn ToolPlugin>>,
    name: &str,
) -> Option<&'a str> {
    providers.iter().find_map(|(id, provider)| {
        provider
            .tools()
            .iter()
            .any(|tool| *tool == name)
            .then_some(id.as_str())
    })
}

pub(crate) fn owner_for<'a>(plugins: &'a PluginTools, name: &str) -> Option<&'a PluginEntry> {
    if core_tool(name) {
        return None;
    }
    if let Some(id) = builtin_provider_owner(plugins.providers(), name) {
        return plugins.registry().get(id);
    }
    plugins.registry().tool_owner(name)
}

pub(crate) fn advertised_tools(plugins: &PluginTools, allow_exec: bool) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    for entry in plugins.registry().list() {
        let id = &entry.manifest.id;
        if !plugins.registry().is_enabled(id) || !plugins.registry().is_compatible(id) {
            continue;
        }
        for tool in &entry.manifest.tools {
            if core_tool(&tool.name) {
                continue;
            }
            if let Some(builtin_id) = builtin_provider_owner(plugins.providers(), &tool.name) {
                if builtin_id != id.as_str() {
                    continue;
                }
            }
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

pub(crate) fn custom_tool_schemas(plugins: &PluginTools) -> Vec<CustomToolSchema> {
    let mut schemas = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in plugins.registry().list() {
        let id = &entry.manifest.id;
        if !plugins.registry().is_enabled(id) || !plugins.registry().is_compatible(id) {
            continue;
        }
        for tool in &entry.manifest.tools {
            if core_tool(&tool.name) {
                continue;
            }
            if let Some(builtin_id) = builtin_provider_owner(plugins.providers(), &tool.name) {
                if builtin_id != id.as_str() {
                    continue;
                }
            }
            if !seen.insert(tool.name.clone()) {
                continue;
            }
            let Some(parameters) = entry.manifest.input_schema_for(&tool.name) else {
                continue;
            };
            schemas.push(CustomToolSchema {
                name: tool.name.clone(),
                description: tool.description.clone(),
                parameters,
            });
        }
    }
    schemas
}
