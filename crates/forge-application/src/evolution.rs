//! Forge Evolution service (Slice B): observations → opportunities → candidates
//! → experiments → promotion/rollback, reusing existing Agent/Team revision rows
//! and the independent evaluation comparison/promotion gate.

use crate::agents::{compute_agent_revision_hash, AgentRegistry};
use crate::teams::{compute_team_revision_hash, TeamService};
use forge_domain::*;
use forge_knowledge::KnowledgeService;
use forge_evaluation::{
    compare_evaluations, EvaluationComparison, EvaluationSample, PromotionDecision, PromotionPolicy,
};
use forge_store::Storage;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone)]
pub struct EvolutionService {
    storage: Arc<Storage>,
}

fn parse_target_kind(raw: &str) -> Result<EvolutionTargetKind, ForgeError> {
    EvolutionTargetKind::parse(raw)
        .ok_or_else(|| ForgeError::InvalidInput(format!("invalid evolution target kind: {raw}")))
}

fn apply_agent_mutation(revision: &mut AgentRevision, mutation: &Value) -> Result<(), ForgeError> {
    let kind = mutation
        .get("kind")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ForgeError::InvalidInput("agent mutation requires a string `kind`".into()))?;
    match kind {
        "enable_skill" => {
            let skill = mutation
                .get("skill")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ForgeError::InvalidInput("enable_skill requires `skill`".into()))?;
            if !revision.skills.required.iter().any(|s| s == skill) {
                revision.skills.required.push(skill.to_string());
            }
            revision.skills.optional.retain(|s| s != skill);
        }
        "disable_skill" => {
            let skill = mutation
                .get("skill")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ForgeError::InvalidInput("disable_skill requires `skill`".into()))?;
            revision.skills.required.retain(|s| s != skill);
            revision.skills.optional.retain(|s| s != skill);
        }
        "set_context_policy" => {
            if let Some(v) = mutation.get("max_initial_tokens").and_then(|v| v.as_u64()) {
                revision.context_policy.max_initial_tokens = v as usize;
            }
            if let Some(v) = mutation.get("max_knowledge_tokens").and_then(|v| v.as_u64()) {
                revision.context_policy.max_knowledge_tokens = v as usize;
            }
            if let Some(v) = mutation.get("max_source_tokens").and_then(|v| v.as_u64()) {
                revision.context_policy.max_source_tokens = v as usize;
            }
            if mutation.get("max_initial_tokens").is_none()
                && mutation.get("max_knowledge_tokens").is_none()
                && mutation.get("max_source_tokens").is_none()
            {
                return Err(ForgeError::InvalidInput(
                    "set_context_policy requires at least one context field".into(),
                ));
            }
        }
        "set_model_policy" => {
            if let Some(v) = mutation.get("strategy").and_then(|v| v.as_str()) {
                revision.model_policy.strategy = v.to_string();
            }
            if let Some(v) = mutation.get("preferred_tier").and_then(|v| v.as_str()) {
                revision.model_policy.preferred_tier = v.to_string();
            }
            if let Some(v) = mutation.get("allow_fallback").and_then(|v| v.as_bool()) {
                revision.model_policy.allow_fallback = v;
            }
            if mutation.get("provider").is_some() || mutation.get("model").is_some() {
                let provider = mutation.get("provider").and_then(|v| v.as_str());
                let model = mutation.get("model").and_then(|v| v.as_str());
                if provider.is_some() != model.is_some() {
                    return Err(ForgeError::InvalidInput(
                        "set_model_policy requires provider and model together".into(),
                    ));
                }
                revision.model_policy.provider = provider.map(|s| s.to_string());
                revision.model_policy.model = model.map(|s| s.to_string());
            }
        }
        "set_instructions" => {
            let text = mutation
                .get("instructions")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ForgeError::InvalidInput("set_instructions requires `instructions`".into()))?;
            revision.instructions = text.to_string();
        }
        other => {
            return Err(ForgeError::InvalidInput(format!(
                "unsupported agent mutation kind: {other}"
            )))
        }
    }
    Ok(())
}

