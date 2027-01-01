//! Per-project role chat lanes: open (idempotent default or fresh lane) and list.

use crate::agents::AgentRegistry;
use forge_domain::{AgentDefinitionStatus, ForgeError};
use forge_store::{AgentChatLane, Storage};
use std::sync::Arc;

pub fn open_agent_lane(
    storage: &Arc<Storage>,
    project_id: &str,
    agent_id: &str,
    title: Option<&str>,
    new_lane: bool,
) -> Result<AgentChatLane, ForgeError> {
    let project_id = project_id.trim();
    let agent_id = agent_id.trim();
    if project_id.is_empty() || agent_id.is_empty() {
        return Err(ForgeError::InvalidInput(
            "projectId and agentId are required".into(),
        ));
    }
    let project = storage.project_for_workspace(project_id)?;
    let registry = AgentRegistry::new(storage.clone());
    let def = registry.get(agent_id)?;
    if def.status == AgentDefinitionStatus::Archived {
        return Err(ForgeError::InvalidInput(format!(
            "agent is archived: {}",
            def.id
        )));
    }
    let resolved_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            storage
                .get_agent_revision(def.id.as_str(), def.active_revision)
                .ok()
                .flatten()
                .map(|r| r.identity.name)
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| def.name.clone())
        });
    let uuid = uuid::Uuid::new_v4().simple().to_string();
    let lane_id = format!("lane-{uuid}");
    let thread_id = format!("agent-dm-{uuid}");
    Ok(storage.open_agent_chat_lane(
        project.id.as_str(),
        def.id.as_str(),
        &resolved_title,
        new_lane,
        &lane_id,
        &thread_id,
        forge_domain::now_millis(),
    )?)
}

pub fn list_agent_lanes(
    storage: &Storage,
    project_id: &str,
) -> Result<Vec<AgentChatLane>, ForgeError> {
    Ok(storage.list_agent_chat_lanes(project_id.trim())?)
}
