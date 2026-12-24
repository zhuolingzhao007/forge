//! Versioned evolution objects: opportunities, proposals, experiments, samples,
//! active revision pointers and promotions.

use crate::fabric::ContentId;
use crate::ids::{EvolutionProposalId, ExperimentId, OpportunityId, PromotionId};
use crate::observations::ObservationKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpportunityStatus {
    Open,
    Accepted,
    Dismissed,
    Promoted,
}

impl OpportunityStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Accepted => "accepted",
            Self::Dismissed => "dismissed",
            Self::Promoted => "promoted",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "open" => Self::Open,
            "accepted" => Self::Accepted,
            "dismissed" => Self::Dismissed,
            "promoted" => Self::Promoted,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImprovementOpportunity {
    pub id: OpportunityId,
    pub key: String,
    pub category: String,
    pub observation_kind: String,
    pub fingerprint: ContentId,
    pub occurrence_count: u32,
    pub distinct_runs: u32,
    pub confidence: f32,
    #[serde(default)]
    pub estimated_benefit: Value,
    pub status: OpportunityStatus,
    pub revision: u64,
    pub created_at: i64,
    pub updated_at: i64,
    /// Project scope of this opportunity; empty string means global/unassigned.
    #[serde(default)]
    pub project_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvolutionTargetKind {
    Knowledge,
    Skill,
    Agent,
    Team,
    Tool,
    Provider,
    Workflow,
    ContextPolicy,
    RuntimeComponent,
    Playbook,
}

impl EvolutionTargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Knowledge => "knowledge",
            Self::Skill => "skill",
            Self::Agent => "agent",
            Self::Team => "team",
            Self::Tool => "tool",
            Self::Provider => "provider",
            Self::Workflow => "workflow",
            Self::ContextPolicy => "context_policy",
            Self::RuntimeComponent => "runtime_component",
            Self::Playbook => "playbook",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(
            match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
                "knowledge" => Self::Knowledge,
                "skill" => Self::Skill,
                "agent" => Self::Agent,
                "team" => Self::Team,
                "tool" => Self::Tool,
                "provider" => Self::Provider,
                "workflow" => Self::Workflow,
                "context_policy" => Self::ContextPolicy,
                "runtime_component" => Self::RuntimeComponent,
                "playbook" => Self::Playbook,
                _ => return None,
            },
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvolutionProposal {
    pub id: EvolutionProposalId,
    #[serde(default)]
    pub opportunity_id: Option<OpportunityId>,
    pub target_kind: EvolutionTargetKind,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub baseline_revision: Option<u64>,
    #[serde(default)]
    pub candidate_revision: Option<u64>,
    pub hypothesis: String,
    #[serde(default)]
    pub proposed_change: Value,
    #[serde(default = "default_risk")]
    pub risk: String,
    pub status: String,
    pub revision: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_risk() -> String {
    "low".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvolutionExperiment {
    pub id: ExperimentId,
    pub proposal_id: EvolutionProposalId,
    #[serde(default)]
    pub specification: Value,
    #[serde(default)]
    pub baseline_fingerprint: String,
    #[serde(default)]
    pub evaluator_fingerprint: String,
    pub status: String,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub finished_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvolutionSampleRecord {
    pub id: String,
    pub experiment_id: ExperimentId,
    pub fixture_id: String,
    pub variant_id: String,
    pub repetition: u32,
    pub execution_success: bool,
    pub checks_passed: bool,
    pub task_success: bool,
    pub duration_ms: u64,
    #[serde(default)]
    pub metrics: Value,
    #[serde(default)]
    pub environment_fingerprint: String,
    #[serde(default)]
    pub runtime_fingerprint: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActiveRevisionPointer {
    pub target_kind: String,
    pub target_id: String,
    pub scope_kind: String,
    pub scope_id: String,
    pub active_revision: u64,
    #[serde(default)]
    pub previous_revision: Option<u64>,
    pub generation: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PromotionRecord {
    pub id: PromotionId,
    pub target_kind: String,
    pub target_id: String,
    #[serde(default)]
    pub old_revision: Option<u64>,
    #[serde(default)]
    pub new_revision: Option<u64>,
    pub decision: String,
    #[serde(default)]
    pub approved_by: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub rolled_back_at: Option<i64>,
    /// Reason recorded when a proposal is promoted without experiment evidence.
    #[serde(default)]
    pub override_reason: Option<String>,
    /// Snapshot of the evaluation evidence backing this promotion (experiment,
    /// samples, decision, linked observation kind) or `{"override": true}`.
    #[serde(default)]
    pub evidence_json: Value,
}

/// Default action scope for active revision pointers when no project/team scope
/// is supplied.
pub const GLOBAL_SCOPE_KIND: &str = "global";
pub const GLOBAL_SCOPE_ID: &str = "*";

/// Map an observation kind to an opportunity category used for ranking and
/// target resolution.
pub fn opportunity_category(kind: ObservationKind) -> &'static str {
    use ObservationKind::*;
    match kind {
        RepeatedFileRead | ExcessiveContext | ContextOverflow | ExcessiveModelRequests => "context",
        RepeatedCommand | RepeatedProbe | MissingTool | MissingCapability => "tool",
        RepeatedDiagnostic | FailedCorrection | Regression => "diagnostic",
        ResourceWait | BuildContention => "resource",
        DuplicateImplementation | ContractMismatch => "contract",
        UserCorrection | UserRejectedChange => "user",
        SuccessfulStrategy | SuccessfulCorrection => "strategy",
        MissingKnowledge => "knowledge",
        UnnecessaryAgent | LongCriticalPath => "team",
    }
}

/// Heuristic default evolution target for an observation kind (the target
/// resolver in the doc: deterministic problems should move toward code/tools,
/// semantic gaps toward knowledge/skills).
pub fn default_target_for_kind(kind: ObservationKind) -> EvolutionTargetKind {
    use ObservationKind::*;
    match kind {
        RepeatedFileRead | ExcessiveContext | ExcessiveModelRequests | ContextOverflow => {
            EvolutionTargetKind::ContextPolicy
        }
        RepeatedCommand | RepeatedProbe | MissingTool | MissingCapability => {
            EvolutionTargetKind::Tool
        }
        RepeatedDiagnostic | FailedCorrection | Regression => EvolutionTargetKind::Knowledge,
        ResourceWait | BuildContention => EvolutionTargetKind::RuntimeComponent,
        DuplicateImplementation | ContractMismatch => EvolutionTargetKind::Team,
        MissingKnowledge => EvolutionTargetKind::Knowledge,
        UnnecessaryAgent | LongCriticalPath => EvolutionTargetKind::Team,
        SuccessfulStrategy | SuccessfulCorrection | UserCorrection | UserRejectedChange => {
            EvolutionTargetKind::Skill
        }
    }
}

/// Thresholds for the autonomous evolution cycle (`scan → propose`). The
/// cycle never promotes anything by itself: generated proposals stop at
/// `awaiting_approval` and require an explicit human approval.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoEvolutionPolicy {
    /// Minimum aggregated confidence for an opportunity group to become a proposal.
    pub min_confidence: f32,
    /// Minimum total occurrence count for an opportunity group.
    pub min_occurrences: u32,
    /// Upper bound on proposals created by one cycle.
    pub max_proposals: usize,
}

impl Default for AutoEvolutionPolicy {
    fn default() -> Self {
        // `forge-store` scores confidence as `0.4 + 0.12*ru_ns + 0.03*severity`,
        // so two medium-severity hits in one run land at 0.58: 0.55 lets repeated
        // waste become a proposal while a single hit stays below the bar.
        Self {
            min_confidence: 0.55,
            min_occurrences: 2,
            max_proposals: 4,
        }
    }
}

/// Outcome of one autonomous `scan → propose` cycle. The generated proposals
/// carry an `auto_key` in `proposed_change` so repeated cycles never duplicate
/// the same lesson.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AutoEvolutionReport {
    pub scanned_opportunities: usize,
    pub open_opportunities: usize,
    pub created_proposals: Vec<EvolutionProposal>,
    pub skipped_kinds: Vec<String>,
    #[serde(default)]
    pub skip_reasons: Vec<ProposalSkipReason>,
}

/// Why a candidate `observation_kind` group was not turned into a proposal in
/// this cycle (`active_proposal` | `cooldown` | `below_threshold`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposalSkipReason {
    pub kind: String,
    pub reason: String,
    pub detail: String,
}

impl AutoEvolutionReport {
    pub fn created_count(&self) -> usize {
        self.created_proposals.len()
    }
}

/// An aggregated opportunity group offered to a proposal planner (deterministic
/// rules or an LLM drafter). `suggested_target_kind` is the deterministic
/// default; a planned draft may choose a different supported target.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposalDraftInput {
    pub observation_kind: String,
    pub category: String,
    pub occurrences: u32,
    pub distinct_runs: u32,
    pub confidence: f32,
    pub suggested_target_kind: String,
    #[serde(default)]
    pub evidence: Vec<Value>,
    /// Project scope of the source opportunity group ("" = global/unassigned).
    #[serde(default)]
    pub project_id: String,
}

/// A proposal draft. The LLM planner emits these; deterministic rules produce
/// the same shape. `observation_kind` binds the draft to an opportunity group.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposalDraft {
    pub observation_kind: String,
    #[serde(default)]
    pub target_kind: Option<String>,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub rule: String,
    #[serde(default)]
    pub hypothesis: String,
    #[serde(default)]
    pub skill_id: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub mutation: Option<Value>,
    #[serde(default)]
    pub config: Option<Value>,
    #[serde(default)]
    pub risk: Option<String>,
    /// `rule` (deterministic) or `llm`; recorded on the proposal for auditability.
    #[serde(default)]
    pub generated_by: Option<String>,
}