fn sample_metrics_to_map(value: &Value) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    if let Some(map) = value.as_object() {
        for (k, v) in map {
            if let Some(n) = v.as_f64() {
                out.insert(k.clone(), n);
            }
        }
    }
    out
}

impl EvolutionService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn scan_opportunities(&self) -> Result<Vec<ImprovementOpportunity>, ForgeError> {
        Ok(self.storage.aggregate_opportunities()?)
    }

    pub fn list_opportunities(&self, limit: usize) -> Result<Vec<ImprovementOpportunity>, ForgeError> {
        Ok(self.storage.list_opportunities(limit)?)
    }

    pub fn get_opportunity(&self, id: &str) -> Result<ImprovementOpportunity, ForgeError> {
        self.storage
            .get_opportunity(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("opportunity not found: {id}")))
    }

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
            return Err(ForgeError::InvalidInput(format!("agent is archived: {}", def.id)));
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
        self.storage.insert_agent_revision_only(&candidate, &manifest_json)?;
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
            .ok_or_else(|| ForgeError::InvalidInput("team mutation requires a string `kind`".into()))?;
        match kind {
            "set_coordination" => {
                let mode = mutation
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| ForgeError::InvalidInput("set_coordination requires `mode`".into()))?;
                candidate.coordination = CoordinationMode::parse(mode)
                    .ok_or_else(|| ForgeError::InvalidInput(format!("invalid coordination mode: {mode}")))?;
            }
            "set_max_concurrency" => {
                let value = mutation
                    .get("max_active_agents")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| ForgeError::InvalidInput("set_max_concurrency requires `max_active_agents`".into()))?;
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
        self.storage.insert_team_revision_only(&candidate, &json_text)?;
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
            return Err(ForgeError::InvalidInput("title, rule and hypothesis are required".into()));
        }
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let now = now_millis();
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::Knowledge,
            target_id: None,
            baseline_revision: None,
            candidate_revision: None,
            hypothesis: hypothesis.trim().to_string(),
            proposed_change: json!({
                "kind": "experience",
                "title": title.trim(),
                "rule": rule.trim(),
                "scope": scope,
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

    pub fn list_proposals(&self, limit: usize) -> Result<Vec<EvolutionProposal>, ForgeError> {
        Ok(self.storage.list_evolution_proposals(limit)?)
    }

    pub fn get_proposal(&self, id: &str) -> Result<EvolutionProposal, ForgeError> {
        self.storage
            .get_evolution_proposal(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("proposal not found: {id}")))
    }

    /// Reject a proposal that is not promoted. Promoted proposals must be rolled back.
    pub fn reject_proposal(&self, proposal_id: &str) -> Result<EvolutionProposal, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        if proposal.status == "promoted" {
            return Err(ForgeError::InvalidInput(
                "cannot reject a promoted proposal; use rollback instead".into(),
            ));
        }
        if proposal.status == "rejected" {
            return Ok(proposal);
        }
        let now = now_millis();
        self.storage
            .set_evolution_proposal_status(proposal.id.as_str(), "rejected", now)?;
        self.get_proposal(proposal_id)
    }

    pub fn create_experiment(
        &self,
        proposal_id: &str,
        specification: Value,
    ) -> Result<EvolutionExperiment, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let now = now_millis();
        let evaluator_fingerprint = specification
            .get("evaluator_fingerprint")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let baseline_fingerprint = specification
            .get("baseline_fingerprint")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                format!(
                    "{}:{}:{}",
                    proposal.target_kind.as_str(),
                    proposal.target_id.clone().unwrap_or_default(),
                    proposal.baseline_revision.map(|r| r.to_string()).unwrap_or_else(|| "-".into())
                )
            });
        let experiment = EvolutionExperiment {
            id: ExperimentId::new(),
            proposal_id: proposal.id.clone(),
            specification,
            baseline_fingerprint,
            evaluator_fingerprint,
            status: "planned".into(),
            started_at: None,
            finished_at: None,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_experiment(&experiment)?;
        if proposal.status == "candidate" || proposal.status == "proposed" {
            self.storage
                .set_evolution_proposal_status(proposal.id.as_str(), "experimenting", now)?;
        }
        Ok(experiment)
    }

    pub fn get_experiment(&self, id: &str) -> Result<EvolutionExperiment, ForgeError> {
        self.storage
            .get_evolution_experiment(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("experiment not found: {id}")))
    }

    pub fn list_experiments(
        &self,
        proposal_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperiment>, ForgeError> {
        Ok(self.storage.list_evolution_experiments(proposal_id, limit)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_sample(
        &self,
        experiment_id: &str,
        fixture_id: &str,
        variant_id: &str,
        repetition: u32,
        execution_success: bool,
        checks_passed: bool,
        task_success: bool,
        duration_ms: u64,
        metrics: Value,
        environment_fingerprint: Option<&str>,
        runtime_fingerprint: Option<&str>,
    ) -> Result<EvolutionSampleRecord, ForgeError> {
        let experiment = self.get_experiment(experiment_id)?;
        if fixture_id.trim().is_empty() || variant_id.trim().is_empty() {
            return Err(ForgeError::InvalidInput("fixture_id and variant_id are required".into()));
        }
        let now = now_millis();
        let record = EvolutionSampleRecord {
            id: uuid::Uuid::new_v4().to_string(),
            experiment_id: experiment.id.clone(),
            fixture_id: fixture_id.to_string(),
            variant_id: variant_id.to_string(),
            repetition,
            execution_success,
            checks_passed,
            task_success,
            duration_ms,
            metrics,
            environment_fingerprint: environment_fingerprint
                .map(|s| s.to_string())
                .unwrap_or_else(|| "local".into()),
            runtime_fingerprint: runtime_fingerprint
                .map(|s| s.to_string())
                .unwrap_or_else(|| "stable".into()),
            created_at: now,
        };
        self.storage.upsert_evolution_sample(&record)?;
        if experiment.status == "planned" {
            self.storage.update_evolution_experiment_status(
                experiment.id.as_str(),
                "running",
                Some(now),
                None,
                now,
            )?;
        }
        Ok(record)
    }

    pub fn list_samples(&self, experiment_id: &str) -> Result<Vec<EvolutionSampleRecord>, ForgeError> {
        self.get_experiment(experiment_id)?;
        Ok(self.storage.list_evolution_samples(experiment_id)?)
    }

    pub fn compare_experiment(
        &self,
        experiment_id: &str,
        baseline_variant: &str,
        candidate_variant: &str,
        policy: &PromotionPolicy,
    ) -> Result<EvaluationComparison, ForgeError> {
        let experiment = self.get_experiment(experiment_id)?;
        let records = self.storage.list_evolution_samples(experiment.id.as_str())?;
        let samples: Vec<EvaluationSample> = records
            .iter()
            .map(|r| EvaluationSample {
                fixture_id: r.fixture_id.clone(),
                variant_id: r.variant_id.clone(),
                repetition: r.repetition,
                execution_success: r.execution_success,
                checks_passed: r.checks_passed,
                task_success: r.task_success,
                duration_ms: r.duration_ms,
                metrics: sample_metrics_to_map(&r.metrics),
            })
            .collect();
        let comparison = compare_evaluations(baseline_variant, candidate_variant, &samples, policy);
        let now = now_millis();
        let experiment_status = match comparison.decision {
            PromotionDecision::RequireMoreSamples => "running",
            _ => "evaluated",
        };
        self.storage.update_evolution_experiment_status(
            experiment.id.as_str(),
            experiment_status,
            experiment.started_at.or(Some(now)),
            if experiment_status == "running" { None } else { Some(now) },
            now,
        )?;
        let proposal_status = match comparison.decision {
            PromotionDecision::Promote | PromotionDecision::PromoteLimitedScope => "eligible",
            PromotionDecision::RequireHumanReview => "awaiting_approval",
            PromotionDecision::RequireMoreSamples => "experimenting",
            PromotionDecision::Reject => "rejected",
            PromotionDecision::Inconclusive => "inconclusive",
        };
        self.storage
            .set_evolution_proposal_status(experiment.proposal_id.as_str(), proposal_status, now)?;
        Ok(comparison)
    }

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

    pub fn list_active_revisions(&self) -> Result<Vec<ActiveRevisionPointer>, ForgeError> {
        Ok(self.storage.list_active_revisions()?)
    }

    pub fn list_promotions(&self, limit: usize) -> Result<Vec<PromotionRecord>, ForgeError> {
        Ok(self.storage.list_promotions(limit)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Arc<Storage>, AgentRegistry, EvolutionService) {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let registry = AgentRegistry::new(storage.clone());
        registry.ensure_builtins().unwrap();
        let service = EvolutionService::new(storage.clone());
        (storage, registry, service)
    }

    #[test]
    fn agent_candidate_stays_inactive_until_promotion_and_rolls_back() {
        let (_storage, registry, service) = setup();
        let before = registry.active_revision("builtin:general").unwrap();
        let proposal = service
            .create_agent_candidate(
                None,
                "builtin:general",
                "add review skill to reduce missed checks",
                &json!({"kind": "enable_skill", "skill": "review-changes"}),
            )
            .unwrap();
        assert_eq!(proposal.baseline_revision, Some(before.revision));
        let candidate_rev = proposal.candidate_revision.unwrap();
        assert_eq!(candidate_rev, before.revision + 1);
        // candidate revision exists but active revision is unchanged
        let candidate = registry.revision("builtin:general", candidate_rev).unwrap();
        assert!(candidate.skills.required.contains(&"review-changes".to_string()));
        assert_eq!(candidate.source, "evolution-candidate");
        assert_eq!(candidate.parent_revision, Some(before.revision));
        assert_eq!(registry.active_revision("builtin:general").unwrap().revision, before.revision);

        let experiment = service
            .create_experiment(proposal.id.as_str(), json!({"paired": true}))
            .unwrap();
        assert_eq!(experiment.status, "planned");
        for (variant, passed, duration) in [("baseline", true, 1000u64), ("candidate", true, 800)] {
            service
                .record_sample(
                    experiment.id.as_str(),
                    "fixture-a",
                    variant,
                    0,
                    true,
                    passed,
                    passed,
                    duration,
                    json!({"model_requests": 4}),
                    None,
                    None,
                )
                .unwrap();
        }
        let policy = PromotionPolicy {
            min_paired_samples: 1,
            requires_approval: false,
            ..Default::default()
        };
        let comparison = service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        assert_eq!(comparison.decision, PromotionDecision::Promote);
        assert_eq!(service.get_proposal(proposal.id.as_str()).unwrap().status, "eligible");

        let (promotion, pointer) = service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(promotion.decision, "promoted");
        assert_eq!(pointer.active_revision, candidate_rev);
        assert_eq!(registry.active_revision("builtin:general").unwrap().revision, candidate_rev);
        assert_eq!(service.get_proposal(proposal.id.as_str()).unwrap().status, "promoted");

        let (rollback, pointer2) = service
            .rollback("agent", "builtin:general", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert_eq!(rollback.decision, "rolled_back");
        assert_eq!(pointer2.active_revision, before.revision);
        assert_eq!(registry.active_revision("builtin:general").unwrap().revision, before.revision);
        assert_eq!(service.list_promotions(10).unwrap().len(), 2);
        assert_eq!(service.list_active_revisions().unwrap().len(), 1);
    }

    #[test]
    fn experiment_with_regression_is_rejected_and_unapproved_needs_approval() {
        let (_storage, registry, service) = setup();
        let proposal = service
            .create_agent_candidate(
                None,
                "builtin:general",
                "context budget tweak",
                &json!({"kind": "set_context_policy", "max_initial_tokens": 8000}),
            )
            .unwrap();
        let experiment = service
            .create_experiment(proposal.id.as_str(), json!({}))
            .unwrap();
        service
            .record_sample(experiment.id.as_str(), "f1", "baseline", 0, true, true, true, 1000, json!({}), None, None)
            .unwrap();
        service
            .record_sample(experiment.id.as_str(), "f1", "candidate", 0, true, false, false, 500, json!({}), None, None)
            .unwrap();
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        let comparison = service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        assert_eq!(comparison.decision, PromotionDecision::Reject);
        assert_eq!(service.get_proposal(proposal.id.as_str()).unwrap().status, "rejected");
        assert!(service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .is_err());

        // candidate that needs approval cannot be promoted without approved_by
        let proposal2 = service
            .create_agent_candidate(
                None,
                "builtin:general",
                "skill disable",
                &json!({"kind": "disable_skill", "skill": "implement-feature"}),
            )
            .unwrap();
        let experiment2 = service.create_experiment(proposal2.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
            service
                .record_sample(experiment2.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None)
                .unwrap();
        }
        let approval_policy = PromotionPolicy { min_paired_samples: 1, requires_approval: true, ..Default::default() };
        let comparison2 = service
            .compare_experiment(experiment2.id.as_str(), "baseline", "candidate", &approval_policy)
            .unwrap();
        assert_eq!(comparison2.decision, PromotionDecision::RequireHumanReview);
        assert_eq!(service.get_proposal(proposal2.id.as_str()).unwrap().status, "awaiting_approval");
        assert!(service
            .promote(proposal2.id.as_str(), None, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .is_err());
        let (_, pointer) = service
            .promote(proposal2.id.as_str(), Some("reviewer"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert!(pointer.active_revision > 1);
        assert_eq!(registry.get_exact("builtin:general").unwrap().active_revision, pointer.active_revision);
    }

    #[test]
    fn team_candidate_and_promotion_rollback_work() {
        let (_storage, _registry, service) = setup();
        let teams = TeamService::new(service.storage().clone());
        let members = vec![TeamMemberDefinition {
            agent_id: AgentId::from("builtin:general"),
            revision: None,
            responsibility: None,
            required: true,
        }];
        teams
            .create_inline("evo-team", "Evolution Team", None, members, Some(CoordinationMode::Adaptive))
            .unwrap();
        let proposal = service
            .create_team_candidate(
                None,
                "evo-team",
                "increase active agents",
                &json!({"kind": "set_max_concurrency", "max_active_agents": 6}),
            )
            .unwrap();
        let experiment = service.create_experiment(proposal.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 600)] {
            service
                .record_sample(experiment.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None)
                .unwrap();
        }
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        assert_eq!(teams.active_revision("evo-team").unwrap().revision, 1);
        let (_, pointer) = service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(pointer.active_revision, 2);
        assert_eq!(teams.active_revision("evo-team").unwrap().membership_policy.max_active_agents, 6);
        service
            .rollback("team", "evo-team", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert_eq!(teams.active_revision("evo-team").unwrap().membership_policy.max_active_agents, 4);
    }

    #[test]
    fn knowledge_candidate_activates_only_on_promotion_and_rolls_back_to_deprecated() {
        let (_storage, _registry, service) = setup();
        let proposal = service
            .create_knowledge_candidate(
                None,
                "nsh test single file",
                "Use scripts/nsh test <file>; never run the full headless suite (it hangs).",
                json!({"project_id": "sanguo", "scope": "project"}),
                "record verified nsh test constraint to avoid hangs",
            )
            .unwrap();
        let experiment = service.create_experiment(proposal.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 900)] {
            service
                .record_sample(experiment.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None)
                .unwrap();
        }
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        let knowledge = KnowledgeService::new(service.storage().clone());
        assert!(knowledge.list_experiences(None, 10).unwrap().is_empty());
        let (promotion, pointer) = service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(promotion.target_kind, "knowledge");
        let active = knowledge.list_experiences(Some(ExperienceStatus::Active), 10).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, pointer.target_id);
        service
            .rollback("knowledge", &pointer.target_id, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert!(knowledge.list_experiences(Some(ExperienceStatus::Active), 10).unwrap().is_empty());
        assert_eq!(knowledge.list_experiences(Some(ExperienceStatus::Deprecated), 10).unwrap().len(), 1);
    }
}
