use super::*;

#[derive(Debug, Deserialize)]
pub(super) struct RawTeamManifest {
    pub(super) team: RawTeamSection,
    #[serde(default)]
    pub(super) coordination: RawCoordination,
    #[serde(default)]
    pub(super) membership: RawMembership,
    #[serde(default)]
    pub(super) selection: RawSelection,
    #[serde(default)]
    pub(super) communication: RawCommunication,
    #[serde(default)]
    pub(super) execution: RawExecution,
    #[serde(default)]
    pub(super) evolution: RawEvolution,
    #[serde(default)]
    pub(super) members: Vec<RawMember>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawTeamSection {
    #[serde(default)]
    pub(super) id: Option<String>,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) version: Option<String>,
    #[serde(default)]
    pub(super) description: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawCoordination {
    #[serde(default)]
    pub(super) mode: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawMembership {
    #[serde(default)]
    pub(super) dynamic: Option<bool>,
    #[serde(default)]
    pub(super) allow_temporary_agents: Option<bool>,
    #[serde(default)]
    pub(super) max_members: Option<u32>,
    #[serde(default)]
    pub(super) max_active_agents: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawSelection {
    #[serde(default)]
    pub(super) weights: RawWeights,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawWeights {
    #[serde(default)]
    pub(super) capability: Option<f32>,
    #[serde(default)]
    pub(super) historical_quality: Option<f32>,
    #[serde(default)]
    pub(super) project_affinity: Option<f32>,
    #[serde(default)]
    pub(super) context_reuse: Option<f32>,
    #[serde(default)]
    pub(super) cost: Option<f32>,
    #[serde(default)]
    pub(super) delay: Option<f32>,
    #[serde(default)]
    pub(super) coordination: Option<f32>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawCommunication {
    #[serde(default)]
    pub(super) broadcast: Option<String>,
    #[serde(default)]
    pub(super) prefer_artifacts: Option<bool>,
    #[serde(default)]
    pub(super) prefer_contracts: Option<bool>,
    #[serde(default)]
    pub(super) max_question_depth: Option<u32>,
    #[serde(default)]
    pub(super) max_followups_per_question: Option<u32>,
    #[serde(default)]
    pub(super) max_delegation_depth: Option<u32>,
    #[serde(default)]
    pub(super) max_pending_questions_per_agent: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawExecution {
    #[serde(default)]
    pub(super) planning: Option<String>,
    #[serde(default)]
    pub(super) workspace: Option<String>,
    #[serde(default)]
    pub(super) integration: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawEvolution {
    #[serde(default)]
    pub(super) enabled: Option<bool>,
    #[serde(default)]
    pub(super) collect_observations: Option<bool>,
    #[serde(default)]
    pub(super) allow_candidate_generation: Option<bool>,
    #[serde(default)]
    pub(super) automatic_promotion: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawMember {
    pub(super) agent: String,
    #[serde(default)]
    pub(super) revision: Option<u64>,
    #[serde(default)]
    pub(super) responsibility: Option<String>,
    #[serde(default)]
    pub(super) required: Option<bool>,
}

pub(super) fn build_team_revision(
    raw: RawTeamManifest,
    team_id: &str,
    revision: u64,
    name_override: Option<&str>,
    created_at: i64,
) -> Result<TeamRevision, ForgeError> {
    validate_team_id(team_id)?;
    let name = name_override
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| raw.team.name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .ok_or_else(|| ForgeError::InvalidInput("[team].name is required".into()))?;
    let description = raw.team.description.unwrap_or_default().trim().to_string();
    let coordination = match raw.coordination.mode.as_deref() {
        Some(mode) if !mode.trim().is_empty() => CoordinationMode::parse(mode).ok_or_else(|| {
            ForgeError::InvalidInput(format!(
                "invalid coordination mode '{mode}' (expected single, lead_worker, peer, parallel, generator_reviewer, competitive, dynamic or adaptive)"
            ))
        })?,
        _ => CoordinationMode::Adaptive,
    };
    let default_membership = MembershipPolicy::default();
    let membership_policy = MembershipPolicy {
        dynamic: raw.membership.dynamic.unwrap_or(default_membership.dynamic),
        allow_temporary_agents: raw
            .membership
            .allow_temporary_agents
            .unwrap_or(default_membership.allow_temporary_agents),
        max_members: raw.membership.max_members.unwrap_or(default_membership.max_members).max(1),
        max_active_agents: raw
            .membership
            .max_active_agents
            .unwrap_or(default_membership.max_active_agents)
            .max(1),
    };
    let default_weights = SelectionPolicy::default();
    let selection_policy = SelectionPolicy {
        capability_weight: raw.selection.weights.capability.unwrap_or(default_weights.capability_weight),
        historical_quality_weight: raw
            .selection
            .weights
            .historical_quality
            .unwrap_or(default_weights.historical_quality_weight),
        project_affinity_weight: raw
            .selection
            .weights
            .project_affinity
            .unwrap_or(default_weights.project_affinity_weight),
        context_reuse_weight: raw
            .selection
            .weights
            .context_reuse
            .unwrap_or(default_weights.context_reuse_weight),
        cost_weight: raw.selection.weights.cost.unwrap_or(default_weights.cost_weight),
        delay_weight: raw.selection.weights.delay.unwrap_or(default_weights.delay_weight),
        coordination_weight: raw
            .selection
            .weights
            .coordination
            .unwrap_or(default_weights.coordination_weight),
    };
    let default_comm = CommunicationPolicy::default();
    let communication_policy = CommunicationPolicy {
        broadcast: raw
            .communication
            .broadcast
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(default_comm.broadcast),
        prefer_artifacts: raw.communication.prefer_artifacts.unwrap_or(default_comm.prefer_artifacts),
        prefer_contracts: raw.communication.prefer_contracts.unwrap_or(default_comm.prefer_contracts),
        max_question_depth: raw
            .communication
            .max_question_depth
            .unwrap_or(default_comm.max_question_depth),
        max_followups_per_question: raw
            .communication
            .max_followups_per_question
            .unwrap_or(default_comm.max_followups_per_question),
        max_delegation_depth: raw
            .communication
            .max_delegation_depth
            .unwrap_or(default_comm.max_delegation_depth),
        max_pending_questions_per_agent: raw
            .communication
            .max_pending_questions_per_agent
            .unwrap_or(default_comm.max_pending_questions_per_agent),
    };
    let default_exec = TeamExecutionPolicy::default();
    let execution_policy = TeamExecutionPolicy {
        planning: raw.execution.planning.unwrap_or(default_exec.planning),
        workspace: raw.execution.workspace.unwrap_or(default_exec.workspace),
        integration: raw.execution.integration.unwrap_or(default_exec.integration),
    };
    let enabled = raw.evolution.enabled.unwrap_or(false);
    let evolution_policy = EvolutionPolicy {
        collect_observations: raw.evolution.collect_observations.unwrap_or(enabled),
        allow_candidate_generation: raw.evolution.allow_candidate_generation.unwrap_or(enabled),
        automatic_promotion: raw.evolution.automatic_promotion.unwrap_or(false),
    };
    let mut members = Vec::with_capacity(raw.members.len());
    for raw_member in raw.members {
        let agent = raw_member.agent.trim().to_string();
        if agent.is_empty() {
            return Err(ForgeError::InvalidInput("[[members]] agent is required".into()));
        }
        if members.iter().any(|m: &TeamMemberDefinition| m.agent_id.as_str() == agent) {
            return Err(ForgeError::InvalidInput(format!(
                "duplicate team member agent: {agent}"
            )));
        }
        members.push(TeamMemberDefinition {
            slot_id: None, parent_slot: None, max_swarm: None, overrides: None,
            agent_id: AgentId::from(agent.as_str()),
            revision: raw_member.revision,
            responsibility: raw_member
                .responsibility
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            required: raw_member.required.unwrap_or(true),
        });
    }
    let mut revision = TeamRevision {
        claim_gate: false, landing: None,
        org_edges: Vec::new(), approver_title: None,
        team_id: TeamId::from(team_id),
        revision,
        identity: TeamIdentity { name, version: raw.team.version.unwrap_or_else(|| "1.0.0".into()), description },
        members,
        coordination,
        membership_policy,
        selection_policy,
        communication_policy,
        execution_policy,
        evolution_policy,
        content_hash: String::new(),
        created_at,
    };
    revision.content_hash = compute_team_revision_hash(&revision);
    Ok(revision)
}

pub(super) fn parse_manifest(text: &str) -> Result<RawTeamManifest, ForgeError> {
    toml::from_str::<RawTeamManifest>(text)
        .map_err(|e| ForgeError::InvalidInput(format!("invalid team manifest: {e}")))
}
