//! Agent preset listing for the desktop composer selector.

use super::*;

/// `/agents` → active agent definitions with their active revision summary.
pub(crate) fn list_route(data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let registry = forge.agents();
    let definitions = registry.list(false).map_err(|e| e.to_string())?;
    let agents: Vec<Value> = definitions
        .into_iter()
        .map(|def| {
            let id_text = def.id.as_str();
            let revision = registry.revision(id_text, def.active_revision).ok();
            let name = revision
                .as_ref()
                .map(|r| r.identity.name.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| def.name.clone());
            let description = revision
                .as_ref()
                .map(|r| r.identity.description.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| def.description.clone());
            json!({
                "id": id_text,
                "alias": id_text.strip_prefix("builtin:").unwrap_or(id_text),
                "name": name,
                "description": description,
                "instructions": revision.as_ref().map(|r| r.instructions.clone()).unwrap_or_default(),
                "skills": revision.as_ref().map(|r| r.skills.all()).unwrap_or_default(),
                "tools": revision.as_ref().map(|r| r.tools.all()).unwrap_or_default(),
                "builtin": id_text.starts_with("builtin:"),
                "revision": def.active_revision,
            })
        })
        .collect();
    Ok(json!({"agents": agents}).to_string())
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
