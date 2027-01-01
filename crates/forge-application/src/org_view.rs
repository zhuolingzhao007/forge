//! Pure DTO projection for org team bridge responses (`/teams/*`).

use crate::agents::AgentRegistry;
use crate::org_team::member_slot_key;
use forge_domain::{TeamDefinition, TeamDefinitionStatus, TeamMemberDefinition, TeamRevision};
use forge_store::Storage;
use serde_json::{json, Value};
use std::sync::Arc;

fn slot_json(member: &TeamMemberDefinition, agent_name: &str) -> Value {
    json!({
        "slotId": member_slot_key(member.slot_id.as_deref(), member.agent_id.as_str()),
        "agentId": member.agent_id.as_str(),
        "agentName": agent_name,
        "parentSlot": member.parent_slot,
        "responsibility": member.responsibility,
        "required": member.required,
        "maxSwarm": member.max_swarm,
        "overrides": member.overrides,
    })
}

pub(crate) fn team_detail_json(
    storage: &Arc<Storage>,
    def: &TeamDefinition,
    rev: &TeamRevision,
) -> Value {
    let registry = AgentRegistry::new(storage.clone());
    let slots: Vec<Value> = rev
        .members
        .iter()
        .map(|m| {
            let name = registry
                .get(m.agent_id.as_str())
                .map(|d| d.name)
                .ok()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| m.agent_id.as_str().to_string());
            slot_json(m, &name)
        })
        .collect();
    json!({
        "id": def.id.as_str(),
        "name": rev.identity.name,
        "description": rev.identity.description,
        "builtin": def.id.as_str().starts_with("builtin:"),
        "archived": def.status == TeamDefinitionStatus::Archived,
        "status": def.status.as_str(),
        "revision": rev.revision,
        "activeRevision": def.active_revision,
        "memberCount": rev.members.len(),
        "createdAt": def.created_at,
        "updatedAt": def.updated_at,
        "approverTitle": rev.approver_title,
        "coordination": rev.coordination.as_str(),
        "maxActiveAgents": rev.membership_policy.max_active_agents,
        "allowTemporaryAgents": rev.membership_policy.allow_temporary_agents,
        "slots": slots,
        "edges": rev.org_edges,
        "landing": rev.landing.clone().unwrap_or_default(),
        "claimGate": rev.claim_gate,
    })
}

pub(crate) fn team_summary_json(def: &TeamDefinition, member_count: usize) -> Value {
    json!({
        "id": def.id.as_str(),
        "name": def.name,
        "description": def.description,
        "builtin": def.id.as_str().starts_with("builtin:"),
        "archived": def.status == TeamDefinitionStatus::Archived,
        "status": def.status.as_str(),
        "activeRevision": def.active_revision,
        "memberCount": member_count,
        "createdAt": def.created_at,
        "updatedAt": def.updated_at,
    })
}
