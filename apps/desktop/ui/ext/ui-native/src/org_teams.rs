//! Org team template bridge routes (`/teams/list`, `/teams/detail`,
//! `/teams/save`, `/teams/duplicate`, `/teams/archive`).

use crate::host_runtime::forge_for;
use serde_json::{Value, json};
use std::path::Path;
use forge_application::org_team::SaveOrgTeamInput;
use forge_application::TeamService;

fn required_str<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing {key}"))
}

pub(crate) fn list_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let include_archived = params
        .get("includeArchived")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let teams = TeamService::new(forge.storage.clone())
        .list_org_teams(include_archived)
        .map_err(|e| e.to_string())?;
    Ok(json!({"teams": teams}).to_string())
}

pub(crate) fn detail_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_str(params, "id")?;
    let forge = forge_for(data_dir)?;
    let team = TeamService::new(forge.storage.clone())
        .org_team_detail(id)
        .map_err(|e| e.to_string())?;
    Ok(json!({"team": team}).to_string())
}

pub(crate) fn save_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let input: SaveOrgTeamInput =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    let forge = forge_for(data_dir)?;
    let team = TeamService::new(forge.storage.clone())
        .save_org_template(&input)
        .map_err(|e| e.to_string())?;
    Ok(json!({"team": team}).to_string())
}

pub(crate) fn duplicate_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_str(params, "id")?;
    let name = params.get("name").and_then(|v| v.as_str());
    let forge = forge_for(data_dir)?;
    let team = TeamService::new(forge.storage.clone())
        .duplicate_org_team(id, name)
        .map_err(|e| e.to_string())?;
    Ok(json!({"team": team}).to_string())
}

pub(crate) fn archive_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = required_str(params, "id")?;
    let forge = forge_for(data_dir)?;
    TeamService::new(forge.storage.clone())
        .archive_org_team(id)
        .map_err(|e| e.to_string())?;
    Ok(json!({"ok": true}).to_string())
}
