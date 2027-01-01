use crate::agents::AgentRegistry;
use forge_domain::*;
use forge_store::Storage;
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;

fn validate_team_id(id: &str) -> Result<(), ForgeError> {
    let id = id.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(ForgeError::InvalidInput(
            "team id must be 1-128 characters".into(),
        ));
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

#[path = "teams_manifest.rs"]
mod manifest;
use manifest::*;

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
        let (file,) = if manifest_path.is_dir() {
            (manifest_path.join("team.toml"),)
        } else {
            (manifest_path.to_path_buf(),)
        };
        let text = std::fs::read_to_string(&file).map_err(|e| {
            ForgeError::InvalidInput(format!("cannot read team manifest {}: {e}", file.display()))
        })?;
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
            .ok_or_else(|| {
                ForgeError::InvalidInput("[team].id is required (or pass --id)".into())
            })?;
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
        self.storage
            .insert_team_with_revision(&definition, &revision, &json)?;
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
            return Err(ForgeError::InvalidInput(format!(
                "team already exists: {id}"
            )));
        }
        let mut seen = std::collections::HashSet::new();
        for member in &members {
            let agent = member.agent_id.as_str().trim();
            if agent.is_empty() {
                return Err(ForgeError::InvalidInput(
                    "member agent id cannot be empty".into(),
                ));
            }
            if !seen.insert(crate::org_team::member_slot_key(member.slot_id.as_deref(), agent)) {
                return Err(ForgeError::InvalidInput(format!(
                    "duplicate team member agent: {agent}"
                )));
            }
        }
        let now = now_millis();
        let mut revision = TeamRevision {
            claim_gate: false, landing: None, org_edges: Vec::new(), approver_title: None, team_id: TeamId::from(id),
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
        self.storage
            .insert_team_with_revision(&definition, &revision, &json)?;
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
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!("team revision not found: {id}@{revision}"))
            })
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
        if let Some(id) = raw
            .team
            .id
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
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

    pub fn duplicate(
        &self,
        team_id: &str,
        new_id: &str,
        new_name: Option<&str>,
    ) -> Result<TeamDefinition, ForgeError> {
        validate_team_id(new_id)?;
        let source_def = self.get(team_id)?;
        if self.storage.get_team_definition(new_id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!(
                "team already exists: {new_id}"
            )));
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
        self.storage
            .insert_team_with_revision(&definition, &revision, &json)?;
        Ok(definition)
    }

    pub fn activate_revision(
        &self,
        team_id: &str,
        revision: u64,
    ) -> Result<TeamDefinition, ForgeError> {
        let def = self.get(team_id)?;
        if self
            .storage
            .get_team_revision(def.id.as_str(), revision)?
            .is_none()
        {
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
        let changed = self.storage.set_team_status(
            def.id.as_str(),
            TeamDefinitionStatus::Archived,
            now_millis(),
        )?;
        if !changed {
            return Err(ForgeError::InvalidInput(format!(
                "team not found: {team_id}"
            )));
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
            return Err(ForgeError::InvalidInput(format!(
                "team is archived: {team_id}"
            )));
        }
        let revision = self.active_revision(def.id.as_str())?;
        if revision.members.is_empty() {
            return Err(ForgeError::InvalidInput(format!(
                "team '{}' has no members; add [[members]] or use add-member first",
                def.id
            )));
        }
        if revision.members.len() > revision.membership_policy.max_members as usize {
            return Err(ForgeError::InvalidInput(format!(
                "team template '{}' has {} members, exceeding max_members {}",
                def.id,
                revision.members.len(),
                revision.membership_policy.max_members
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
            if !seen_agents.insert(crate::org_team::member_slot_key(member_def.slot_id.as_deref(), agent_def.id.as_str())) {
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
        self.storage
            .create_team_instance(&instance, &agent_instances, &members)?;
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
            return Err(ForgeError::InvalidInput(
                "at least one agent is required".into(),
            ));
        }
        let registry = AgentRegistry::new(self.storage.clone());
        let mut members_defs = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for raw in agent_ids {
            let def = registry.get(raw.trim())?;
            if def.status == AgentDefinitionStatus::Archived {
                return Err(ForgeError::InvalidInput(format!(
                    "agent is archived: {}",
                    def.id
                )));
            }
            if !seen.insert(def.id.to_string()) {
                return Err(ForgeError::InvalidInput(format!(
                    "duplicate agent: {}",
                    def.id
                )));
            }
            members_defs.push(TeamMemberDefinition {
                slot_id: None, parent_slot: None, max_swarm: None, overrides: None, agent_id: def.id.clone(),
                revision: Some(def.active_revision),
                responsibility: None,
                required: true,
            });
        }
        let now = now_millis();
        let temporary_policy = MembershipPolicy::default();
        if members_defs.len() > temporary_policy.max_members as usize {
            return Err(ForgeError::InvalidInput(format!(
                "temporary team template has {} members, exceeding max_members {}",
                members_defs.len(),
                temporary_policy.max_members
            )));
        }
        let team_id = format!("temp-{}", uuid::Uuid::new_v4());
        let mut revision = TeamRevision {
            claim_gate: false, landing: None, org_edges: Vec::new(), approver_title: None, team_id: TeamId::from(team_id.as_str()),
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
            membership_policy: temporary_policy,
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
        self.storage
            .insert_team_with_revision(&definition, &revision, &json)?;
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

    pub fn membership_policy_for(
        &self,
        instance: &TeamInstance,
    ) -> Result<MembershipPolicy, ForgeError> {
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
            return Err(ForgeError::InvalidInput(format!(
                "agent is archived: {}",
                def.id
            )));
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
            responsibility: responsibility
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        };
        self.storage.add_team_member_with_instance_limited(
            instance.id.as_str(),
            &agent_instance,
            &member,
            now,
            policy.max_members,
        )?;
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
        self.add_member_impl(
            &instance,
            agent_input,
            origin,
            responsibility,
            pinned,
            instance.members.len() + 1,
        )
    }

    fn find_member<'a>(
        instance: &'a TeamInstance,
        target: &str,
    ) -> Result<&'a MemberBinding, ForgeError> {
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

    pub fn remove_member(
        &self,
        team_instance_id: &str,
        target: &str,
    ) -> Result<MemberBinding, ForgeError> {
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
        let old = Self::find_member(&instance, old_target)?.clone();
        let policy = self.membership_policy_for(&instance)?;
        if instance.members.len() > policy.max_members as usize {
            return Err(ForgeError::InvalidInput(format!(
                "team membership limit reached ({})",
                policy.max_members
            )));
        }
        let registry = AgentRegistry::new(self.storage.clone());
        let new_def = registry.get(new_agent_input.trim())?;
        if new_def.id == old.agent_id {
            return Err(ForgeError::InvalidInput(
                "replacement agent is the same as the existing member".into(),
            ));
        }
        if new_def.status == AgentDefinitionStatus::Archived {
            return Err(ForgeError::InvalidInput(format!(
                "agent is archived: {}",
                new_def.id
            )));
        }
        if instance
            .members
            .iter()
            .any(|m| m.agent_id == new_def.id && m.instance_id != old.instance_id)
        {
            return Err(ForgeError::InvalidInput(format!(
                "agent already in team: {}",
                new_def.id
            )));
        }
        let revision = registry.revision(new_def.id.as_str(), new_def.active_revision)?;
        let now = now_millis();
        let agent_instance_id = AgentInstanceId::new();
        let agent_instance = AgentInstance {
            id: agent_instance_id.clone(),
            agent_id: new_def.id.clone(),
            agent_revision: new_def.active_revision,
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
        let new_member = MemberBinding {
            instance_id: agent_instance_id,
            agent_id: new_def.id,
            agent_revision: new_def.active_revision,
            joined_at: now,
            origin: MembershipOrigin::UserSelected,
            pinned: false,
            responsibility: responsibility
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        };
        self.storage.replace_team_member_with_instance_limited(
            instance.id.as_str(),
            old.instance_id.as_str(),
            &agent_instance,
            &new_member,
            now,
            policy.max_members,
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
        self.storage
            .insert_team_handoff(instance.id.as_str(), &handoff)?;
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

    pub fn agent_instances(
        &self,
        team_instance_id: &str,
    ) -> Result<Vec<AgentInstance>, ForgeError> {
        Ok(self.storage.list_agent_instances(team_instance_id)?)
    }

    pub fn finish_instance(
        &self,
        team_instance_id: &str,
        success: bool,
    ) -> Result<TeamInstance, ForgeError> {
        let status = if success {
            TeamStatus::Completed
        } else {
            TeamStatus::Failed
        };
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
            return Err(ForgeError::InvalidInput(format!(
                "team already exists: {team_id}"
            )));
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
            claim_gate: false, landing: None, org_edges: Vec::new(), approver_title: None, team_id: TeamId::from(team_id.as_str()),
            revision: 1,
            identity: TeamIdentity {
                name,
                version: "1.0.0".into(),
                description: description.clone(),
            },
            members: instance
                .members
                .iter()
                .map(|m| TeamMemberDefinition {
                    slot_id: None, parent_slot: None, max_swarm: None, overrides: None, agent_id: m.agent_id.clone(),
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
        self.storage
            .insert_team_with_revision(&definition, &revision, &json)?;
        Ok(definition)
    }
}

#[cfg(test)]
#[path = "teams_tests.rs"]
mod tests;