/// Before/after effect of a promotion measured against stored observations and
/// runs, plus usage stats for knowledge targets.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvolutionEffectivenessRow {
    pub target_kind: String,
    pub target_id: String,
    pub title: String,
    pub observation_kind: String,
    pub promoted_at: i64,
    #[serde(default)]
    pub rolled_back_at: Option<i64>,
    pub occurrences_before: u32,
    pub occurrences_after: u32,
    pub runs_before: u32,
    pub runs_after: u32,
    pub rate_before: f32,
    pub rate_after: f32,
    /// Percent change in occurrences per run (negative = improvement).
    #[serde(default)]
    pub change_pct: Option<f32>,
    /// `improved` | `neutral` | `regressed` | `no_data`.
    pub verdict: String,
    pub applied_count: u32,
    #[serde(default)]
    pub confidence: Option<f32>,
    #[serde(default)]
    pub status: Option<String>,
    pub rollback_recommended: bool,
    /// Runs after promotion (in window) where the promoted target actually
    /// reached the model context (memory `evolution.applied` or skill in
    /// `context.manifest`). Populated for knowledge/skill targets.
    #[serde(default)]
    pub applied_runs_after: u32,
    #[serde(default)]
    pub applied_occurrences_after: u32,
    #[serde(default)]
    pub applied_rate_after: Option<f32>,
}
