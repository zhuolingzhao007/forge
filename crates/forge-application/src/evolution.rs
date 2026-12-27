//! Forge Evolution service (Slice B): observations → opportunities → candidates
//! → experiments → promotion/rollback, reusing existing Agent/Team revision rows
//! and the independent evaluation comparison/promotion gate.

use crate::agents::{compute_agent_revision_hash, AgentRegistry};
use crate::teams::{compute_team_revision_hash, TeamService};
use forge_domain::*;
use forge_evaluation::{
    compare_evaluations, EvaluationComparison, EvaluationSample, PromotionDecision, PromotionPolicy,
};
use forge_knowledge::KnowledgeService;
use forge_store::Storage;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

mod auto;
mod code_patch;
mod desktop_ui;
mod effectiveness;
mod lab_bridge;
mod lifecycle;
mod release;
mod replay;
mod runtime_policy;
mod scope;

pub use auto::REPROPOSE_COOLDOWN_MS;
pub use code_patch::{
    find_forge_repo_root, is_security_sensitive_path, parse_code_patch, sandbox_code_build_spec,
    validate_code_patch_spec, validate_patch_path, DesktopAgentReplaySubject, DesktopContractSubject,
    CodePatchFile, CodePatchSpec, FileDiffSummary, CODE_PATCH_KIND, CODE_PATCH_TARGET_ID,
};
pub use desktop_ui::{
    apply_bundle_desktop_ui, apply_bundle_desktop_ui_in, desktop_ui_active_marker,
    desktop_ui_bundle_dir, rollback_bundle_desktop_ui, DESKTOP_UI_APP_REL,
};
pub use lifecycle::KnowledgeScopeOverride;
pub use replay::{
    replay_promotion_decision, variant_spec_for_proposal, workflow_policy_from_config,
    ExperimentVariantSpec, WorkflowPolicy,
};
pub use scope::{
    project_bindable, project_bindable_str, proposal_project_id, resolve_scope_target,
    PROJECT_SCOPE_KIND,
};

#[derive(Clone)]
pub struct EvolutionService {
    storage: Arc<Storage>,
    data_dir: PathBuf,
}

fn parse_target_kind(raw: &str) -> Result<EvolutionTargetKind, ForgeError> {
    EvolutionTargetKind::parse(raw)
        .ok_or_else(|| ForgeError::InvalidInput(format!("invalid evolution target kind: {raw}")))
}

fn apply_agent_mutation(revision: &mut AgentRevision, mutation: &Value) -> Result<(), ForgeError> {
    let kind = mutation
        .get("kind")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            ForgeError::InvalidInput("agent mutation requires a string `kind`".into())
        })?;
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
            if let Some(v) = mutation
                .get("max_knowledge_tokens")
                .and_then(|v| v.as_u64())
            {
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
                .ok_or_else(|| {
                    ForgeError::InvalidInput("set_instructions requires `instructions`".into())
                })?;
            revision.instructions = text.to_string();
        }
        "set_tools" => {
            if let Some(arr) = mutation.get("required").and_then(|v| v.as_array()) {
                revision.tools.required = arr
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    })
                    .collect();
            }
            if let Some(arr) = mutation.get("optional").and_then(|v| v.as_array()) {
                revision.tools.optional = arr
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    })
                    .collect();
            }
            if mutation.get("required").is_none() && mutation.get("optional").is_none() {
                return Err(ForgeError::InvalidInput(
                    "set_tools requires `required` and/or `optional` tool name arrays".into(),
                ));
            }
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

fn config_kind_supported(kind: EvolutionTargetKind) -> bool {
    matches!(
        kind,
        EvolutionTargetKind::Workflow
            | EvolutionTargetKind::Tool
            | EvolutionTargetKind::Provider
            | EvolutionTargetKind::ContextPolicy
            | EvolutionTargetKind::RuntimeComponent
    )
}

impl EvolutionService {
    pub fn new(storage: Arc<Storage>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            storage,
            data_dir: data_dir.into(),
        }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    /// Refresh opportunities from stored observations. Historical runs that
    /// finished without observation collection (older versions / desktop paths)
    /// are backfilled first so the Evolution Center is not empty on first scan.
    pub fn scan_opportunities(&self) -> Result<Vec<ImprovementOpportunity>, ForgeError> {
        let observations = crate::observations::ObservationService::new(self.storage.clone());
        if let Ok(runs) = self.storage.list_runs(None, 500) {
            for run in runs {
                if !matches!(
                    run.status,
                    RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled
                ) {
                    continue;
                }
                let existing = self
                    .storage
                    .list_observations(Some(run.id.as_str()), None, 1)?;
                if existing.is_empty() {
                    let _ = observations.collect_run(run.id.as_str());
                }
            }
        }
        self.aggregate_opportunities()
    }

    /// Aggregate already-collected observations into opportunities without
    /// re-analyzing historical runs (used on run completion).
    pub fn aggregate_opportunities(&self) -> Result<Vec<ImprovementOpportunity>, ForgeError> {
        Ok(self.storage.aggregate_opportunities()?)
    }

