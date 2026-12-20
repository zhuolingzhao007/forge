use crate::agents::AgentRegistry;
use forge_domain::*;
use forge_store::Storage;
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;

fn validate_team_id(id: &str) -> Result<(), ForgeError> {
    let id = id.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(ForgeError::InvalidInput("team id must be 1-128 characters".into()));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(ForgeError::InvalidInput(format!(
            "team id '{id}' may only contain letters, digits, '.', '_', '-' and ':'"
        )));
    }
    Ok(())
}

pub fn compute_team_revision_hash(revision: &TeamRevision) -> String {
    let mut blank = revision.clone();
    blank.content_hash.clear();
    let canonical = serde_json::to_string(&blank).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()
}

#[derive(Debug, Deserialize)]
struct RawTeamManifest {
    team: RawTeamSection,
    #[serde(default)]
    coordination: RawCoordination,
    #[serde(default)]
    membership: RawMembership,
    #[serde(default)]
    selection: RawSelection,
    #[serde(default)]
    communication: RawCommunication,
    #[serde(default)]
    execution: RawExecution,
    #[serde(default)]
    evolution: RawEvolution,
    #[serde(default)]
    members: Vec<RawMember>,
}

#[derive(Debug, Deserialize, Default)]
struct RawTeamSection {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawCoordination {
    #[serde(default)]
    mode: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawMembership {
    #[serde(default)]
    dynamic: Option<bool>,
    #[serde(default)]
    allow_temporary_agents: Option<bool>,
    #[serde(default)]
    max_members: Option<u32>,
    #[serde(default)]
    max_active_agents: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
struct RawSelection {
    #[serde(default)]
    weights: RawWeights,
}

#[derive(Debug, Deserialize, Default)]
struct RawWeights {
    #[serde(default)]
    capability: Option<f32>,
    #[serde(default)]
    historical_quality: Option<f32>,
    #[serde(default)]
    project_affinity: Option<f32>,
    #[serde(default)]
    context_reuse: Option<f32>,
    #[serde(default)]
    cost: Option<f32>,
    #[serde(default)]
    delay: Option<f32>,
    #[serde(default)]
    coordination: Option<f32>,
}

#[derive(Debug, Deserialize, Default)]
struct RawCommunication {
    #[serde(default)]
    broadcast: Option<String>,
    #[serde(default)]
    prefer_artifacts: Option<bool>,
    #[serde(default)]
    prefer_contracts: Option<bool>,
    #[serde(default)]
    max_question_depth: Option<u32>,
    #[serde(default)]
    max_followups_per_question: Option<u32>,
    #[serde(default)]
    max_delegation_depth: Option<u32>,
    #[serde(default)]
    max_pending_questions_per_agent: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
struct RawExecution {
    #[serde(default)]
    planning: Option<String>,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    integration: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawEvolution {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    collect_observations: Option<bool>,
    #[serde(default)]
    allow_candidate_generation: Option<bool>,
    #[serde(default)]
    automatic_promotion: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
struct RawMember {
    agent: String,
    #[serde(default)]
    revision: Option<u64>,
    #[serde(default)]
    responsibility: Option<String>,
    #[serde(default)]
    required: Option<bool>,
}

fn build_team_revision(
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

fn parse_manifest(text: &str) -> Result<RawTeamManifest, ForgeError> {
    toml::from_str::<RawTeamManifest>(text)
        .map_err(|e| ForgeError::InvalidInput(format!("invalid team manifest: {e}")))
}

#[derive(Clone)]
pub struct TeamService {
    storage: Arc<Storage>,
}

impl TeamService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn create_from_manifest(
        &self,
        manifest_path: &Path,
    ) -> Result<(TeamDefinition, TeamRevision), ForgeError> {
        let (file, ) = if manifest_path.is_dir() {
            (manifest_path.join("team.toml"),)
        } else {
            (manifest_path.to_path_buf(),)
        };
        let text = std::fs::read_to_string(&file)
            .map_err(|e| ForgeError::InvalidInput(format!("cannot read team manifest {}: {e}", file.display())))?;
        self.create_from_toml(&text, None, None)
    }

    pub fn create_from_toml(
        &self,
        manifest_text: &str,
        override_id: Option<&str>,
        override_name: Option<&str>,
    ) -> Result<(TeamDefinition, TeamRevision), ForgeError> {
        let raw = parse_manifest(manifest_text)?;
        let team_id = override_id
            .map(|s| s.trim().to_string())
            .or_else(|| raw.team.id.clone().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ForgeError::InvalidInput("[team].id is required (or pass --id)".into()))?;
        validate_team_id(&team_id)?;
        if self.storage.get_team_definition(&team_id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!(
                "team already exists: {team_id}"
            )));
        }
        let now = now_millis();
        let revision = build_team_revision(raw, &team_id, 1, override_name, now)?;
        let definition = TeamDefinition {
            id: revision.team_id.clone(),
            name: revision.identity.name.clone(),
            description: revision.identity.description.clone(),
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let json = serde_json::to_string(&revision)?;
        self.storage.insert_team_with_revision(&definition, &revision, &json)?;
        Ok((definition, revision))
    }

    pub fn create_inline(
        &self,
        id: &str,
        name: &str,
        description: Option<&str>,
        members: Vec<TeamMemberDefinition>,
        coordination: Option<CoordinationMode>,
    ) -> Result<(TeamDefinition, TeamRevision), ForgeError> {
        validate_team_id(id)?;
        if name.trim().is_empty() {
            return Err(ForgeError::InvalidInput("team name is required".into()));
        }
        if self.storage.get_team_definition(id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!("team already exists: {id}")));
        }
        let mut seen = std::collections::HashSet::new();
        for member in &members {
            let agent = member.agent_id.as_str().trim();
            if agent.is_empty() {
                return Err(ForgeError::InvalidInput("member agent id cannot be empty".into()));
            }
            if !seen.insert(agent.to_string()) {
                return Err(ForgeError::InvalidInput(format!("duplicate team member agent: {agent}")));
            }
        }
        let now = now_millis();
        let mut revision = TeamRevision {
            team_id: TeamId::from(id),
            revision: 1,
            identity: TeamIdentity {
                name: name.trim().to_string(),
                version: "1.0.0".into(),
                description: description.unwrap_or("").trim().to_string(),
            },
            members,
            coordination: coordination.unwrap_or_default(),
            membership_policy: MembershipPolicy::default(),
            selection_policy: SelectionPolicy::default(),
            communication_policy: CommunicationPolicy::default(),
            execution_policy: TeamExecutionPolicy::default(),
            evolution_policy: EvolutionPolicy::default(),
            content_hash: String::new(),
            created_at: now,
        };
        revision.content_hash = compute_team_revision_hash(&revision);
        let definition = TeamDefinition {
            id: revision.team_id.clone(),
            name: revision.identity.name.clone(),
            description: revision.identity.description.clone(),
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let json = serde_json::to_string(&revision)?;
        self.storage.insert_team_with_revision(&definition, &revision, &json)?;
        Ok((definition, revision))
    }

    pub fn list(&self, include_archived: bool) -> Result<Vec<TeamDefinition>, ForgeError> {
        Ok(self.storage.list_team_definitions(include_archived)?)
    }

    pub fn get(&self, id: &str) -> Result<TeamDefinition, ForgeError> {
        self.storage
            .get_team_definition(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("team not found: {id}")))
    }

    pub fn revision(&self, id: &str, revision: u64) -> Result<TeamRevision, ForgeError> {
        self.get(id)?;
        self.storage
            .get_team_revision(id, revision)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("team revision not found: {id}@{revision}")))
    }

