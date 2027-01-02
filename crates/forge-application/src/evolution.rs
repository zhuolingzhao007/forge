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

mod candidates;
mod experiments;

#[derive(Clone)]
pub struct EvolutionService {
    storage: Arc<Storage>,
    data_dir: PathBuf,
}

pub(crate) fn parse_target_kind(raw: &str) -> Result<EvolutionTargetKind, ForgeError> {
    EvolutionTargetKind::parse(raw)
        .ok_or_else(|| ForgeError::InvalidInput(format!("invalid evolution target kind: {raw}")))
}

pub(crate) fn apply_agent_mutation(revision: &mut AgentRevision, mutation: &Value) -> Result<(), ForgeError> {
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

pub(crate) fn config_kind_supported(kind: EvolutionTargetKind) -> bool {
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
