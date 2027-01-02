use super::*;

impl TeamService {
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
}
