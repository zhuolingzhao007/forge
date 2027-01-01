//! Builtin `builtin:engineering-org` template seed definition.

use crate::org_team::{OrgSlotInput, SaveOrgTeamInput};
use forge_domain::org::{OrgEdge, OrgEdgeKind};

fn slot(
    slot_id: &str,
    agent_id: &str,
    parent: Option<&str>,
    responsibility: &str,
    max_swarm: u32,
) -> OrgSlotInput {
    OrgSlotInput {
        slot_id: slot_id.to_string(),
        agent_id: agent_id.to_string(),
        parent_slot: parent.map(str::to_string),
        responsibility: Some(responsibility.to_string()),
        required: true,
        max_swarm: Some(max_swarm),
        overrides: None,
    }
}

fn edge(from: &str, to: &str, kind: OrgEdgeKind) -> OrgEdge {
    OrgEdge {
        from_slot: from.to_string(),
        to_slot: to.to_string(),
        kind,
    }
}

pub(crate) fn builtin_org_input() -> SaveOrgTeamInput {
    use OrgEdgeKind::{Chat, Land, Report, ReviewPr};
    SaveOrgTeamInput {
        id: Some("builtin:engineering-org".to_string()),
        base_revision: None,
        name: "Engineering Organization".to_string(),
        description: Some(
            "Default software engineering org with research, management, execution and landing roles."
                .to_string(),
        ),
        approver_title: Some("Engineering Manager".to_string()),
        coordination: Some("lead_worker".to_string()),
        max_active_agents: Some(4),
        allow_temporary_agents: Some(true),
        landing: None,
        claim_gate: None,
        slots: vec![
            slot("researcher", "builtin:researcher", None, "Technical research and problem framing", 1),
            slot("engineering-manager", "builtin:engineering-manager", None, "Delivery management, decomposition and review", 1),
            slot("backlog", "builtin:backlog", Some("researcher"), "Backlog grooming and requirement clarification", 1),
            slot("research", "builtin:research", Some("researcher"), "Focused investigation and evidence gathering", 2),
            slot("formalizer", "builtin:formalizer", Some("researcher"), "Specification and acceptance criteria formalization", 1),
            slot("executor", "builtin:executor", Some("engineering-manager"), "Implementation within assigned task scope", 4),
            slot("perf-demon", "builtin:perf-demon", Some("engineering-manager"), "Performance analysis and optimization", 2),
            slot("lander", "builtin:lander", Some("engineering-manager"), "Final review and landing changes to main", 1),
        ],
        edges: vec![
            edge("engineering-manager", "researcher", Chat),
            edge("researcher", "engineering-manager", ReviewPr),
            edge("lander", "main", Land),
            edge("backlog", "researcher", Report),
            edge("research", "researcher", Report),
            edge("formalizer", "researcher", Report),
            edge("executor", "engineering-manager", Report),
            edge("perf-demon", "engineering-manager", Report),
            edge("lander", "engineering-manager", Report),
        ],
    }
}
