use super::*;

/// Explicit scope override for promoted knowledge/experience proposals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeScopeOverride {
    Project(String),
    Global,
}

impl EvolutionService {
    /// Promote an eligible/awaiting-approval proposal backed by a completed
    /// experiment evaluation. Proposals without evaluation evidence are
    /// rejected with `PROPOSAL_NOT_VALIDATED`; use `promote_with_override` to
    /// skip validation with an explicit, recorded reason.
    pub fn promote(
        &self,
        proposal_id: &str,
        approved_by: Option<&str>,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        self.promote_with_override(proposal_id, approved_by, scope_kind, scope_id, false, None)
    }

    pub fn promote_with_override(
        &self,
        proposal_id: &str,
        approved_by: Option<&str>,
        scope_kind: &str,
        scope_id: &str,
        allow_unvalidated: bool,
        override_reason: Option<&str>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        self.promote_with_options(
            proposal_id,
            approved_by,
            scope_kind,
            scope_id,
            allow_unvalidated,
            override_reason,
            None,
        )
    }

    pub fn promote_with_options(
        &self,
        proposal_id: &str,
        approved_by: Option<&str>,
        scope_kind: &str,
        scope_id: &str,
        allow_unvalidated: bool,
        override_reason: Option<&str>,
        scope_override: Option<KnowledgeScopeOverride>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        if proposal.proposed_change.get("code_patch").is_some() {
            return Err(ForgeError::InvalidInput(
                "代码补丁提案（code_patch）不能走普通配置晋升；必须经隔离层构建、沙箱编译与独立评测后通过 promote_bundle 激活"
                    .into(),
            ));
        }
        if proposal.status == "promoted" {
            return Err(ForgeError::InvalidInput(format!(
                "proposal {} is already promoted",
                proposal.id
            )));
        }
        // `inconclusive` only means an experiment had no conclusive result; a
        // human may still adopt it explicitly with an override reason.
        if matches!(proposal.status.as_str(), "rejected" | "rolled_back") {
            return Err(ForgeError::InvalidInput(format!(
                "proposal {} was {} by evaluation and cannot be promoted",
                proposal.id, proposal.status
            )));
        }
        let evaluated = self.latest_evaluated_experiment(proposal.id.as_str())?;
        let validated = matches!(proposal.status.as_str(), "eligible" | "awaiting_approval")
            && evaluated.is_some();
        let approver_missing = approved_by.map(|s| s.trim().is_empty()).unwrap_or(true);
        if validated {
            if proposal.status == "awaiting_approval" && approver_missing {
                return Err(ForgeError::InvalidInput(
                    "promotion requires explicit approval (--approved-by NAME)".into(),
                ));
            }
        } else {
            if !allow_unvalidated {
                return Err(ForgeError::InvalidInput(format!(
                    "PROPOSAL_NOT_VALIDATED: proposal {} has no completed experiment evaluation; run an experiment + compare first, or force promotion with a reason",
                    proposal.id
                )));
            }
            if override_reason.map(|s| s.trim().is_empty()).unwrap_or(true) {
                return Err(ForgeError::InvalidInput(
                    "forced promotion requires a non-empty reason".into(),
                ));
            }
            if approver_missing {
                return Err(ForgeError::InvalidInput(
                    "promotion requires explicit approval (--approved-by NAME)".into(),
                ));
            }
        }
        let now = now_millis();
        let mut evidence_json =
            self.promotion_evidence(&proposal, evaluated.as_ref(), override_reason);
        if let Some(obj) = evidence_json.as_object_mut() {
            obj.insert("scope_kind".into(), json!(scope_kind));
            obj.insert("scope_id".into(), json!(scope_id));
        }
        let override_reason_value = if validated {
            None
        } else {
            override_reason.map(|s| s.trim().to_string())
        };
        if proposal.target_kind == EvolutionTargetKind::Knowledge {
            let approver = approved_by
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("approved");
            let change = &proposal.proposed_change;
            let title = change
                .get("title")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    ForgeError::InvalidInput("knowledge proposal missing title".into())
                })?;
            let rule = change.get("rule").and_then(|v| v.as_str()).ok_or_else(|| {
                ForgeError::InvalidInput("knowledge proposal missing rule".into())
            })?;
            let mut scope = change.get("scope").cloned().unwrap_or_else(|| json!({}));
            match &scope_override {
                Some(KnowledgeScopeOverride::Project(pid)) if !pid.trim().is_empty() => {
                    scope["projectId"] = json!(pid.trim());
                }
                Some(KnowledgeScopeOverride::Global) => {
                    scope["projectId"] = json!("global");
                    scope["scope"] = json!("global");
                }
                _ => {}
            }
            let knowledge = KnowledgeService::new(self.storage.clone());
            let duplicate = self
                .storage
                .list_experiences(None, 1_000)?
                .into_iter()
                .find(|e| e.status != ExperienceStatus::Deprecated && e.rule.trim() == rule.trim());
            let experience_id = if let Some(exp) = duplicate {
                knowledge.set_experience_status(&exp.id, ExperienceStatus::Active)?;
                if exp.policy == "muted" {
                    knowledge.set_experience_policy(&exp.id, "auto")?;
                }
                exp.id
            } else {
                let (experience, _) = knowledge.add_experience_candidate(
                    title,
                    rule,
                    scope,
                    json!({"proposal_id": proposal.id.as_str(), "approved_by": approver}),
                )?;
                knowledge.set_experience_status(&experience.id, ExperienceStatus::Active)?;
                experience.id
            };
            let pointer = ActiveRevisionPointer {
                target_kind: EvolutionTargetKind::Knowledge.as_str().to_string(),
                target_id: experience_id.clone(),
                scope_kind: scope_kind.to_string(),
                scope_id: scope_id.to_string(),
                active_revision: 1,
                previous_revision: None,
                generation: 1,
                updated_at: now,
            };
            self.storage.set_active_revision(&pointer)?;
            let promotion = PromotionRecord {
                id: PromotionId::new(),
                target_kind: EvolutionTargetKind::Knowledge.as_str().to_string(),
                target_id: experience_id,
                old_revision: None,
                new_revision: Some(1),
                decision: "promoted".into(),
                approved_by: Some(approver.to_string()),
                created_at: now,
                rolled_back_at: None,
                override_reason: override_reason_value.clone(),
                evidence_json: evidence_json.clone(),
            };
            self.storage.insert_promotion(&promotion)?;
            self.storage
                .set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
            if let Some(opp_id) = &proposal.opportunity_id {
                let _ = self.storage.set_opportunity_status(
                    opp_id.as_str(),
                    OpportunityStatus::Promoted,
                    now,
                );
            }
            return Ok((promotion, pointer));
        }
        if matches!(
            proposal.target_kind,
            EvolutionTargetKind::Skill
                | EvolutionTargetKind::Workflow
                | EvolutionTargetKind::Tool
                | EvolutionTargetKind::Provider
                | EvolutionTargetKind::ContextPolicy
                | EvolutionTargetKind::RuntimeComponent
        ) {
            let approver = approved_by
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("approved")
                .to_string();
            let target_id = proposal.target_id.clone().ok_or_else(|| {
                ForgeError::InvalidInput("promotion proposal has no target_id".into())
            })?;
            let candidate_revision = proposal.candidate_revision.ok_or_else(|| {
                ForgeError::InvalidInput("promotion proposal has no candidate_revision".into())
            })?;
            let existing_pointer = self.storage.get_active_revision(
                proposal.target_kind.as_str(),
                &target_id,
                scope_kind,
                scope_id,
            )?;
            let old_active = existing_pointer
                .as_ref()
                .map(|p| p.active_revision)
                .unwrap_or(0);
            if proposal.target_kind == EvolutionTargetKind::Skill {
                let change = &proposal.proposed_change;
                let content = change
                    .get("content")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        ForgeError::InvalidInput("skill proposal missing content".into())
                    })?;
                let manifest = change.get("manifest").and_then(|v| v.as_str());
                let skill_project = if scope_kind == super::PROJECT_SCOPE_KIND {
                    Some(scope_id)
                } else {
                    None
                };
                if old_active > 0 {
                    release::backup_active_skill_for(
                        &self.data_dir,
                        &target_id,
                        skill_project,
                        old_active,
                    )?;
                }
                release::write_skill_revision_for(
                    &self.data_dir,
                    &target_id,
                    skill_project,
                    candidate_revision,
                    content,
                    manifest,
                )?;
            } else {
                let config = proposal
                    .proposed_change
                    .get("config")
                    .cloned()
                    .ok_or_else(|| {
                        ForgeError::InvalidInput("config proposal missing config value".into())
                    })?;
                release::write_config_revision(
                    &self.data_dir,
                    proposal.target_kind.as_str(),
                    &target_id,
                    candidate_revision,
                    &config,
                )?;
            }
            let pointer = ActiveRevisionPointer {
                target_kind: proposal.target_kind.as_str().to_string(),
                target_id: target_id.clone(),
                scope_kind: scope_kind.to_string(),
                scope_id: scope_id.to_string(),
                active_revision: candidate_revision,
                previous_revision: if old_active > 0 {
                    Some(old_active)
                } else {
                    None
                },
                generation: existing_pointer.map(|p| p.generation + 1).unwrap_or(1),
                updated_at: now,
            };
            self.storage.set_active_revision(&pointer)?;
            let promotion = PromotionRecord {
                id: PromotionId::new(),
                target_kind: proposal.target_kind.as_str().to_string(),
                target_id,
                old_revision: if old_active > 0 {
                    Some(old_active)
                } else {
                    None
                },
                new_revision: Some(candidate_revision),
                decision: "promoted".into(),
                approved_by: Some(approver),
                created_at: now,
                rolled_back_at: None,
                override_reason: override_reason_value.clone(),
                evidence_json: evidence_json.clone(),
            };
            self.storage.insert_promotion(&promotion)?;
            self.storage
                .set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
            if let Some(opp_id) = &proposal.opportunity_id {
                let _ = self.storage.set_opportunity_status(
                    opp_id.as_str(),
                    OpportunityStatus::Promoted,
                    now,
                );
            }
            return Ok((promotion, pointer));
        }
        if proposal.target_kind == EvolutionTargetKind::Playbook {
            let approver = approved_by
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("approved")
                .to_string();
            let project_id = proposal.target_id.clone().ok_or_else(|| {
                ForgeError::InvalidInput("playbook proposal has no project_id".into())
            })?;
            let candidate_revision = proposal.candidate_revision.ok_or_else(|| {
                ForgeError::InvalidInput("playbook proposal has no candidate_revision".into())
            })?;
            let content = proposal
                .proposed_change
                .get("content")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    ForgeError::InvalidInput("playbook proposal missing content".into())
                })?;
            let source_ids = proposal
                .proposed_change
                .get("source_ids")
                .cloned()
                .unwrap_or_else(|| json!([]));
            if self
                .storage
                .get_playbook_revision(&project_id, candidate_revision)?
                .is_none()
            {
                self.storage.insert_playbook_revision(&PlaybookRevision {
                    id: uuid::Uuid::new_v4().to_string(),
                    project_id: project_id.clone(),
                    revision: candidate_revision,
                    content: content.to_string(),
                    source_ids_json: source_ids.to_string(),
                    created_at: now,
                })?;
            }
            let existing_pointer = self.storage.latest_active_revision_for_target(
                EvolutionTargetKind::Playbook.as_str(),
                &project_id,
            )?;
            let old_active = existing_pointer
                .as_ref()
                .map(|p| p.active_revision)
                .unwrap_or(0);
            let pointer = ActiveRevisionPointer {
                target_kind: EvolutionTargetKind::Playbook.as_str().to_string(),
                target_id: project_id.clone(),
                scope_kind: scope_kind.to_string(),
                scope_id: scope_id.to_string(),
                active_revision: candidate_revision,
                previous_revision: if old_active > 0 {
                    Some(old_active)
                } else {
                    None
                },
                generation: existing_pointer
                    .as_ref()
                    .map(|p| p.generation + 1)
                    .unwrap_or(1),
                updated_at: now,
            };
            self.storage.set_active_revision(&pointer)?;
            let promotion = PromotionRecord {
                id: PromotionId::new(),
                target_kind: EvolutionTargetKind::Playbook.as_str().to_string(),
                target_id: project_id,
                old_revision: if old_active > 0 {
                    Some(old_active)
                } else {
                    None
                },
                new_revision: Some(candidate_revision),
                decision: "promoted".into(),
                approved_by: Some(approver),
                created_at: now,
                rolled_back_at: None,
                override_reason: override_reason_value.clone(),
                evidence_json: evidence_json.clone(),
            };
            self.storage.insert_promotion(&promotion)?;
            self.storage
                .set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
            if let Some(opp_id) = &proposal.opportunity_id {
                let _ = self.storage.set_opportunity_status(
                    opp_id.as_str(),
                    OpportunityStatus::Promoted,
                    now,
                );
            }
            return Ok((promotion, pointer));
        }
        let target_id = proposal.target_id.clone().ok_or_else(|| {
            ForgeError::InvalidInput("promotion proposal has no target_id".into())
        })?;
        let candidate_revision = proposal.candidate_revision.ok_or_else(|| {
            ForgeError::InvalidInput("promotion proposal has no candidate_revision".into())
        })?;
        let baseline_revision = proposal.baseline_revision.ok_or_else(|| {
            ForgeError::InvalidInput("promotion proposal has no baseline_revision".into())
        })?;
        let existing_pointer = self.storage.get_active_revision(
            proposal.target_kind.as_str(),
            &target_id,
            scope_kind,
            scope_id,
        )?;
        let generation = existing_pointer.map(|p| p.generation + 1).unwrap_or(1);
        match proposal.target_kind {
            EvolutionTargetKind::Agent if scope_kind != super::PROJECT_SCOPE_KIND => {
                AgentRegistry::new(self.storage.clone())
                    .activate_revision(&target_id, candidate_revision)?;
            }
            EvolutionTargetKind::Agent => {
                // Project-scoped agent overrides only move the project pointer;
                // the global agent definition keeps its active revision.
            }
            EvolutionTargetKind::Team => {
                TeamService::new(self.storage.clone())
                    .activate_revision(&target_id, candidate_revision)?;
            }
            other => {
                return Err(ForgeError::InvalidInput(format!(
                    "promotion for target kind '{}' is not implemented yet",
                    other.as_str()
                )))
            }
        }
        let pointer = ActiveRevisionPointer {
            target_kind: proposal.target_kind.as_str().to_string(),
            target_id: target_id.clone(),
            scope_kind: scope_kind.to_string(),
            scope_id: scope_id.to_string(),
            active_revision: candidate_revision,
            previous_revision: Some(baseline_revision),
            generation,
            updated_at: now,
        };
        self.storage.set_active_revision(&pointer)?;
        let promotion = PromotionRecord {
            id: PromotionId::new(),
            target_kind: proposal.target_kind.as_str().to_string(),
            target_id: target_id.clone(),
            old_revision: Some(baseline_revision),
            new_revision: Some(candidate_revision),
            decision: "promoted".into(),
            approved_by: approved_by
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            created_at: now,
            rolled_back_at: None,
            override_reason: override_reason_value.clone(),
            evidence_json: evidence_json.clone(),
        };
        self.storage.insert_promotion(&promotion)?;
        self.storage
            .set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
        if let Some(opp_id) = &proposal.opportunity_id {
            let _ = self.storage.set_opportunity_status(
                opp_id.as_str(),
                OpportunityStatus::Promoted,
                now,
            );
        }
        Ok((promotion, pointer))
    }

    /// Restore the previous active revision pointer. Does not undo completed
    /// user file changes.
    pub fn rollback(
        &self,
        target_kind: &str,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
        approved_by: Option<&str>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let (record, pointer) =
            self.rollback_inner(target_kind, target_id, scope_kind, scope_id, approved_by)?;
        let _ = self.mark_rolled_back_proposal(&record);
        Ok((record, pointer))
    }

    fn rollback_inner(
        &self,
        target_kind: &str,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
        approved_by: Option<&str>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let kind = parse_target_kind(target_kind)?;
        let pointer = self
            .storage
            .get_active_revision(kind.as_str(), target_id, scope_kind, scope_id)?
            .ok_or_else(|| {
                ForgeError::InvalidInput("no active revision pointer for target".into())
            })?;
        let now = now_millis();
        if kind == EvolutionTargetKind::Knowledge {
            let knowledge = KnowledgeService::new(self.storage.clone());
            knowledge.set_experience_status(target_id, ExperienceStatus::Deprecated)?;
            self.storage
                .mark_latest_promotion_rolled_back(kind.as_str(), target_id, now)?;
            let new_pointer = ActiveRevisionPointer {
                target_kind: kind.as_str().to_string(),
                target_id: target_id.to_string(),
                scope_kind: scope_kind.to_string(),
                scope_id: scope_id.to_string(),
                active_revision: 0,
                previous_revision: Some(pointer.active_revision),
                generation: pointer.generation + 1,
                updated_at: now,
            };
            self.storage.set_active_revision(&new_pointer)?;
            let record = PromotionRecord {
                id: PromotionId::new(),
                target_kind: kind.as_str().to_string(),
                target_id: target_id.to_string(),
                old_revision: Some(pointer.active_revision),
                new_revision: Some(0),
                decision: "rolled_back".into(),
                approved_by: approved_by.map(|s| s.to_string()),
                created_at: now,
                rolled_back_at: None,
                override_reason: None,
                evidence_json: json!({}),
            };
            self.storage.insert_promotion(&record)?;
            return Ok((record, new_pointer));
        }
        if matches!(
            kind,
            EvolutionTargetKind::Skill
                | EvolutionTargetKind::Workflow
                | EvolutionTargetKind::Tool
                | EvolutionTargetKind::Provider
                | EvolutionTargetKind::ContextPolicy
                | EvolutionTargetKind::RuntimeComponent
        ) {
            let previous = pointer.previous_revision.unwrap_or(0);
            if kind == EvolutionTargetKind::Skill {
                let skill_project = if scope_kind == super::PROJECT_SCOPE_KIND {
                    Some(scope_id)
                } else {
                    None
                };
                release::restore_skill_revision_for(
                    &self.data_dir,
                    target_id,
                    skill_project,
                    if previous > 0 { Some(previous) } else { None },
                )?;
            }
            self.storage
                .mark_latest_promotion_rolled_back(kind.as_str(), target_id, now)?;
            let new_pointer = ActiveRevisionPointer {
                target_kind: kind.as_str().to_string(),
                target_id: target_id.to_string(),
                scope_kind: scope_kind.to_string(),
                scope_id: scope_id.to_string(),
                active_revision: previous,
                previous_revision: Some(pointer.active_revision),
                generation: pointer.generation + 1,
                updated_at: now,
            };
            self.storage.set_active_revision(&new_pointer)?;
            let record = PromotionRecord {
                id: PromotionId::new(),
                target_kind: kind.as_str().to_string(),
                target_id: target_id.to_string(),
                old_revision: Some(pointer.active_revision),
                new_revision: Some(previous),
                decision: "rolled_back".into(),
                approved_by: approved_by.map(|s| s.to_string()),
                created_at: now,
                rolled_back_at: None,
                override_reason: None,
                evidence_json: json!({}),
            };
            self.storage.insert_promotion(&record)?;
            return Ok((record, new_pointer));
        }
        if kind == EvolutionTargetKind::Playbook {
            let previous = pointer.previous_revision.unwrap_or(0);
            self.storage
                .mark_latest_promotion_rolled_back(kind.as_str(), target_id, now)?;
            let new_pointer = ActiveRevisionPointer {
                target_kind: kind.as_str().to_string(),
                target_id: target_id.to_string(),
                scope_kind: scope_kind.to_string(),
                scope_id: scope_id.to_string(),
                active_revision: previous,
                previous_revision: Some(pointer.active_revision),
                generation: pointer.generation + 1,
                updated_at: now,
            };
            self.storage.set_active_revision(&new_pointer)?;
            let record = PromotionRecord {
                id: PromotionId::new(),
                target_kind: kind.as_str().to_string(),
                target_id: target_id.to_string(),
                old_revision: Some(pointer.active_revision),
                new_revision: Some(previous),
                decision: "rolled_back".into(),
                approved_by: approved_by.map(|s| s.to_string()),
                created_at: now,
                rolled_back_at: None,
                override_reason: None,
                evidence_json: json!({}),
            };
            self.storage.insert_promotion(&record)?;
            return Ok((record, new_pointer));
        }
        let previous = pointer.previous_revision.ok_or_else(|| {
            ForgeError::InvalidInput(
                "active revision has no previous revision to roll back to".into(),
            )
        })?;
        match kind {
            EvolutionTargetKind::Agent if scope_kind != super::PROJECT_SCOPE_KIND => {
                AgentRegistry::new(self.storage.clone()).activate_revision(target_id, previous)?;
            }
            EvolutionTargetKind::Agent => {}
            EvolutionTargetKind::Team => {
                TeamService::new(self.storage.clone()).activate_revision(target_id, previous)?;
            }
            other => {
                return Err(ForgeError::InvalidInput(format!(
                    "rollback for target kind '{}' is not implemented yet",
                    other.as_str()
                )))
            }
        }
        self.storage
            .mark_latest_promotion_rolled_back(kind.as_str(), target_id, now)?;
        let new_pointer = ActiveRevisionPointer {
            target_kind: kind.as_str().to_string(),
            target_id: target_id.to_string(),
            scope_kind: scope_kind.to_string(),
            scope_id: scope_id.to_string(),
            active_revision: previous,
            previous_revision: Some(pointer.active_revision),
            generation: pointer.generation + 1,
            updated_at: now,
        };
        self.storage.set_active_revision(&new_pointer)?;
        let record = PromotionRecord {
            id: PromotionId::new(),
            target_kind: kind.as_str().to_string(),
            target_id: target_id.to_string(),
            old_revision: Some(pointer.active_revision),
            new_revision: Some(previous),
            decision: "rolled_back".into(),
            approved_by: approved_by.map(|s| s.to_string()),
            created_at: now,
            rolled_back_at: None,
            override_reason: None,
            evidence_json: json!({}),
        };
        self.storage.insert_promotion(&record)?;
        Ok((record, new_pointer))
    }

    fn mark_rolled_back_proposal(&self, record: &PromotionRecord) -> Result<(), ForgeError> {
        if record.decision != "rolled_back" {
            return Ok(());
        }
        let exp_rule = if record.target_kind == EvolutionTargetKind::Knowledge.as_str() {
            self.storage
                .list_experiences(None, 2_000)?
                .into_iter()
                .find(|e| e.id == record.target_id)
                .map(|e| e.rule.trim().to_string())
        } else {
            None
        };
        let now = now_millis();
        for p in self.storage.list_evolution_proposals(1_000)? {
            if p.status != "promoted" || p.target_kind.as_str() != record.target_kind {
                continue;
            }
            let target_match = p.target_id.as_deref() == Some(record.target_id.as_str());
            let rule_match = exp_rule.as_ref().is_some_and(|r| {
                p.proposed_change
                    .get("rule")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim() == r.as_str())
                    .unwrap_or(false)
            });
            if target_match || rule_match {
                self.storage
                    .set_evolution_proposal_status(p.id.as_str(), "rolled_back", now)?;
                if let Some(opp_id) = p.opportunity_id.as_ref() {
                    let _ = self.storage.set_opportunity_status(
                        opp_id.as_str(),
                        OpportunityStatus::Open,
                        now,
                    );
                }
            }
        }
        Ok(())
    }
}

