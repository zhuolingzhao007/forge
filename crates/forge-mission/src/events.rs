use serde::{Deserialize, Serialize};
use forge_domain::RoleOutputKind;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StageSeed {
    pub id: String,
    pub kind: String,
    pub seq: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GateSeed {
    pub id: String,
    pub stage_id: String,
    pub seq: i64,
    pub kind: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InboxSeed {
    pub id: String,
    pub kind: String,
    pub blocking: bool,
    pub payload: Value,
}

fn default_kind() -> String {
    "feature".to_string()
}
fn default_risk() -> String {
    "low".to_string()
}
fn default_profile() -> String {
    "worker".to_string()
}
fn default_verify() -> u8 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskCard {
    pub id: String,
    pub objective: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub ac_ids: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub read_scope: Vec<String>,
    #[serde(default)]
    pub write_scope: Vec<String>,
    #[serde(default)]
    pub contracts: Value,
    #[serde(default = "default_risk")]
    pub risk: String,
    #[serde(default = "default_verify")]
    pub verify_level: u8,
    #[serde(default = "default_profile")]
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub slot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub output_kind: Option<RoleOutputKind>,
    #[serde(default)]
    pub est: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttemptSeed {
    pub id: String,
    pub task_id: String,
    pub stage_id: String,
    pub role: String,
    pub profile: String,
    pub model: Option<String>,
    pub variant: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlackboardSeed {
    pub id: String,
    pub kind: String,
    pub key: String,
    pub version: i64,
    pub value: Value,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

fn default_proposal_kind() -> String {
    "add_task".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanProposal {
    #[serde(default = "default_proposal_kind")]
    pub kind: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub tasks: Vec<TaskCard>,
    #[serde(default)]
    pub supersede: Vec<String>,
    #[serde(default)]
    pub scope: Option<Vec<String>>,
    #[serde(default)]
    pub depends_on: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TournamentVariantInput {
    pub label: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub strategy: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TournamentVariant {
    pub attempt_id: String,
    pub label: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub strategy: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttackReport {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub target_ac: Option<String>,
    pub outcome: String,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub repro: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttemptVerificationCheck {
    pub id: String,
    /// Human-readable command label, e.g. "cargo check".
    pub command: String,
    pub kind: String,
    pub outcome: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
}

/// Structured result of the pre-merge VerificationEngine run recorded on an attempt.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttemptVerification {
    pub level: String,
    pub passed: bool,
    /// True when no verification commands matched the project and checks were skipped.
    pub skipped: bool,
    pub outcome: String,
    pub duration_ms: u64,
    pub summary: String,
    #[serde(default)]
    pub checks: Vec<AttemptVerificationCheck>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RedteamReport {
    #[serde(default)]
    pub attacks: Vec<AttackReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FindingSeed {
    pub id: String,
    pub source: String,
    pub category: String,
    pub severity: String,
    #[serde(default)]
    pub target: Option<String>,
    pub message: String,
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RegressionTestSeed {
    pub id: String,
    #[serde(default)]
    pub attack_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub repro: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MissionEvent {
    MissionCreated {
        project_id: String,
        title: String,
        objective: String,
        pipeline: String,
        autonomy: u8,
        policy: Value,
        budget: Value,
        stages: Vec<StageSeed>,
    },
    MissionStarted,
    MissionPaused {
        reason: String,
    },
    MissionResumed,
    MissionCancelled {
        reason: Option<String>,
    },
    MissionCompleted,
    MissionFailed {
        reason: String,
    },
    StageStarted {
        stage_id: String,
    },
    StageGating {
        stage_id: String,
    },
    StagePassed {
        stage_id: String,
    },
    StageFailed {
        stage_id: String,
        reason: String,
    },
    GateOpened {
        gate: GateSeed,
    },
    GateFinished {
        gate_id: String,
        status: String,
        result: Option<Value>,
        decided_by: Option<String>,
    },
    GateWaitingHuman {
        gate_id: String,
    },
    GateWaitingReview {
        gate_id: String,
    },
    InboxOpened {
        item: InboxSeed,
    },
    InboxAnswered {
        item_id: String,
        answer: Value,
    },
    TournamentStarted {
        tournament_id: String,
        task_id: String,
        mode: String,
        variants: Vec<TournamentVariant>,
    },
    TournamentJudging {
        tournament_id: String,
    },
    TournamentJudged {
        tournament_id: String,
        ranking: Vec<String>,
        winner_attempt_id: String,
        rationale: Option<String>,
    },
    AttemptSuperseded {
        attempt_id: String,
    },
    FindingOpened {
        finding: FindingSeed,
    },
    RegressionTestAdded {
        test: RegressionTestSeed,
    },
    MissionForked {
        parent_id: String,
        fork_seq: i64,
        variant: String,
        reason: Option<String>,
        at_stage_id: Option<String>,
        budget: Value,
    },
    ForkAdopted {
        child_id: String,
        snapshot: Value,
    },
    TaskAdded {
        plan_version: i64,
        task: TaskCard,
    },
    TaskReady {
        task_id: String,
    },
    TaskStarted {
        task_id: String,
    },
    TaskMerged {
        task_id: String,
    },
    TaskFailed {
        task_id: String,
        reason: String,
    },
    TaskStaled {
        task_id: String,
        reason: String,
    },
    TaskSuperseded {
        task_id: String,
        reason: String,
    },
    AttemptQueued {
        attempt: AttemptSeed,
    },
    AttemptStarted {
        attempt_id: String,
        run_id: Option<String>,
        snap_start: Option<String>,
    },
    AttemptSubmitted {
        attempt_id: String,
        changed_files: Vec<String>,
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        merge_id: Option<String>,
    },
    AttemptAccepted {
        attempt_id: String,
    },
    AttemptRejected {
        attempt_id: String,
        reason: String,
    },
    AttemptAborted {
        attempt_id: String,
        reason: String,
    },
    AttemptVerificationRecorded {
        attempt_id: String,
        verification: AttemptVerification,
    },
    BudgetReserved {
        attempt_id: String,
        tokens: i64,
        cost_usd: f64,
    },
    BudgetSpent {
        attempt_id: String,
        tokens: i64,
        cost_usd: f64,
    },
    BudgetReleased {
        attempt_id: String,
        tokens: i64,
        cost_usd: f64,
    },
    AttemptSteered {
        attempt_id: String,
        message: String,
    },
    MissionMessage {
        text: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        thinking_level: Option<String>,
        #[serde(default)]
        approval_policy: Option<String>,
    },
    MissionReopened {
        #[serde(default)]
        reason: Option<String>,
    },
    MissionFollowUpStarted {
        objective: String,
    },
    MissionFollowUpFailed {
        reason: String,
    },
    PolicyUpdated {
        policy: Value,
    },
    AttemptTakeoverStarted {
        attempt_id: String,
    },
    AttemptTakeoverEnded {
        attempt_id: String,
        summary: Option<String>,
    },
    MissionRolledBack {
        target_stage_id: String,
        reason: Option<String>,
    },
    BbPosted {
        entry: BlackboardSeed,
    },
    BbSuperseded {
        entry_id: String,
        superseded_by: String,
    },
    PlanVersioned {
        version: i64,
    },
    PlanChangeProposed {
        proposal_id: String,
        proposal: PlanProposal,
    },
    PlanChangeApplied {
        proposal_id: String,
        version: i64,
    },
    PlanChangeRejected {
        proposal_id: String,
        feedback: Option<String>,
    },
    TriageRecorded {
        task_id: Option<String>,
        attempt_id: Option<String>,
        category: String,
        confidence: f64,
        action: String,
        signature: String,
        repro: Option<String>,
    },     DirectedMessagePosted { from_slot: Option<String>, to_slot: String, text: String },
}

impl MissionEvent {
    /// Dotted event type persisted in `mission_events.type` (per design contract).
    pub fn event_type(&self) -> &'static str {
        match self {
            MissionEvent::MissionCreated { .. } => "mission.created",
            MissionEvent::MissionStarted => "mission.started",
            MissionEvent::MissionPaused { .. } => "mission.paused",
            MissionEvent::MissionResumed => "mission.resumed",
            MissionEvent::MissionCancelled { .. } => "mission.cancelled",
            MissionEvent::MissionCompleted => "mission.completed",
            MissionEvent::MissionFailed { .. } => "mission.failed",
            MissionEvent::MissionRolledBack { .. } => "mission.rolled_back",
            MissionEvent::AttemptSteered { .. } => "human.steer",
            MissionEvent::MissionMessage { .. } => "mission.message",
            MissionEvent::MissionReopened { .. } => "mission.reopened",
            MissionEvent::MissionFollowUpStarted { .. } => "mission.follow_up",
            MissionEvent::MissionFollowUpFailed { .. } => "mission.follow_up_failed",
            MissionEvent::PolicyUpdated { .. } => "mission.policy_updated",
            MissionEvent::AttemptTakeoverStarted { .. } => "human.takeover_started",
            MissionEvent::AttemptTakeoverEnded { .. } => "human.takeover_ended",
            MissionEvent::StageStarted { .. } => "stage.started",
            MissionEvent::StageGating { .. } => "stage.gating",
            MissionEvent::StagePassed { .. } => "stage.passed",
            MissionEvent::StageFailed { .. } => "stage.failed",
            MissionEvent::GateOpened { .. } => "gate.opened",
            MissionEvent::GateFinished { .. } => "gate.finished",
            MissionEvent::GateWaitingHuman { .. } => "gate.waiting_human",
            MissionEvent::GateWaitingReview { .. } => "gate.waiting_review",
            MissionEvent::InboxOpened { .. } => "inbox.opened",
            MissionEvent::InboxAnswered { .. } => "inbox.answered",
            MissionEvent::TournamentStarted { .. } => "tournament.started",
            MissionEvent::TournamentJudging { .. } => "tournament.judging",
            MissionEvent::TournamentJudged { .. } => "tournament.judged",
            MissionEvent::AttemptSuperseded { .. } => "attempt.superseded",
            MissionEvent::FindingOpened { .. } => "finding.opened",
            MissionEvent::RegressionTestAdded { .. } => "regression.added",
            MissionEvent::MissionForked { .. } => "mission.forked",
            MissionEvent::ForkAdopted { .. } => "mission.fork_adopted",
            MissionEvent::TaskAdded { .. } => "task.added",
            MissionEvent::TaskReady { .. } => "task.ready",
            MissionEvent::TaskStarted { .. } => "task.started",
            MissionEvent::TaskMerged { .. } => "task.merged",
            MissionEvent::TaskFailed { .. } => "task.failed",
            MissionEvent::TaskStaled { .. } => "task.staled",
            MissionEvent::TaskSuperseded { .. } => "task.superseded",
            MissionEvent::AttemptQueued { .. } => "attempt.queued",
            MissionEvent::AttemptStarted { .. } => "attempt.started",
            MissionEvent::AttemptSubmitted { .. } => "attempt.submitted",
            MissionEvent::AttemptAccepted { .. } => "attempt.accepted",
            MissionEvent::AttemptRejected { .. } => "attempt.rejected",
            MissionEvent::AttemptAborted { .. } => "attempt.aborted",
            MissionEvent::AttemptVerificationRecorded { .. } => "attempt.verification",
            MissionEvent::BudgetReserved { .. } => "budget.reserved",
            MissionEvent::BudgetSpent { .. } => "budget.spent",
            MissionEvent::BudgetReleased { .. } => "budget.released",
            MissionEvent::BbPosted { .. } => "bb.posted",
            MissionEvent::BbSuperseded { .. } => "bb.superseded",
            MissionEvent::PlanVersioned { .. } => "plan.versioned",
            MissionEvent::PlanChangeProposed { .. } => "plan.change_proposed",
            MissionEvent::PlanChangeApplied { .. } => "plan.change_applied",
            MissionEvent::PlanChangeRejected { .. } => "plan.change_rejected",
            MissionEvent::TriageRecorded { .. } => "triage.recorded", MissionEvent::DirectedMessagePosted { .. } => "mission.directed_message",
        }
    }
}
