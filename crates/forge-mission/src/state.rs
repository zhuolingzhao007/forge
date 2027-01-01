use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::{MissionEvent, TaskCard};

mod attempts;
mod gates;
mod mission;
mod planning;

pub const STATUS_DRAFT: &str = "draft";
pub const STATUS_RUNNING: &str = "running";
pub const STATUS_PAUSED: &str = "paused";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_CANCELLED: &str = "cancelled";

/// What a running mission needs from the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    Approval,
    Failure,
}

/// Inbox kinds that report failed work; the user retries, skips or stops.
pub fn is_failure_inbox(kind: &str) -> bool {
    matches!(kind, "triage" | "env" | "replan" | "planner_error")
}

pub fn is_terminal(status: &str) -> bool {
    matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StageState {
    pub id: String,
    pub kind: String,
    pub seq: i64,
    pub status: String,
    pub iteration: i64,
    pub checkpoint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskState {
    pub id: String,
    pub plan_version: i64,
    pub card: TaskCard,
    pub status: String,
    pub risk: String,
    pub verify_level: i64,
    pub attempts: i64,
    pub branch: Option<String>,
    pub est: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttemptState {
    pub id: String,
    pub task_id: Option<String>,
    pub stage_id: Option<String>,
    pub role: String,
    pub profile: String,
    pub model: Option<String>,
    pub variant: Option<String>,
    pub status: String,
    pub run_id: Option<String>,
    pub snap_start: Option<String>,
    pub snap_end: Option<String>,
    pub tokens: i64,
    pub cost: f64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    #[serde(default)]
    pub reserved_tokens: i64,
    #[serde(default)]
    pub reserved_cost_usd: f64,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_id: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub steered: Vec<String>,
    #[serde(default)]
    pub takeover_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<super::events::AttemptVerification>,
}

impl AttemptState {
    pub fn pending_merge(&self) -> bool {
        self.status == "submitted" && self.merge_id.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetLedger {
    pub reserved_tokens: i64,
    pub spent_tokens: i64,
    pub reserved_cost_usd: f64,
    pub spent_cost_usd: f64,
    pub max_tokens: Option<i64>,
    pub max_cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GateState {
    pub id: String,
    pub stage_id: String,
    pub seq: i64,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub attempt: i64,
    pub result: Value,
    pub decided_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboxState {
    pub id: String,
    pub kind: String,
    pub blocking: bool,
    pub payload: Value,
    pub status: String,
    pub answer: Option<Value>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TournamentState {
    pub id: String,
    pub task_id: String,
    pub mode: String,
    pub variants: Vec<crate::events::TournamentVariant>,
    pub status: String,
    #[serde(default)]
    pub ranking: Vec<String>,
    #[serde(default)]
    pub winner_attempt_id: Option<String>,
    #[serde(default)]
    pub rationale: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FindingState {
    pub id: String,
    pub source: String,
    pub category: String,
    pub severity: String,
    #[serde(default)]
    pub target: Option<String>,
    pub message: String,
    #[serde(default)]
    pub evidence: Option<String>,
    pub status: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RegressionTestState {
    pub id: String,
    #[serde(default)]
    pub attack_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub repro: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MessageState {
    pub role: String,
    pub text: String,
    pub ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MissionState {
    pub id: String,
    pub project_id: String,
    pub parent_id: Option<String>,
    pub fork_seq: Option<i64>,
    pub title: String,
    pub objective: String,
    pub pipeline: String,
    pub autonomy: u8,
    pub status: String,
    pub pause_reason: Option<String>,
    pub priority: i64,
    pub policy: Value,
    pub budget: Value,
    pub playbook_id: Option<String>,
    pub trigger_id: Option<String>,
    pub stages: Vec<StageState>,
    pub tasks: Vec<TaskState>,
    pub attempts: Vec<AttemptState>,
    pub gates: Vec<GateState>,
    pub inbox: Vec<InboxState>,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    pub last_seq: i64,
    #[serde(default)]
    pub event_count: i64,
    #[serde(default)]
    pub budget_ledger: BudgetLedger,
    #[serde(default)]
    pub blackboard: Vec<BlackboardEntry>,
    #[serde(default)]
    pub plan_version: i64,
    #[serde(default)]
    pub plan_proposals: Vec<PlanProposalState>,
    #[serde(default)]
    pub triage: Vec<TriageRecord>,
    #[serde(default)]
    pub messages: Vec<MessageState>,
    #[serde(default)]
    pub tournaments: Vec<TournamentState>,
    #[serde(default)]
    pub findings: Vec<FindingState>,
    #[serde(default)]
    pub regression_tests: Vec<RegressionTestState>,
    /// Set while an incremental follow-up is waiting for its planner to append new tasks.
    #[serde(default)]
    pub pending_followup: Option<String>,
    #[serde(default)]
    pub has_user_approved_plan: bool,
    #[serde(default)]
    pub fork_variant: Option<String>,
    #[serde(default)]
    pub fork_reason: Option<String>,
    #[serde(default)] pub directed_notes: Vec<crate::org_message::DirectedNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlackboardEntry {
    pub id: String,
    pub kind: String,
    pub key: String,
    pub version: i64,
    pub status: String,
    pub value: Value,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub ts: i64,
    #[serde(default)]
    pub superseded_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanProposalState {
    pub id: String,
    pub proposal: crate::events::PlanProposal,
    pub status: String,
    pub created_at: i64,
    #[serde(default)]
    pub feedback: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TriageRecord {
    pub id: String,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
    pub category: String,
    pub confidence: f64,
    pub action: String,
    pub signature: String,
    pub repro: Option<String>,
    pub created_at: i64,
}

impl MissionState {
    pub(crate) fn require_no_pending_merge(&self) -> Result<(), String> {
        if let Some(attempt) = self.attempts.iter().find(|a| a.pending_merge()) {
            return Err(format!(
                "finish or cancel the pending workspace merge for {} before replacing mission state",
                attempt.id
            ));
        }
        Ok(())
    }

    pub(crate) fn require_forkable(&self) -> Result<(), String> {
        self.require_no_pending_merge()?;
        // The worker, its lease and the slot belong exclusively to this Mission.
        if let Some(attempt) = self.attempts.iter().find(|attempt| {
            matches!(
                attempt.status.as_str(),
                "running" | "takeover" | "submitted"
            )
        }) {
            return Err(format!(
                "任务 {} 的执行步骤 {} 尚未结束，请暂停任务或等执行结束后再分叉或采纳",
                self.id, attempt.id
            ));
        }
        Ok(())
    }

    pub fn attention(&self) -> Option<Attention> {
        if self.status != STATUS_RUNNING {
            return None;
        }
        let mut open = self
            .inbox
            .iter()
            .filter(|i| i.blocking && i.status == "open")
            .peekable();
        if open.peek().is_some() {
            return Some(if open.any(|i| is_failure_inbox(&i.kind)) {
                Attention::Failure
            } else {
                Attention::Approval
            });
        }
        let stranded = self.tasks.iter().any(|t| t.status == "failed")
            && !self.attempts.iter().any(|a| {
                matches!(
                    a.status.as_str(),
                    "queued" | "running" | "takeover" | "submitted"
                )
            });
        stranded.then_some(Attention::Failure)
    }

    /// Skipping a failed task must leave other work behind and nothing waiting on it,
    /// otherwise the stage could never finish.
    pub fn can_skip(&self, task_id: &str) -> bool {
        let live = |status: &str| !matches!(status, "stale" | "superseded");
        let mut others = self
            .tasks
            .iter()
            .filter(|t| t.id != task_id && live(&t.status))
            .peekable();
        self.tasks
            .iter()
            .any(|t| t.id == task_id && t.status == "failed")
            && others.peek().is_some()
            && others
                .all(|t| t.status == "merged" || t.card.depends_on.iter().all(|d| d != task_id))
    }

    pub fn blocking_inbox(&self) -> usize {
        self.inbox
            .iter()
            .filter(|i| i.blocking && i.status == "open")
            .count()
    }

    pub fn active_stage(&self) -> Option<&StageState> {
        self.stages
            .iter()
            .find(|s| s.status == "running" || s.status == "gating")
    }

    pub fn active_blackboard(&self, key: &str) -> Option<&BlackboardEntry> {
        self.blackboard
            .iter()
            .find(|e| e.key == key && e.status == "active")
    }
}

/// Pure event reducer: replays events into a deterministic mission state.
pub fn reduce(state: &mut MissionState, event: &MissionEvent, seq: i64, ts: i64) {
    state.last_seq = seq;
    state.event_count += 1;
    state.updated_at = ts;
    match event {
        MissionEvent::MissionCreated { .. }
        | MissionEvent::MissionStarted
        | MissionEvent::MissionPaused { .. }
        | MissionEvent::MissionResumed
        | MissionEvent::MissionMessage { .. }
        | MissionEvent::MissionFollowUpStarted { .. }
        | MissionEvent::MissionReopened { .. }
        | MissionEvent::PolicyUpdated { .. }
        | MissionEvent::MissionFollowUpFailed { .. }
        | MissionEvent::MissionCancelled { .. }
        | MissionEvent::MissionCompleted
        | MissionEvent::MissionRolledBack { .. }
        | MissionEvent::MissionFailed { .. }
        | MissionEvent::StageStarted { .. }
        | MissionEvent::StageGating { .. }
        | MissionEvent::StagePassed { .. }
        | MissionEvent::StageFailed { .. }
        | MissionEvent::MissionForked { .. }
        | MissionEvent::ForkAdopted { .. } => mission::apply(state, event, ts),
        MissionEvent::GateOpened { .. }
        | MissionEvent::GateWaitingHuman { .. }
        | MissionEvent::GateWaitingReview { .. }
        | MissionEvent::GateFinished { .. }
        | MissionEvent::InboxOpened { .. }
        | MissionEvent::InboxAnswered { .. }
        | MissionEvent::BbPosted { .. }
        | MissionEvent::BbSuperseded { .. }
        | MissionEvent::TriageRecorded { .. }
        | MissionEvent::FindingOpened { .. }
        | MissionEvent::RegressionTestAdded { .. } => gates::apply(state, event, ts),
        MissionEvent::AttemptSteered { .. }
        | MissionEvent::AttemptTakeoverStarted { .. }
        | MissionEvent::AttemptTakeoverEnded { .. }
        | MissionEvent::AttemptQueued { .. }
        | MissionEvent::AttemptStarted { .. }
        | MissionEvent::AttemptSubmitted { .. }
        | MissionEvent::AttemptAccepted { .. }
        | MissionEvent::AttemptRejected { .. }
        | MissionEvent::AttemptAborted { .. }
        | MissionEvent::AttemptVerificationRecorded { .. }
        | MissionEvent::AttemptSuperseded { .. }
        | MissionEvent::BudgetReserved { .. }
        | MissionEvent::BudgetSpent { .. }
        | MissionEvent::BudgetReleased { .. }
        | MissionEvent::TournamentStarted { .. }
        | MissionEvent::TournamentJudging { .. }
        | MissionEvent::TournamentJudged { .. } => attempts::apply(state, event, ts),
        MissionEvent::TaskAdded { .. }
        | MissionEvent::TaskReady { .. }
        | MissionEvent::TaskStarted { .. }
        | MissionEvent::TaskMerged { .. }
        | MissionEvent::TaskFailed { .. }
        | MissionEvent::TaskStaled { .. }
        | MissionEvent::TaskSuperseded { .. }
        | MissionEvent::PlanVersioned { .. }
        | MissionEvent::PlanChangeProposed { .. }
        | MissionEvent::PlanChangeApplied { .. }
        | MissionEvent::PlanChangeRejected { .. } => planning::apply(state, event, ts), MissionEvent::DirectedMessagePosted { from_slot, to_slot, text } => crate::org_message::push_directed_note(state, from_slot.clone(), to_slot.clone(), text.clone(), ts),
    }
}

/// Replay an ordered event stream over an optional snapshot state.
pub fn replay(
    mut state: MissionState,
    events: impl IntoIterator<Item = (i64, i64, MissionEvent)>,
) -> MissionState {
    for (seq, ts, event) in events {
        reduce(&mut state, &event, seq, ts);
    }
    state
}