    pub fn list_opportunities(
        &self,
        limit: usize,
    ) -> Result<Vec<ImprovementOpportunity>, ForgeError> {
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
    fn insert_knowledge_proposal(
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

    pub fn active_config(
        &self,
        target_kind: &str,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<Option<Value>, ForgeError> {
        let kind = parse_target_kind(target_kind)?;
        let Some(pointer) =
            self.storage
                .get_active_revision(kind.as_str(), target_id, scope_kind, scope_id)?
        else {
            return Ok(None);
        };
        if pointer.active_revision == 0 {
            return Ok(None);
        }
        release::read_config_revision(
            &self.data_dir,
            kind.as_str(),
            target_id,
            pointer.active_revision,
        )
    }

    /// Effective context budget for prompt assembly, read from the promoted
    /// `context_policy/global` config revision; falls back to `default`.
    pub fn context_budget(&self, default: usize) -> usize {
        self.context_budget_for_project(None, default)
    }

    /// Project-scoped `context_policy` override first, global policy second,
    /// `default` last. Never widens beyond 1500..=32000 tokens.
    pub fn context_budget_for_project(&self, project_id: Option<&str>, default: usize) -> usize {
        if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(Some(cfg)) = self.active_config(
                EvolutionTargetKind::ContextPolicy.as_str(),
                "global",
                PROJECT_SCOPE_KIND,
                pid,
            ) {
                if let Some(tokens) = cfg.get("max_total_tokens").and_then(|v| v.as_u64()) {
                    return (tokens as usize).clamp(1_500, 32_000);
                }
            }
        }
        self.active_config(
            EvolutionTargetKind::ContextPolicy.as_str(),
            "global",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .ok()
        .flatten()
        .and_then(|cfg| cfg.get("max_total_tokens").and_then(|v| v.as_u64()))
        .map(|v| (v as usize).clamp(1_500, 32_000))
        .unwrap_or(default)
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
        // Reopen opportunities that were marked `accepted` for this rejected
        // proposal so they can surface / be re-drafted after cooldown.
        let mut opp_ids: Vec<String> = proposal
            .opportunity_id
            .as_ref()
            .map(|id| vec![id.as_str().to_string()])
            .unwrap_or_default();
        for key in ["opportunities"] {
            if let Some(arr) = proposal.proposed_change.get(key).and_then(|v| v.as_array()) {
                opp_ids.extend(arr.iter().filter_map(|v| v.as_str().map(str::to_string)));
            }
        }
        if let Some(arr) = proposal
            .proposed_change
            .get("scope")
            .and_then(|s| s.get("opportunities"))
            .and_then(|v| v.as_array())
        {
            opp_ids.extend(arr.iter().filter_map(|v| v.as_str().map(str::to_string)));
        }
        for id in opp_ids {
            let _ = self
                .storage
                .set_opportunity_status(&id, OpportunityStatus::Open, now);
        }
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
                    proposal
                        .baseline_revision
                        .map(|r| r.to_string())
                        .unwrap_or_else(|| "-".into())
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
            self.storage.set_evolution_proposal_status(
                proposal.id.as_str(),
                "experimenting",
                now,
            )?;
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
        Ok(self
            .storage
            .list_evolution_experiments(proposal_id, limit)?)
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
            return Err(ForgeError::InvalidInput(
                "fixture_id and variant_id are required".into(),
            ));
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

    pub fn list_samples(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionSampleRecord>, ForgeError> {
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
        let records = self
            .storage
            .list_evolution_samples(experiment.id.as_str())?;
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
        self.persist_experiment_decision(experiment_id, comparison.decision.clone())?;
        Ok(comparison)
    }

    /// Persists an experiment's comparison decision to experiment status and
    /// proposal status using the standard status mapping (shared by manual
    /// `compare_experiment` and replay-driven evaluations).
    pub fn persist_experiment_decision(
        &self,
        experiment_id: &str,
        decision: PromotionDecision,
    ) -> Result<(), ForgeError> {
        let experiment = self.get_experiment(experiment_id)?;
        let now = now_millis();
        let experiment_status = match decision {
            PromotionDecision::RequireMoreSamples => "running",
            _ => "evaluated",
        };
        self.storage.update_evolution_experiment_status(
            experiment.id.as_str(),
            experiment_status,
            experiment.started_at.or(Some(now)),
            if experiment_status == "running" {
                None
            } else {
                Some(now)
            },
            now,
        )?;
        let proposal_status = match decision {
            PromotionDecision::Promote | PromotionDecision::PromoteLimitedScope => "eligible",
            PromotionDecision::RequireHumanReview => "awaiting_approval",
            PromotionDecision::RequireMoreSamples => "experimenting",
            PromotionDecision::Reject => "rejected",
            PromotionDecision::Inconclusive => "inconclusive",
        };
        self.storage.set_evolution_proposal_status(
            experiment.proposal_id.as_str(),
            proposal_status,
            now,
        )?;
        Ok(())
    }

    pub fn list_active_revisions(&self) -> Result<Vec<ActiveRevisionPointer>, ForgeError> {
        Ok(self.storage.list_active_revisions()?)
    }

    pub fn list_promotions(&self, limit: usize) -> Result<Vec<PromotionRecord>, ForgeError> {
        Ok(self.storage.list_promotions(limit)?)
    }
}

#[cfg(test)]
#[path = "evolution/scope_tests.rs"]
mod scope_tests;
#[cfg(test)]
#[path = "evolution_tests.rs"]
mod tests;
