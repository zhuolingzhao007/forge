use super::*;

impl EvolutionService {
    pub fn create_proposal(
        &self,
        opportunity_id: Option<&str>,
        target_kind: &str,
        target_id: Option<&str>,
        hypothesis: &str,
        proposed_change: Value,
        risk: Option<&str>,
    ) -> Result<EvolutionProposal, ForgeError> {
        if hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput("hypothesis is required".into()));
        }
        let target_kind = parse_target_kind(target_kind)?;
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let now = now_millis();
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind,
            target_id: target_id.map(|s| s.to_string()),
            baseline_revision: None,
            candidate_revision: None,
            hypothesis: hypothesis.trim().to_string(),
            proposed_change,
            risk: risk.unwrap_or("low").to_string(),
            status: "proposed".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Create an inactive AgentRevision candidate and a proposal pointing at it.
    pub fn create_agent_candidate(
        &self,
        opportunity_id: Option<&str>,
        agent_id: &str,
        hypothesis: &str,
        mutation: &Value,
    ) -> Result<EvolutionProposal, ForgeError> {
        if hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput("hypothesis is required".into()));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let registry = AgentRegistry::new(self.storage.clone());
        let def = registry.get(agent_id)?;
        if def.status == AgentDefinitionStatus::Archived {
            return Err(ForgeError::InvalidInput(format!(
                "agent is archived: {}",
                def.id
            )));
        }
        let base = registry.revision(def.id.as_str(), def.active_revision)?;
        let mut candidate = base.clone();
        apply_agent_mutation(&mut candidate, mutation)?;
        let now = now_millis();
        let next = self.storage.latest_agent_revision_number(def.id.as_str())? + 1;
        candidate.revision = next;
        candidate.parent_revision = Some(base.revision);
        candidate.source = "evolution-candidate".into();
        candidate.created_at = now;
        candidate.content_hash = compute_agent_revision_hash(&candidate);
        let manifest_json = serde_json::to_string(&candidate)?;
        self.storage
            .insert_agent_revision_only(&candidate, &manifest_json)?;
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::Agent,
            target_id: Some(def.id.to_string()),
            baseline_revision: Some(base.revision),
            candidate_revision: Some(next),
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({"mutation": mutation}),
            risk: "low".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Create an inactive TeamRevision candidate and a proposal pointing at it.
    pub fn create_team_candidate(
        &self,
        opportunity_id: Option<&str>,
        team_id: &str,
        hypothesis: &str,
        mutation: &Value,
    ) -> Result<EvolutionProposal, ForgeError> {
        if hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput("hypothesis is required".into()));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let service = TeamService::new(self.storage.clone());
        let def = service.get(team_id)?;
        let base = service.active_revision(def.id.as_str())?;
        let mut candidate = base.clone();
        let kind = mutation
            .get("kind")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                ForgeError::InvalidInput("team mutation requires a string `kind`".into())
            })?;
        match kind {
            "set_coordination" => {
                let mode = mutation
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        ForgeError::InvalidInput("set_coordination requires `mode`".into())
                    })?;
                candidate.coordination = CoordinationMode::parse(mode).ok_or_else(|| {
                    ForgeError::InvalidInput(format!("invalid coordination mode: {mode}"))
                })?;
            }
            "set_max_concurrency" => {
                let value = mutation
                    .get("max_active_agents")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| {
                        ForgeError::InvalidInput(
                            "set_max_concurrency requires `max_active_agents`".into(),
                        )
                    })?;
                candidate.membership_policy.max_active_agents = value.max(1) as u32;
            }
            other => {
                return Err(ForgeError::InvalidInput(format!(
                    "unsupported team mutation kind: {other}"
                )))
            }
        }
        let now = now_millis();
        let next = self.storage.latest_team_revision_number(def.id.as_str())? + 1;
        candidate.revision = next;
        candidate.created_at = now;
        candidate.content_hash = compute_team_revision_hash(&candidate);
        let json_text = serde_json::to_string(&candidate)?;
        self.storage
            .insert_team_revision_only(&candidate, &json_text)?;
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::Team,
            target_id: Some(def.id.to_string()),
            baseline_revision: Some(base.revision),
            candidate_revision: Some(next),
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({"mutation": mutation}),
            risk: "low".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Create a knowledge/experience candidate proposal. The experience is not
    /// written to the knowledge base until promotion is approved.
    pub fn create_knowledge_candidate(
        &self,
        opportunity_id: Option<&str>,
        title: &str,
        rule: &str,
        scope: Value,
        hypothesis: &str,
    ) -> Result<EvolutionProposal, ForgeError> {
        if title.trim().is_empty() || rule.trim().is_empty() || hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "title, rule and hypothesis are required".into(),
            ));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        self.insert_knowledge_proposal(
            opportunity_id,
            title,
            rule,
            scope,
            hypothesis,
            None,
            "candidate",
        )
    }

    /// Insert an experience proposal. `auto_key` marks proposals produced by
    /// the autonomous cycle so later cycles never duplicate the same lesson.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn insert_knowledge_proposal(
        &self,
        opportunity_id: Option<&str>,
        title: &str,
        rule: &str,
        scope: Value,
        hypothesis: &str,
        auto_key: Option<&str>,
        status: &str,
    ) -> Result<EvolutionProposal, ForgeError> {
        if title.trim().is_empty() || rule.trim().is_empty() || hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "title, rule and hypothesis are required".into(),
            ));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let now = now_millis();
        let mut proposed_change = json!({
            "kind": "experience",
            "title": title.trim(),
            "rule": rule.trim(),
            "scope": scope,
        });
        if let Some(key) = auto_key {
            proposed_change["auto_key"] = json!(key);
        }
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::Knowledge,
            target_id: None,
            baseline_revision: None,
            candidate_revision: None,
            hypothesis: hypothesis.trim().to_string(),
            proposed_change,
            risk: "low".into(),
            status: status.to_string(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Create a skill content candidate. Nothing is written to the skill overlay
    /// directory until promotion is approved.
    pub fn create_skill_candidate(
        &self,
        opportunity_id: Option<&str>,
        skill_id: &str,
        content: &str,
        manifest: Option<&str>,
        hypothesis: &str,
    ) -> Result<EvolutionProposal, ForgeError> {
        let skill_id = skill_id.trim();
        if skill_id.is_empty()
            || !skill_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(ForgeError::InvalidInput(format!(
                "invalid skill id: {skill_id}"
            )));
        }
        if content.trim().is_empty() || hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "content and hypothesis are required".into(),
            ));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let now = now_millis();
        let candidate_revision = release::next_skill_revision(&self.data_dir, skill_id)?;
        let baseline_revision = self
            .storage
            .get_active_revision(
                EvolutionTargetKind::Skill.as_str(),
                skill_id,
                GLOBAL_SCOPE_KIND,
                GLOBAL_SCOPE_ID,
            )?
            .map(|p| p.active_revision)
            .unwrap_or(0);
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::Skill,
            target_id: Some(skill_id.to_string()),
            baseline_revision: Some(baseline_revision),
            candidate_revision: Some(candidate_revision),
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({
                "kind": "skill",
                "skill_id": skill_id,
                "content": content,
                "manifest": manifest,
            }),
            risk: "medium".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Project-scoped skill candidate: revision history and overlay belong to
    /// `project_id` when provided, otherwise fall back to global overlay.
    pub fn create_skill_candidate_in_scope(
        &self,
        opportunity_id: Option<&str>,
        skill_id: &str,
        content: &str,
        manifest: Option<&str>,
        hypothesis: &str,
        project_id: Option<&str>,
    ) -> Result<EvolutionProposal, ForgeError> {
        if project_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return self.create_skill_candidate(
                opportunity_id,
                skill_id,
                content,
                manifest,
                hypothesis,
            );
        }
        let skill_id = skill_id.trim();
        if skill_id.is_empty()
            || !skill_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(ForgeError::InvalidInput(format!(
                "invalid skill id: {skill_id}"
            )));
        }
        let pid = project_id.unwrap().trim();
        if content.trim().is_empty() || hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "content and hypothesis are required".into(),
            ));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let now = now_millis();
        let candidate_revision =
            release::next_skill_revision_for(&self.data_dir, skill_id, Some(pid))?;
        let baseline_revision = self
            .storage
            .get_active_revision(
                EvolutionTargetKind::Skill.as_str(),
                skill_id,
                PROJECT_SCOPE_KIND,
                pid,
            )?
            .or(self.storage.get_active_revision(
                EvolutionTargetKind::Skill.as_str(),
                skill_id,
                GLOBAL_SCOPE_KIND,
                GLOBAL_SCOPE_ID,
            )?)
            .map(|p| p.active_revision)
            .unwrap_or(0);
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::Skill,
            target_id: Some(skill_id.to_string()),
            baseline_revision: Some(baseline_revision),
            candidate_revision: Some(candidate_revision),
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({
                "kind": "skill",
                "skill_id": skill_id,
                "content": content,
                "manifest": manifest,
                "scope_preference": "project",
                "project_scope_id": pid,
            }),
            risk: "medium".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Create a generic approved-configuration candidate for workflow/tool/
    /// provider/context-policy/runtime-component targets. The active pointer
    /// selects the revision file under `<data_dir>/evolution/configs/`.
    pub fn create_config_candidate(
        &self,
        opportunity_id: Option<&str>,
        target_kind: &str,
        target_id: &str,
        config: Value,
        hypothesis: &str,
        risk: Option<&str>,
    ) -> Result<EvolutionProposal, ForgeError> {
        let kind = parse_target_kind(target_kind)?;
        if !config_kind_supported(kind) {
            return Err(ForgeError::InvalidInput(format!(
                "target kind '{}' requires a dedicated candidate method",
                kind.as_str()
            )));
        }
        let target_id = target_id.trim();
        if target_id.is_empty() || hypothesis.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "target_id and hypothesis are required".into(),
            ));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let now = now_millis();
        let candidate_revision =
            release::next_config_revision(&self.data_dir, kind.as_str(), target_id)?;
        let baseline_revision = self
            .storage
            .get_active_revision(kind.as_str(), target_id, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)?
            .map(|p| p.active_revision)
            .unwrap_or(0);
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: kind,
            target_id: Some(target_id.to_string()),
            baseline_revision: Some(baseline_revision),
            candidate_revision: Some(candidate_revision),
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({"kind": "config", "config": config}),
            risk: risk.unwrap_or("medium").to_string(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Create a compiled memory-playbook candidate for a project. Promotion
    /// stores the immutable `memory_playbooks` revision and points the active
    /// revision at it; rollback switches back to the previous revision.
    pub fn create_playbook_candidate(
        &self,
        project_id: &str,
        title: &str,
        content: &str,
        source_ids: &[String],
        hypothesis: &str,
    ) -> Result<EvolutionProposal, ForgeError> {
        let title = title.trim();
        let content = content.trim();
        if project_id.trim().is_empty()
            || title.is_empty()
            || content.is_empty()
            || hypothesis.trim().is_empty()
        {
            return Err(ForgeError::InvalidInput(
                "project_id, title, content and hypothesis are required".into(),
            ));
        }
        let now = now_millis();
        let latest = self.storage.latest_playbook_revision(project_id)?;
        let candidate_revision = latest.map(|revision| revision.revision).unwrap_or(0) + 1;
        let baseline_revision = self
            .storage
            .latest_active_revision_for_target(EvolutionTargetKind::Playbook.as_str(), project_id)?
            .map(|pointer| pointer.active_revision)
            .filter(|revision| *revision > 0)
            .unwrap_or(0);
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: None,
            target_kind: EvolutionTargetKind::Playbook,
            target_id: Some(project_id.to_string()),
            baseline_revision: Some(baseline_revision),
            candidate_revision: Some(candidate_revision),
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({
                "kind": "playbook",
                "title": title,
                "content": content,
                "source_ids": source_ids,
                "generated_by": "curator",
            }),
            risk: "low".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }
}
