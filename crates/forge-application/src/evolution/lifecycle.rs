use super::*;

impl EvolutionService {
    /// Promote an eligible/awaiting-approval proposal. Only Agent and Team
    /// revisions have implemented activation; other targets return a clear error.
    pub fn promote(
        &self,
        proposal_id: &str,
        approved_by: Option<&str>,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        if !matches!(proposal.status.as_str(), "eligible" | "awaiting_approval") {
            return Err(ForgeError::InvalidInput(format!(
                "proposal {} is not eligible for promotion (status={})",
                proposal.id, proposal.status
            )));
        }
        if proposal.status == "awaiting_approval" && approved_by.map(|s| s.trim().is_empty()).unwrap_or(true) {
            return Err(ForgeError::InvalidInput(
                "promotion requires explicit approval (--approved-by NAME)".into(),
            ));
        }
        let now = now_millis();
        if proposal.target_kind == EvolutionTargetKind::Knowledge {
            let approver = approved_by
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("approved");
            let change = &proposal.proposed_change;
            let title = change.get("title").and_then(|v| v.as_str()).ok_or_else(|| ForgeError::InvalidInput("knowledge proposal missing title".into()))?;
            let rule = change.get("rule").and_then(|v| v.as_str()).ok_or_else(|| ForgeError::InvalidInput("knowledge proposal missing rule".into()))?;
            let scope = change.get("scope").cloned().unwrap_or_else(|| json!({}));
            let knowledge = KnowledgeService::new(self.storage.clone());
            let (experience, _) = knowledge
                .add_experience_candidate(title, rule, scope, json!({"proposal_id": proposal.id.as_str(), "approved_by": approver}))?;
            knowledge.set_experience_status(&experience.id, ExperienceStatus::Active)?;
            let pointer = ActiveRevisionPointer {
                target_kind: EvolutionTargetKind::Knowledge.as_str().to_string(),
                target_id: experience.id.clone(),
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
                target_id: experience.id,
                old_revision: None,
                new_revision: Some(1),
                decision: "promoted".into(),
                approved_by: Some(approver.to_string()),
                created_at: now,
                rolled_back_at: None,
            };
            self.storage.insert_promotion(&promotion)?;
            self.storage.set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
            if let Some(opp_id) = &proposal.opportunity_id {
                let _ = self.storage.set_opportunity_status(opp_id.as_str(), OpportunityStatus::Promoted, now);
            }
            return Ok((promotion, pointer));
        }
        if matches!(proposal.target_kind, EvolutionTargetKind::Skill | EvolutionTargetKind::Workflow | EvolutionTargetKind::Tool | EvolutionTargetKind::Provider | EvolutionTargetKind::ContextPolicy | EvolutionTargetKind::RuntimeComponent) {
            let approver = approved_by
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("approved")
                .to_string();
            let target_id = proposal
                .target_id
                .clone()
                .ok_or_else(|| ForgeError::InvalidInput("promotion proposal has no target_id".into()))?;
            let candidate_revision = proposal
                .candidate_revision
                .ok_or_else(|| ForgeError::InvalidInput("promotion proposal has no candidate_revision".into()))?;
            let existing_pointer = self.storage.get_active_revision(
                proposal.target_kind.as_str(),
                &target_id,
                scope_kind,
                scope_id,
            )?;
            let old_active = existing_pointer.as_ref().map(|p| p.active_revision).unwrap_or(0);
            if proposal.target_kind == EvolutionTargetKind::Skill {
                let change = &proposal.proposed_change;
                let content = change.get("content").and_then(|v| v.as_str()).ok_or_else(|| {
                    ForgeError::InvalidInput("skill proposal missing content".into())
                })?;
                let manifest = change.get("manifest").and_then(|v| v.as_str());
                if old_active > 0 {
                    release::backup_active_skill(&self.data_dir, &target_id, old_active)?;
                }
                release::write_skill_revision(&self.data_dir, &target_id, candidate_revision, content, manifest)?;
            } else {
                let config = proposal
                    .proposed_change
                    .get("config")
                    .cloned()
                    .ok_or_else(|| ForgeError::InvalidInput("config proposal missing config value".into()))?;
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
                previous_revision: if old_active > 0 { Some(old_active) } else { None },
                generation: existing_pointer.map(|p| p.generation + 1).unwrap_or(1),
                updated_at: now,
            };
            self.storage.set_active_revision(&pointer)?;
            let promotion = PromotionRecord {
                id: PromotionId::new(),
                target_kind: proposal.target_kind.as_str().to_string(),
                target_id,
                old_revision: if old_active > 0 { Some(old_active) } else { None },
                new_revision: Some(candidate_revision),
                decision: "promoted".into(),
                approved_by: Some(approver),
                created_at: now,
                rolled_back_at: None,
            };
            self.storage.insert_promotion(&promotion)?;
            self.storage.set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
            if let Some(opp_id) = &proposal.opportunity_id {
                let _ = self.storage.set_opportunity_status(opp_id.as_str(), OpportunityStatus::Promoted, now);
            }
            return Ok((promotion, pointer));
        }
        let target_id = proposal
            .target_id
            .clone()
            .ok_or_else(|| ForgeError::InvalidInput("promotion proposal has no target_id".into()))?;
        let candidate_revision = proposal
            .candidate_revision
            .ok_or_else(|| ForgeError::InvalidInput("promotion proposal has no candidate_revision".into()))?;
        let baseline_revision = proposal
            .baseline_revision
            .ok_or_else(|| ForgeError::InvalidInput("promotion proposal has no baseline_revision".into()))?;
        let existing_pointer = self
            .storage
            .get_active_revision(proposal.target_kind.as_str(), &target_id, scope_kind, scope_id)?;
        let generation = existing_pointer.map(|p| p.generation + 1).unwrap_or(1);
        match proposal.target_kind {
            EvolutionTargetKind::Agent => {
                AgentRegistry::new(self.storage.clone()).activate_revision(&target_id, candidate_revision)?;
            }
            EvolutionTargetKind::Team => {
                TeamService::new(self.storage.clone()).activate_revision(&target_id, candidate_revision)?;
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
            approved_by: approved_by.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            created_at: now,
            rolled_back_at: None,
        };
        self.storage.insert_promotion(&promotion)?;
        self.storage
            .set_evolution_proposal_status(proposal.id.as_str(), "promoted", now)?;
        if let Some(opp_id) = &proposal.opportunity_id {
            let _ = self
                .storage
                .set_opportunity_status(opp_id.as_str(), OpportunityStatus::Promoted, now);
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
        let kind = parse_target_kind(target_kind)?;
        let pointer = self
            .storage
            .get_active_revision(kind.as_str(), target_id, scope_kind, scope_id)?
            .ok_or_else(|| ForgeError::InvalidInput("no active revision pointer for target".into()))?;
        let now = now_millis();
        if kind == EvolutionTargetKind::Knowledge {
            let knowledge = KnowledgeService::new(self.storage.clone());
            knowledge.set_experience_status(target_id, ExperienceStatus::Deprecated)?;
            self.storage.mark_latest_promotion_rolled_back(kind.as_str(), target_id, now)?;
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
            };
            self.storage.insert_promotion(&record)?;
            return Ok((record, new_pointer));
        }
        if matches!(kind, EvolutionTargetKind::Skill | EvolutionTargetKind::Workflow | EvolutionTargetKind::Tool | EvolutionTargetKind::Provider | EvolutionTargetKind::ContextPolicy | EvolutionTargetKind::RuntimeComponent) {
            let previous = pointer.previous_revision.unwrap_or(0);
            if kind == EvolutionTargetKind::Skill {
                release::restore_skill_revision(
                    &self.data_dir,
                    target_id,
                    if previous > 0 { Some(previous) } else { None },
                )?;
            }
            self.storage.mark_latest_promotion_rolled_back(kind.as_str(), target_id, now)?;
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
            };
            self.storage.insert_promotion(&record)?;
            return Ok((record, new_pointer));
        }
        let previous = pointer
            .previous_revision
            .ok_or_else(|| ForgeError::InvalidInput("active revision has no previous revision to roll back to".into()))?;
        match kind {
            EvolutionTargetKind::Agent => {
                AgentRegistry::new(self.storage.clone()).activate_revision(target_id, previous)?;
            }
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
        };
        self.storage.insert_promotion(&record)?;
        Ok((record, new_pointer))
    }
}