impl EvolutionService {
    fn latest_evaluated_experiment(
        &self,
        proposal_id: &str,
    ) -> Result<Option<EvolutionExperiment>, ForgeError> {
        Ok(self
            .storage
            .list_evolution_experiments(Some(proposal_id), 50)?
            .into_iter()
            .find(|e| e.status == "evaluated"))
    }

    fn promotion_evidence(
        &self,
        proposal: &EvolutionProposal,
        evaluated: Option<&EvolutionExperiment>,
        override_reason: Option<&str>,
    ) -> Value {
        let observation_kind = proposal
            .proposed_change
            .get("scope")
            .and_then(|s| s.get("observation_kind"))
            .and_then(|v| v.as_str())
            .or_else(|| {
                proposal
                    .proposed_change
                    .get("observation_kind")
                    .and_then(|v| v.as_str())
            })
            .or_else(|| {
                proposal
                    .proposed_change
                    .get("auto_key")
                    .and_then(|v| v.as_str())
            })
            .map(str::to_string);
        match evaluated {
            Some(exp) => {
                let samples = self
                    .storage
                    .list_evolution_samples(exp.id.as_str())
                    .unwrap_or_default();
                json!({
                    "proposal_id": proposal.id.as_str(),
                    "experiment_id": exp.id.as_str(),
                    "experiment_status": exp.status,
                    "baseline_fingerprint": exp.baseline_fingerprint,
                    "evaluator_fingerprint": exp.evaluator_fingerprint,
                    "samples": samples.len(),
                    "proposal_status": proposal.status,
                    "observation_kind": observation_kind,
                })
            }
            None => json!({
                "proposal_id": proposal.id.as_str(),
                "override": true,
                "reason": override_reason,
                "proposal_status": proposal.status,
                "observation_kind": observation_kind,
            }),
        }
    }
}
