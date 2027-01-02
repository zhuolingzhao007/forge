//! Role chat lane bridge routes (`/agent-lanes/open`, `/agent-lanes/list`).

use crate::host_runtime::forge_for;
use serde_json::{Value, json};
use std::path::Path;

pub(crate) fn open_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let project_id = params
        .get("projectId")
        .and_then(|v| v.as_str())
        .ok_or("missing projectId")?;
    let agent_id = params
        .get("agentId")
        .and_then(|v| v.as_str())
        .ok_or("missing agentId")?;
    let title = params.get("title").and_then(|v| v.as_str());
    let new_lane = params
        .get("newLane")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let forge = forge_for(data_dir)?;
    let lane = forge_application::agent_lanes::open_agent_lane(
        &forge.storage,
        project_id,
        agent_id,
        title,
        new_lane,
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({"lane": lane}).to_string())
}

pub(crate) fn list_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let project_id = params
        .get("projectId")
        .and_then(|v| v.as_str())
        .ok_or("missing projectId")?;
    let forge = forge_for(data_dir)?;
    let lanes = forge_application::agent_lanes::list_agent_lanes(&forge.storage, project_id)
        .map_err(|e| e.to_string())?;
    Ok(json!({"lanes": lanes}).to_string())
}