    pub fn active_revision(&self, id: &str) -> Result<TeamRevision, ForgeError> {
        let def = self.get(id)?;
        self.revision(def.id.as_str(), def.active_revision)
    }

    pub fn revision_numbers(&self, id: &str) -> Result<Vec<u64>, ForgeError> {
        self.get(id)?;
        Ok(self.storage.list_team_revisions(id)?)
    }

    pub fn update_from_toml(
        &self,
        team_id: &str,
        manifest_text: &str,
    ) -> Result<TeamRevision, ForgeError> {
        let def = self.get(team_id)?;
        let raw = parse_manifest(manifest_text)?;
        if let Some(id) = raw.team.id.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if id != def.id.as_str() {
                return Err(ForgeError::InvalidInput(format!(
                    "manifest id '{id}' does not match target team '{}'",
                    def.id
                )));
            }
        }
        let now = now_millis();
        let next = self.storage.latest_team_revision_number(def.id.as_str())? + 1;
        let revision = build_team_revision(raw, def.id.as_str(), next, None, now)?;
        let json = serde_json::to_string(&revision)?;
        self.storage.insert_team_revision_and_activate(
            &revision,
            &json,
            &revision.identity.name,
            &revision.identity.description,
            now,
        )?;
        Ok(revision)
    }

