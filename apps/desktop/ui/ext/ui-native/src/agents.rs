//! Agent preset listing for the desktop composer selector and role catalog.

use crate::host_runtime::forge_for;
use serde_json::json;
use std::path::Path;

/// `/agents` → active (non-archived) agent definitions in the full RoleInfo shape.
pub(crate) fn list_route(data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let registry = forge.agents();
    let agents = registry.list_role_infos(false).map_err(|e| e.to_string())?;
    Ok(json!({"agents": agents}).to_string())
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
