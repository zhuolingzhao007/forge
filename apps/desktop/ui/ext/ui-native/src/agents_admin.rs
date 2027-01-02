//! Role catalog management bridge routes (`/agents/detail`, `/agents/save`,
//! `/agents/duplicate`, `/agents/archive`).

use crate::host_runtime::forge_for;
use serde_json::{Value, json};
use std::path::Path;
use forge_application::SaveAgentInput;

fn required_str<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing {key}"))
}

pub(crate) fn detail_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_str(params, "id")?;
    let forge = forge_for(data_dir)?;
    let info = forge.agents().role_info(id).map_err(|e| e.to_string())?;
    Ok(json!({"agent": info}).to_string())
}

pub(crate) fn save_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let input: SaveAgentInput =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    let forge = forge_for(data_dir)?;
    let info = forge.agents().save_role(&input).map_err(|e| e.to_string())?;
    Ok(json!({"agent": info}).to_string())
}

pub(crate) fn duplicate_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_str(params, "id")?;
    let name = params.get("name").and_then(|v| v.as_str());
    let forge = forge_for(data_dir)?;
    let info = forge
        .agents()
        .duplicate_role(id, name)
        .map_err(|e| e.to_string())?;
    Ok(json!({"agent": info}).to_string())
}

pub(crate) fn archive_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_str(params, "id")?;
    let forge = forge_for(data_dir)?;
    forge.agents().archive_role(id).map_err(|e| e.to_string())?;
    Ok(json!({"ok": true}).to_string())
}