    pub fn duplicate(&self, team_id: &str, new_id: &str, new_name: Option<&str>) -> Result<TeamDefinition, ForgeError> {
        validate_team_id(new_id)?;
        let source_def = self.get(team_id)?;
        if self.storage.get_team_definition(new_id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!("team already exists: {new_id}")));
        }
        let mut revision = self.active_revision(source_def.id.as_str())?;
        let now = now_millis();
        revision.team_id = TeamId::from(new_id);
        revision.revision = 1;
        revision.created_at = now;
        if let Some(name) = new_name.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            revision.identity.name = name.to_string();
        } else {
            revision.identity.name = format!("{} Copy", revision.identity.name);
        }
        revision.content_hash = compute_team_revision_hash(&revision);
        let definition = TeamDefinition {
            id: revision.team_id.clone(),
            name: revision.identity.name.clone(),
            description: revision.identity.description.clone(),
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let json = serde_json::to_string(&revision)?;
        self.storage.insert_team_with_revision(&definition, &revision, &json)?;
        Ok(definition)
    }

    pub fn activate_revision(&self, team_id: &str, revision: u64) -> Result<TeamDefinition, ForgeError> {
        let def = self.get(team_id)?;
        if self.storage.get_team_revision(def.id.as_str(), revision)?.is_none() {
            return Err(ForgeError::InvalidInput(format!(
                "team revision not found: {}@{revision}",
                def.id
            )));
        }
        self.storage
            .set_team_active_revision(def.id.as_str(), revision, now_millis())?;
        self.get(team_id)
    }

    pub fn archive(&self, team_id: &str) -> Result<(), ForgeError> {
        let def = self.get(team_id)?;
        let changed = self
            .storage
            .set_team_status(def.id.as_str(), TeamDefinitionStatus::Archived, now_millis())?;
        if !changed {
            return Err(ForgeError::InvalidInput(format!("team not found: {team_id}")));
        }
        Ok(())
    }

    /// Instantiate the active revision: creates lightweight AgentInstances and
    /// membership rows only. Pi sessions are created lazily on first task.
    pub fn instantiate(
        &self,
        team_id: &str,
        conversation_id: Option<ConversationId>,
        project_id: Option<ProjectId>,
    ) -> Result<TeamInstance, ForgeError> {
        let def = self.get(team_id)?;
        if def.status == TeamDefinitionStatus::Archived {
            return Err(ForgeError::InvalidInput(format!("team is archived: {team_id}")));
        }
        let revision = self.active_revision(def.id.as_str())?;
        if revision.members.is_empty() {
            return Err(ForgeError::InvalidInput(format!(
                "team '{}' has no members; add [[members]] or use add-member first",
                def.id
            )));
        }
        let registry = AgentRegistry::new(self.storage.clone());
        let now = now_millis();
        let instance_id = TeamInstanceId::new();
        let mut agent_instances = Vec::new();
        let mut members = Vec::new();
        let mut seen_agents = std::collections::HashSet::new();
        for member_def in &revision.members {
            let agent_def = registry.get(member_def.agent_id.as_str())?;
            if agent_def.status == AgentDefinitionStatus::Archived {
                return Err(ForgeError::InvalidInput(format!(
                    "team member agent is archived: {}",
                    agent_def.id
                )));
            }
            if !seen_agents.insert(agent_def.id.to_string()) {
                return Err(ForgeError::InvalidInput(format!(
                    "duplicate resolved team member agent: {} (aliases resolve to the same agent)",
                    agent_def.id
                )));
            }
            let rev_num = member_def.revision.unwrap_or(agent_def.active_revision);
            let agent_revision = registry.revision(agent_def.id.as_str(), rev_num)?;
            let instance_agent_id = AgentInstanceId::new();
            agent_instances.push(AgentInstance {
                id: instance_agent_id.clone(),
                agent_id: agent_def.id.clone(),
                agent_revision: rev_num,
                team_instance_id: Some(instance_id.clone()),
                conversation_id: conversation_id.clone(),
                display_name: agent_revision.identity.name.clone(),
                status: AgentInstanceStatus::Created,
                generation: 0,
                current_assignment: None,
                session_id: None,
                assignment_json: None,
                created_at: now,
                updated_at: now,
            });
            members.push(MemberBinding {
                instance_id: instance_agent_id,
                agent_id: agent_def.id,
                agent_revision: rev_num,
                joined_at: now,
                origin: MembershipOrigin::TeamTemplate,
                pinned: false,
                responsibility: member_def.responsibility.clone(),
            });
        }
        let instance = TeamInstance {
            id: instance_id,
            team_id: Some(def.id.clone()),
            team_revision: Some(revision.revision),
            conversation_id,
            project_id,
            status: TeamStatus::Active,
            revision: 1,
            members: members.clone(),
            coordination: revision.coordination,
            created_at: now,
            updated_at: now,
        };
        self.storage.create_team_instance(&instance, &agent_instances, &members)?;
        Ok(instance)
    }

    /// Create a temporary TeamDefinition from chosen agents (pinning their
    /// current revisions) and instantiate it.
    pub fn create_temporary(
        &self,
        agent_ids: &[String],
        name: Option<&str>,
        conversation_id: Option<ConversationId>,
        project_id: Option<ProjectId>,
    ) -> Result<TeamInstance, ForgeError> {
        if agent_ids.is_empty() {
            return Err(ForgeError::InvalidInput("at least one agent is required".into()));
        }
        let registry = AgentRegistry::new(self.storage.clone());
        let mut members_defs = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for raw in agent_ids {
            let def = registry.get(raw.trim())?;
            if def.status == AgentDefinitionStatus::Archived {
                return Err(ForgeError::InvalidInput(format!("agent is archived: {}", def.id)));
            }
            if !seen.insert(def.id.to_string()) {
                return Err(ForgeError::InvalidInput(format!("duplicate agent: {}", def.id)));
            }
            members_defs.push(TeamMemberDefinition {
                agent_id: def.id.clone(),
                revision: Some(def.active_revision),
                responsibility: None,
                required: true,
            });
        }
        let now = now_millis();
        let team_id = format!("temp-{}", uuid::Uuid::new_v4());
        let mut revision = TeamRevision {
            team_id: TeamId::from(team_id.as_str()),
            revision: 1,
            identity: TeamIdentity {
                name: name
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Temporary Team".into()),
                version: "1.0.0".into(),
                description: "Ephemeral team".into(),
            },
            members: members_defs,
            coordination: CoordinationMode::Adaptive,
            membership_policy: MembershipPolicy::default(),
            selection_policy: SelectionPolicy::default(),
            communication_policy: CommunicationPolicy::default(),
            execution_policy: TeamExecutionPolicy::default(),
            evolution_policy: EvolutionPolicy::default(),
            content_hash: String::new(),
            created_at: now,
        };
        revision.content_hash = compute_team_revision_hash(&revision);
        let definition = TeamDefinition {
            id: revision.team_id.clone(),
            name: revision.identity.name.clone(),
            description: revision.identity.description.clone(),
            active_revision: 1,
            status: TeamDefinitionStatus::Temporary,
            created_at: now,
            updated_at: now,
        };
        let json = serde_json::to_string(&revision)?;
        self.storage.insert_team_with_revision(&definition, &revision, &json)?;
        self.instantiate(team_id.as_str(), conversation_id, project_id)
    }

    pub fn get_instance(&self, id: &str) -> Result<TeamInstance, ForgeError> {
        self.storage
            .get_team_instance(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("team instance not found: {id}")))
    }

    pub fn list_instances(&self, limit: usize) -> Result<Vec<TeamInstance>, ForgeError> {
        Ok(self.storage.list_team_instances(limit)?)
    }

    fn membership_policy_for(&self, instance: &TeamInstance) -> Result<MembershipPolicy, ForgeError> {
        if let (Some(team_id), Some(rev)) = (&instance.team_id, instance.team_revision) {
            if let Some(revision) = self.storage.get_team_revision(team_id.as_str(), rev)? {
                return Ok(revision.membership_policy);
            }
        }
        Ok(MembershipPolicy::default())
    }

    fn add_member_impl(
        &self,
        instance: &TeamInstance,
        agent_input: &str,
        origin: MembershipOrigin,
        responsibility: Option<&str>,
        pinned: bool,
        active_after: usize,
    ) -> Result<MemberBinding, ForgeError> {
        if matches!(
            instance.status,
            TeamStatus::Completed | TeamStatus::Failed | TeamStatus::Archived
        ) {
            return Err(ForgeError::InvalidInput(format!(
                "team instance {} is not active (status={})",
                instance.id,
                instance.status.as_str()
            )));
        }
        let policy = self.membership_policy_for(instance)?;
        if active_after > policy.max_members as usize {
            return Err(ForgeError::InvalidInput(format!(
                "team membership limit reached ({})",
                policy.max_members
            )));
        }
        if origin == MembershipOrigin::TemporarySpecialist && !policy.allow_temporary_agents {
            return Err(ForgeError::InvalidInput(
                "this team does not allow temporary specialist members".into(),
            ));
        }
        if !policy.dynamic && origin != MembershipOrigin::UserSelected {
            return Err(ForgeError::InvalidInput(
                "this team only permits explicitly selected members".into(),
            ));
        }
        let registry = AgentRegistry::new(self.storage.clone());
        let def = registry.get(agent_input.trim())?;
        if def.status == AgentDefinitionStatus::Archived {
            return Err(ForgeError::InvalidInput(format!("agent is archived: {}", def.id)));
        }
        if instance.members.iter().any(|m| m.agent_id == def.id) {
            return Err(ForgeError::InvalidInput(format!(
                "agent already in team: {}",
                def.id
            )));
        }
        let revision = registry.revision(def.id.as_str(), def.active_revision)?;
        let now = now_millis();
        let agent_instance_id = AgentInstanceId::new();
        let agent_instance = AgentInstance {
            id: agent_instance_id.clone(),
            agent_id: def.id.clone(),
            agent_revision: def.active_revision,
            team_instance_id: Some(instance.id.clone()),
            conversation_id: instance.conversation_id.clone(),
            display_name: revision.identity.name.clone(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let member = MemberBinding {
            instance_id: agent_instance_id,
            agent_id: def.id,
            agent_revision: def.active_revision,
            joined_at: now,
            origin,
            pinned,
            responsibility: responsibility.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        };
        self.storage
            .add_team_member_with_instance(instance.id.as_str(), &agent_instance, &member, now)?;
        Ok(member)
    }

    pub fn add_member(
        &self,
        team_instance_id: &str,
        agent_input: &str,
        origin: MembershipOrigin,
        responsibility: Option<&str>,
        pinned: bool,
    ) -> Result<MemberBinding, ForgeError> {
        let instance = self.get_instance(team_instance_id)?;
        self.add_member_impl(&instance, agent_input, origin, responsibility, pinned, instance.members.len() + 1)
    }

    fn find_member<'a>(instance: &'a TeamInstance, target: &str) -> Result<&'a MemberBinding, ForgeError> {
        instance
            .members
            .iter()
            .find(|m| m.agent_id.as_str() == target || m.instance_id.as_str() == target)
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!(
                    "active member not found in team {}: {target}",
                    instance.id
                ))
            })
    }

    pub fn remove_member(&self, team_instance_id: &str, target: &str) -> Result<MemberBinding, ForgeError> {
        self.remove_member_with_status(team_instance_id, target, AgentInstanceStatus::Disposed)
    }

    pub fn remove_member_with_status(
        &self,
        team_instance_id: &str,
        target: &str,
        new_status: AgentInstanceStatus,
    ) -> Result<MemberBinding, ForgeError> {
        let instance = self.get_instance(team_instance_id)?;
        let member = Self::find_member(&instance, target)?.clone();
        let now = now_millis();
        self.storage.remove_team_member_with_status(
            instance.id.as_str(),
            member.instance_id.as_str(),
            now,
            new_status,
            now,
        )?;
        Ok(member)
    }

    pub fn replace_member(
        &self,
        team_instance_id: &str,
        old_target: &str,
        new_agent_input: &str,
        responsibility: Option<&str>,
    ) -> Result<MemberBinding, ForgeError> {
        let instance = self.get_instance(team_instance_id)?;
        let old = Self::find_member(&instance, old_target)?.clone();
        let registry = AgentRegistry::new(self.storage.clone());
        let new_def = registry.get(new_agent_input.trim())?;
        if new_def.id == old.agent_id {
            return Err(ForgeError::InvalidInput(
                "replacement agent is the same as the existing member".into(),
            ));
        }
        let new_member = self.add_member_impl(
            &instance,
            new_agent_input,
            MembershipOrigin::UserSelected,
            responsibility,
            false,
            instance.members.len(),
        )?;
        let now = now_millis();
        self.storage.remove_team_member_with_status(
            instance.id.as_str(),
            old.instance_id.as_str(),
            now,
            AgentInstanceStatus::Disposed,
            now,
        )?;
        let handoff = Handoff {
            source_instance: old.instance_id.clone(),
            objective: format!(
                "Continue work previously assigned to {}",
                old.responsibility
                    .as_deref()
                    .map(|r| format!("{} ({})", old.agent_id, r))
                    .unwrap_or_else(|| old.agent_id.to_string())
            ),
            completed_items: vec![],
            remaining_items: vec![
                "Review current workspace changes, contracts and evidence, then continue the replaced member's unfinished work.".into(),
            ],
            decisions: vec![],
            contracts: vec![],
            changes: vec![],
            evidence: vec![],
            diagnostics: vec![],
            unresolved_questions: vec![],
            workspace_snapshot: None,
            created_at: now,
        };
        self.storage.insert_team_handoff(instance.id.as_str(), &handoff)?;
        Ok(new_member)
    }

    pub fn members(&self, team_instance_id: &str) -> Result<Vec<MemberBinding>, ForgeError> {
        self.get_instance(team_instance_id)?;
        Ok(self.storage.list_team_members(team_instance_id, true)?)
    }

    /// Resolve every active member to its pinned AgentRevision.
    pub fn member_revisions(
        &self,
        team_instance_id: &str,
    ) -> Result<Vec<(MemberBinding, AgentRevision)>, ForgeError> {
        let members = self.members(team_instance_id)?;
        let registry = AgentRegistry::new(self.storage.clone());
        let mut out = Vec::with_capacity(members.len());
        for member in members {
            let revision = registry.revision(member.agent_id.as_str(), member.agent_revision)?;
            out.push((member, revision));
        }
        Ok(out)
    }

    pub fn agent_instances(&self, team_instance_id: &str) -> Result<Vec<AgentInstance>, ForgeError> {
        Ok(self.storage.list_agent_instances(team_instance_id)?)
    }

    pub fn finish_instance(
        &self,
        team_instance_id: &str,
        success: bool,
    ) -> Result<TeamInstance, ForgeError> {
        let status = if success { TeamStatus::Completed } else { TeamStatus::Failed };
        self.storage
            .update_team_instance_status(team_instance_id, status, now_millis())?;
        self.get_instance(team_instance_id)
    }

    /// Persist the current membership as a reusable Team template.
    pub fn save_as_template(
        &self,
        team_instance_id: &str,
        new_team_id: Option<&str>,
        new_name: Option<&str>,
    ) -> Result<TeamDefinition, ForgeError> {
        let instance = self.get_instance(team_instance_id)?;
        if instance.members.is_empty() {
            return Err(ForgeError::InvalidInput(
                "cannot save a team with no active members as a template".into(),
            ));
        }
        let team_id = new_team_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("team-{}", uuid::Uuid::new_v4()));
        validate_team_id(&team_id)?;
        if self.storage.get_team_definition(&team_id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!("team already exists: {team_id}")));
        }
        let source_revision = match (&instance.team_id, instance.team_revision) {
            (Some(team_id), Some(rev)) => self.storage.get_team_revision(team_id.as_str(), rev)?,
            _ => None,
        };
        let name = new_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                source_revision
                    .as_ref()
                    .map(|r| format!("{} Template", r.identity.name))
            })
            .unwrap_or_else(|| "Saved Team".into());
        let description = source_revision
            .as_ref()
            .map(|r| r.identity.description.clone())
            .unwrap_or_default();
        let now = now_millis();
        let mut revision = TeamRevision {
            team_id: TeamId::from(team_id.as_str()),
            revision: 1,
            identity: TeamIdentity { name, version: "1.0.0".into(), description: description.clone() },
            members: instance
                .members
                .iter()
                .map(|m| TeamMemberDefinition {
                    agent_id: m.agent_id.clone(),
                    revision: None,
                    responsibility: m.responsibility.clone(),
                    required: true,
                })
                .collect(),
            coordination: instance.coordination,
            membership_policy: source_revision
                .as_ref()
                .map(|r| r.membership_policy.clone())
                .unwrap_or_default(),
            selection_policy: source_revision
                .as_ref()
                .map(|r| r.selection_policy.clone())
                .unwrap_or_default(),
            communication_policy: source_revision
                .as_ref()
                .map(|r| r.communication_policy.clone())
                .unwrap_or_default(),
            execution_policy: source_revision
                .as_ref()
                .map(|r| r.execution_policy.clone())
                .unwrap_or_default(),
            evolution_policy: source_revision
                .as_ref()
                .map(|r| r.evolution_policy.clone())
                .unwrap_or_default(),
            content_hash: String::new(),
            created_at: now,
        };
        revision.content_hash = compute_team_revision_hash(&revision);
        let definition = TeamDefinition {
            id: revision.team_id.clone(),
            name: revision.identity.name.clone(),
            description,
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let json = serde_json::to_string(&revision)?;
        self.storage.insert_team_with_revision(&definition, &revision, &json)?;
        Ok(definition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::Storage;

    const TEAM_MANIFEST: &str = r#"
[team]
id = "game-development"
name = "Game Development Team"
version = "1.0.0"
description = "Cross-platform game development team."

[coordination]
mode = "adaptive"

[membership]
dynamic = true
allow_temporary_agents = true
max_members = 8
max_active_agents = 4

[[members]]
agent = "rust-engineer"
responsibility = "Core game implementation"
required = true

[[members]]
agent = "nsh-engineer"
responsibility = "Cross-platform UI"
required = true

[execution]
planning = "adaptive"
workspace = "auto"
integration = "incremental"

[communication]
broadcast = "restricted"
prefer_artifacts = true
prefer_contracts = true

[evolution]
enabled = true
"#;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-teams-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup(tag: &str) -> (std::path::PathBuf, Arc<Storage>, TeamService) {
        let dir = temp_dir(tag);
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        AgentRegistry::new(storage.clone()).ensure_builtins().unwrap();
        let service = TeamService::new(storage.clone());
        (dir, storage, service)
    }

    #[test]
    fn creates_team_template_and_instantiates_lightweight_members() {
        let (dir, storage, service) = setup("template");
        let (def, rev) = service.create_from_toml(TEAM_MANIFEST, None, None).unwrap();
        assert_eq!(def.id.as_str(), "game-development");
        assert_eq!(rev.members.len(), 2);
        assert_eq!(rev.coordination, CoordinationMode::Adaptive);
        assert!(rev.evolution_policy.collect_observations);
        assert!(!rev.content_hash.is_empty());
        assert_eq!(service.get("game-development").unwrap().active_revision, 1);

        let instance = service.instantiate("game-development", None, None).unwrap();
        assert_eq!(instance.team_id.as_ref().unwrap().as_str(), "game-development");
        assert_eq!(instance.members.len(), 2);
        assert!(instance.members.iter().all(|m| m.agent_id.as_str().starts_with("builtin:")));
        let agent_instances = service.agent_instances(instance.id.as_str()).unwrap();
        assert_eq!(agent_instances.len(), 2);
        assert!(agent_instances.iter().all(|a| a.status == AgentInstanceStatus::Created && a.session_id.is_none()));
        assert_eq!(storage.list_agent_sessions(100).unwrap().len(), 0);

        let resolved = service.member_revisions(instance.id.as_str()).unwrap();
        assert_eq!(resolved.len(), 2);
        assert!(resolved.iter().any(|(_, rev)| rev.identity.name == "Rust Engineer"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn temporary_team_dynamic_members_replace_and_save_template() {
        let (dir, _storage, service) = setup("dynamic");
        let instance = service
            .create_temporary(&["rust-engineer".into(), "nsh-engineer".into()], Some("Sprint Team"), None, None)
            .unwrap();
        assert_eq!(instance.members.len(), 2);

        let added = service
            .add_member(instance.id.as_str(), "ui-designer", MembershipOrigin::UserSelected, Some("UX review"), false)
            .unwrap();
        assert_eq!(added.agent_id.as_str(), "builtin:ui-designer");
        assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 3);

        // adding an agent already present is rejected
        assert!(service
            .add_member(instance.id.as_str(), "ui-designer", MembershipOrigin::UserSelected, None, false)
            .is_err());

        let replacement = service
            .replace_member(instance.id.as_str(), "builtin:ui-designer", "reviewer", Some("Independent review"))
            .unwrap();
        assert_eq!(replacement.agent_id.as_str(), "builtin:reviewer");
        let active = service.members(instance.id.as_str()).unwrap();
        assert_eq!(active.len(), 3);
        assert!(active.iter().all(|m| m.agent_id.as_str() != "builtin:ui-designer"));
        let handoff = _storage
            .latest_team_handoff(instance.id.as_str())
            .unwrap()
            .expect("replacement should persist a structured handoff");
        assert!(handoff.handoff.objective.contains("builtin:ui-designer"));

        // removed instance is marked disposed in agent_instances
        let old_instance = service
            .agent_instances(instance.id.as_str())
            .unwrap()
            .into_iter()
            .find(|a| a.agent_id.as_str() == "builtin:ui-designer")
            .unwrap();
        assert_eq!(old_instance.status, AgentInstanceStatus::Disposed);

        let removed = service
            .remove_member_with_status(instance.id.as_str(), "builtin:reviewer", AgentInstanceStatus::Draining)
            .unwrap();
        assert_eq!(removed.agent_id.as_str(), "builtin:reviewer");
        assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 2);

        let saved = service
            .save_as_template(instance.id.as_str(), Some("sprint-template"), Some("Sprint Template"))
            .unwrap();
        assert_eq!(saved.id.as_str(), "sprint-template");
        let saved_rev = service.active_revision("sprint-template").unwrap();
        assert_eq!(saved_rev.members.len(), 2);
        assert_eq!(saved_rev.identity.name, "Sprint Template");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn instantiate_rejects_duplicate_agents_after_alias_resolution() {
        let (dir, _storage, service) = setup("alias-dup");
        let members = vec![
            TeamMemberDefinition { agent_id: AgentId::from("rust-engineer"), revision: None, responsibility: None, required: true },
            TeamMemberDefinition { agent_id: AgentId::from("builtin:rust-engineer"), revision: None, responsibility: None, required: true },
        ];
        service
            .create_inline("alias-team", "Alias Team", None, members, None)
            .unwrap();
        let err = service.instantiate("alias-team", None, None).unwrap_err().to_string();
        assert!(err.contains("duplicate resolved team member agent"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn update_team_creates_revision_and_archive_hides_from_default_list() {
        let (dir, _storage, service) = setup("rev");
        service.create_from_toml(TEAM_MANIFEST, None, None).unwrap();
        let updated = TEAM_MANIFEST.replace("Cross-platform game development team.", "Updated description");
        let rev2 = service.update_from_toml("game-development", &updated).unwrap();
        assert_eq!(rev2.revision, 2);
        assert_eq!(service.revision("game-development", 1).unwrap().identity.description, "Cross-platform game development team.");
        assert_eq!(service.active_revision("game-development").unwrap().identity.description, "Updated description");
        let dup = service.duplicate("game-development", "game-development-2", None).unwrap();
        assert_eq!(dup.name, "Game Development Team Copy");
        service.archive("game-development-2").unwrap();
        assert!(service.list(false).unwrap().iter().all(|t| t.id.as_str() != "game-development-2"));
        assert_eq!(service.list(true).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
