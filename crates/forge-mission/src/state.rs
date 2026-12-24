use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::{MissionEvent, TaskCard};

pub const STATUS_DRAFT: &str = "draft";
pub const STATUS_RUNNING: &str = "running";
pub const STATUS_PAUSED: &str = "paused";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_CANCELLED: &str = "cancelled";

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
        MissionEvent::MissionCreated {
            project_id,
            title,
            objective,
            pipeline,
            autonomy,
            policy,
            budget,
            stages,
        } => {
            state.project_id = project_id.clone();
            state.title = title.clone();
            state.objective = objective.clone();
            state.pipeline = pipeline.clone();
            state.autonomy = *autonomy;
            state.status = STATUS_DRAFT.to_string();
            state.policy = policy.clone();
            state.budget = budget.clone();
            state.budget_ledger = BudgetLedger::default();
            state.budget_ledger.max_tokens = budget
                .get("maxTokens")
                .or_else(|| budget.get("tokens"))
                .and_then(|v| v.as_i64());
            state.budget_ledger.max_cost_usd = budget
                .get("maxCostUsd")
                .or_else(|| budget.get("costUsd"))
                .and_then(|v| v.as_f64());
            state.stages = stages
                .iter()
                .map(|s| StageState {
                    id: s.id.clone(),
                    kind: s.kind.clone(),
                    seq: s.seq,
                    status: "pending".to_string(),
                    iteration: 0,
                    checkpoint: None,
                })
                .collect();
            state.created_at = ts;
        }
        MissionEvent::MissionStarted => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
        }
        MissionEvent::MissionPaused { reason } => {
            state.status = STATUS_PAUSED.to_string();
            state.pause_reason = Some(reason.clone());
        }
        MissionEvent::MissionResumed => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
            state.finished_at = None;
            for stage in &mut state.stages {
                if stage.status == "cancelled" {
                    stage.status = "pending".to_string();
                }
            }
        }
        MissionEvent::MissionMessage {
            text,
            model,
            thinking_level,
            approval_policy,
        } => {
            state.messages.push(MessageState {
                role: "user".to_string(),
                text: text.clone(),
                ts,
            });
            if let Some(policy) = state.policy.as_object_mut() {
                if let Some(m) = model {
                    policy.insert("model".into(), serde_json::json!(m));
                }
                if let Some(t) = thinking_level {
                    policy.insert("thinkingLevel".into(), serde_json::json!(t));
                }
                if let Some(a) = approval_policy {
                    policy.insert("approvalPolicy".into(), serde_json::json!(a));
                }
            }
        }
        MissionEvent::MissionFollowUpStarted { objective } => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
            state.finished_at = None;
            state.plan_version += 1;
            state.pending_followup = Some(objective.clone());
            // Keep the approved plan stage and merged tasks intact. Re-open implementation
            // and subsequent stages in a fresh iteration once delta tasks are appended.
            for stage in &mut state.stages {
                if matches!(stage.kind.as_str(), "implement" | "verify" | "deliver") {
                    stage.status = "pending".to_string();
                    stage.iteration += 1;
                }
            }
        }
        MissionEvent::MissionReopened { .. } => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
            state.finished_at = None;
            for stage in &mut state.stages {
                stage.status = "pending".to_string();
                stage.iteration += 1;
            }
            for task in &mut state.tasks {
                if !matches!(task.status.as_str(), "stale" | "superseded") {
                    task.status = "stale".to_string();
                }
            }
        }
        MissionEvent::PolicyUpdated { policy } => {
            state.policy = policy.clone();
        }
        MissionEvent::MissionFollowUpFailed { reason } => {
            state.status = "failed".to_string();
            state.pause_reason = Some(reason.clone());
            state.finished_at = Some(state.updated_at);
            state.pending_followup = None;
        }
        MissionEvent::MissionCancelled { .. } => {
            state.status = STATUS_CANCELLED.to_string();
            state.pause_reason = None;
            state.finished_at = Some(ts);
            for stage in &mut state.stages {
                if stage.status == "running" || stage.status == "gating" {
                    stage.status = "cancelled".to_string();
                }
            }
        }
        MissionEvent::MissionCompleted => {
            state.status = STATUS_COMPLETED.to_string();
            state.pause_reason = None;
            state.finished_at = Some(ts);
        }
        MissionEvent::AttemptSteered {
            attempt_id,
            message,
        } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.steered.push(message.clone());
            }
        }
        MissionEvent::AttemptTakeoverStarted { attempt_id } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.status = "takeover".to_string();
            }
        }
        MissionEvent::AttemptTakeoverEnded {
            attempt_id,
            summary,
        } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.status = "running".to_string();
                a.takeover_summary = summary.clone();
                if let Some(s) = summary {
                    if !s.trim().is_empty() {
                        a.steered.push(format!("[takeover] {s}"));
                    }
                }
            }
        }
        MissionEvent::MissionRolledBack {
            target_stage_id, ..
        } => {
            if let Some(tidx) = state.stages.iter().position(|s| &s.id == target_stage_id) {
                let target_seq = state.stages[tidx].seq;
                let implement_seq = state
                    .stages
                    .iter()
                    .find(|s| s.kind == "implement")
                    .map(|s| s.seq);
                for st in state.stages.iter_mut() {
                    if st.seq > target_seq {
                        st.status = "stale".to_string();
                    }
                }
                state.stages[tidx].status = "pending".to_string();
                state.stages[tidx].iteration += 1;
                let stale_stage_ids: Vec<String> = state
                    .stages
                    .iter()
                    .filter(|s| s.seq >= target_seq)
                    .map(|s| s.id.clone())
                    .collect();
                for g in state.gates.iter_mut() {
                    if stale_stage_ids.contains(&g.stage_id) && g.status != "stale" {
                        g.status = "stale".to_string();
                    }
                }
                if let Some(impl_seq) = implement_seq {
                    if target_seq <= impl_seq {
                        let mut stale_tasks = std::collections::HashSet::new();
                        for t in state.tasks.iter_mut() {
                            if t.status != "stale" {
                                t.status = "stale".to_string();
                            }
                            stale_tasks.insert(t.id.clone());
                        }
                        for a in state.attempts.iter_mut() {
                            let tid = a.task_id.clone().unwrap_or_default();
                            if stale_tasks.contains(&tid)
                                && !matches!(a.status.as_str(), "aborted" | "rejected" | "stale")
                            {
                                a.status = "stale".to_string();
                            }
                        }
                    }
                }
                state.status = STATUS_RUNNING.to_string();
                state.pause_reason = None;
                state.finished_at = None;
            }
        }
        MissionEvent::MissionFailed { .. } => {
            state.status = STATUS_FAILED.to_string();
            state.pause_reason = None;
            state.finished_at = Some(ts);
            for stage in &mut state.stages {
                if stage.status == "running" || stage.status == "gating" {
                    stage.status = "failed".to_string();
                }
            }
        }
        MissionEvent::StageStarted { stage_id } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                if stage.status == "stale" {
                    stage.iteration += 1;
                }
                stage.status = "running".to_string();
            }
        }
        MissionEvent::StageGating { stage_id } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                stage.status = "gating".to_string();
            }
        }
        MissionEvent::StagePassed { stage_id } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                stage.status = "passed".to_string();
            }
        }
        MissionEvent::StageFailed { stage_id, .. } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                stage.status = "failed".to_string();
            }
        }
        MissionEvent::GateOpened { gate } => {
            state.gates.push(GateState {
                id: gate.id.clone(),
                stage_id: gate.stage_id.clone(),
                seq: gate.seq,
                kind: gate.kind.clone(),
                name: gate.name.clone(),
                status: "pending".to_string(),
                attempt: 0,
                result: Value::Null,
                decided_by: None,
            });
        }
        MissionEvent::GateWaitingHuman { gate_id } => {
            if let Some(g) = state.gates.iter_mut().find(|g| &g.id == gate_id) {
                g.status = "waiting_human".to_string();
            }
        }
        MissionEvent::GateWaitingReview { gate_id } => {
            if let Some(g) = state.gates.iter_mut().find(|g| &g.id == gate_id) {
                g.status = "waiting_review".to_string();
            }
        }
        MissionEvent::GateFinished {
            gate_id,
            status,
            result,
            decided_by,
        } => {
            if status == "passed" {
                if let Some(gate) = state.gates.iter().find(|g| &g.id == gate_id) {
                    if gate.name == "plan_approval" {
                        let auto = result
                            .as_ref()
                            .and_then(|r| r.get("autoApproved"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                            || result
                                .as_ref()
                                .and_then(|r| r.get("autoApprovedByPolicy"))
                                .is_some()
                            || result
                                .as_ref()
                                .and_then(|r| r.get("revised"))
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                        if !auto {
                            state.has_user_approved_plan = true;
                        }
                    }
                }
            }
            if let Some(gate) = state.gates.iter_mut().find(|g| &g.id == gate_id) {
                if gate.status == "failed" {
                    gate.attempt += 1;
                }
                gate.status = status.clone();
                gate.result = result.clone().unwrap_or(Value::Null);
                gate.decided_by = decided_by.clone();
            }
        }
        MissionEvent::InboxOpened { item } => {
            if state.inbox.iter().any(|i| i.id == item.id) {
                return;
            }
            state.inbox.push(InboxState {
                id: item.id.clone(),
                kind: item.kind.clone(),
                blocking: item.blocking,
                payload: item.payload.clone(),
                status: "open".to_string(),
                answer: None,
                created_at: ts,
                answered_at: None,
            });
        }
        MissionEvent::InboxAnswered { item_id, answer } => {
            if let Some(item) = state.inbox.iter_mut().find(|i| &i.id == item_id) {
                item.status = "answered".to_string();
                item.answer = Some(answer.clone());
                item.answered_at = Some(ts);
            }
        }
        MissionEvent::TaskAdded { plan_version, task } => {
            state.plan_version = (*plan_version).max(state.plan_version);
            if state.pending_followup.is_some() && *plan_version >= state.plan_version {
                state.pending_followup = None;
            }
            let prior_attempts = state
                .attempts
                .iter()
                .filter(|a| a.task_id.as_deref() == Some(task.id.as_str()))
                .count() as i64;
            if let Some(pos) = state.tasks.iter().position(|t| t.id == task.id) {
                state.tasks.remove(pos);
            }
            let status = if task.depends_on.is_empty() {
                "ready"
            } else {
                "blocked"
            };
            state.tasks.push(TaskState {
                id: task.id.clone(),
                plan_version: *plan_version,
                card: task.clone(),
                status: status.to_string(),
                risk: task.risk.clone(),
                verify_level: task.verify_level as i64,
                attempts: prior_attempts,
                branch: None,
                est: task.est.clone(),
            });
        }
        MissionEvent::TaskReady { task_id } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                if !matches!(task.status.as_str(), "merged" | "stale" | "superseded") {
                    task.status = "ready".to_string();
                }
            }
        }
        MissionEvent::TaskStarted { task_id } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "running".to_string();
            }
        }
        MissionEvent::TaskMerged { task_id } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "merged".to_string();
            }
        }
        MissionEvent::TaskFailed { task_id, .. } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "failed".to_string();
            }
        }
        MissionEvent::TaskStaled { task_id, .. } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "stale".to_string();
            }
        }
        MissionEvent::TaskSuperseded { task_id, .. } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "superseded".to_string();
            }
        }
        MissionEvent::AttemptQueued { attempt } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| t.id == attempt.task_id) {
                task.attempts += 1;
            }
            state.attempts.push(AttemptState {
                id: attempt.id.clone(),
                task_id: Some(attempt.task_id.clone()),
                stage_id: if attempt.stage_id.is_empty() {
                    None
                } else {
                    Some(attempt.stage_id.clone())
                },
                role: attempt.role.clone(),
                profile: attempt.profile.clone(),
                model: attempt.model.clone(),
                variant: attempt.variant.clone(),
                status: "queued".to_string(),
                run_id: None,
                snap_start: None,
                snap_end: None,
                tokens: 0,
                cost: 0.0,
                started_at: None,
                ended_at: None,
                reserved_tokens: 0,
                reserved_cost_usd: 0.0,
                changed_files: Vec::new(),
                summary: String::new(),
                reason: None,
                steered: Vec::new(),
                takeover_summary: None,
                verification: None,
            });
        }
        MissionEvent::AttemptStarted {
            attempt_id,
            run_id,
            snap_start,
        } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "running".to_string();
                attempt.run_id = run_id.clone();
                attempt.snap_start = snap_start.clone();
                attempt.started_at = Some(ts);
            }
        }
        MissionEvent::AttemptSubmitted {
            attempt_id,
            changed_files,
            summary,
        } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "submitted".to_string();
                attempt.changed_files = changed_files.clone();
                attempt.summary = summary.clone();
                attempt.ended_at = Some(ts);
                if let Some(task_id) = attempt.task_id.clone() {
                    let in_tournament = state.tournaments.iter().any(|t| {
                        t.task_id == task_id && matches!(t.status.as_str(), "running" | "judging")
                    });
                    if let Some(task) = state.tasks.iter_mut().find(|t| t.id == task_id) {
                        if !in_tournament {
                            task.status = "verifying".to_string();
                        }
                    }
                }
            }
        }
        MissionEvent::AttemptAccepted { attempt_id } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "accepted".to_string();
            }
        }
        MissionEvent::AttemptRejected { attempt_id, reason } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "rejected".to_string();
                attempt.reason = Some(reason.clone());
            }
        }
        MissionEvent::AttemptAborted { attempt_id, reason } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "aborted".to_string();
                attempt.reason = Some(reason.clone());
            }
        }
        MissionEvent::AttemptVerificationRecorded {
            attempt_id,
            verification,
        } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.verification = Some(verification.clone());
            }
        }
        MissionEvent::BudgetReserved {
            attempt_id,
            tokens,
            cost_usd,
        } => {
            state.budget_ledger.reserved_tokens += tokens;
            state.budget_ledger.reserved_cost_usd += cost_usd;
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.reserved_tokens += tokens;
                attempt.reserved_cost_usd += cost_usd;
            }
        }
        MissionEvent::BudgetSpent {
            attempt_id,
            tokens,
            cost_usd,
        } => {
            state.budget_ledger.spent_tokens += tokens;
            state.budget_ledger.spent_cost_usd += cost_usd;
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.tokens += tokens;
                attempt.cost += cost_usd;
            }
        }
        MissionEvent::BudgetReleased {
            attempt_id,
            tokens,
            cost_usd,
        } => {
            state.budget_ledger.reserved_tokens =
                (state.budget_ledger.reserved_tokens - tokens).max(0);
            state.budget_ledger.reserved_cost_usd =
                (state.budget_ledger.reserved_cost_usd - cost_usd).max(0.0);
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.reserved_tokens = (attempt.reserved_tokens - tokens).max(0);
                attempt.reserved_cost_usd = (attempt.reserved_cost_usd - cost_usd).max(0.0);
            }
        }
        MissionEvent::BbPosted { entry } => {
            state.blackboard.push(BlackboardEntry {
                id: entry.id.clone(),
                kind: entry.kind.clone(),
                key: entry.key.clone(),
                version: entry.version,
                status: "active".to_string(),
                value: entry.value.clone(),
                author: entry.author.clone(),
                evidence: entry.evidence.clone(),
                ts,
                superseded_by: None,
            });
        }
        MissionEvent::BbSuperseded {
            entry_id,
            superseded_by,
        } => {
            if let Some(entry) = state.blackboard.iter_mut().find(|e| &e.id == entry_id) {
                entry.status = "superseded".to_string();
                entry.superseded_by = Some(superseded_by.clone());
            }
        }
        MissionEvent::PlanVersioned { version } => {
            state.plan_version = (*version).max(state.plan_version);
        }
        MissionEvent::PlanChangeProposed {
            proposal_id,
            proposal,
        } => {
            if !state.plan_proposals.iter().any(|p| &p.id == proposal_id) {
                state.plan_proposals.push(PlanProposalState {
                    id: proposal_id.clone(),
                    proposal: proposal.clone(),
                    status: "pending".to_string(),
                    created_at: ts,
                    feedback: None,
                });
            }
        }
        MissionEvent::PlanChangeApplied {
            proposal_id,
            version,
        } => {
            if let Some(p) = state
                .plan_proposals
                .iter_mut()
                .find(|p| &p.id == proposal_id)
            {
                p.status = "applied".to_string();
            }
            state.plan_version = (*version).max(state.plan_version);
        }
        MissionEvent::PlanChangeRejected {
            proposal_id,
            feedback,
        } => {
            if let Some(p) = state
                .plan_proposals
                .iter_mut()
                .find(|p| &p.id == proposal_id)
            {
                p.status = "rejected".to_string();
                p.feedback = feedback.clone();
            }
        }
        MissionEvent::TriageRecorded {
            task_id,
            attempt_id,
            category,
            confidence,
            action,
            signature,
            repro,
        } => {
            let id = format!("triage-{}", state.triage.len() + 1);
            state.triage.push(TriageRecord {
                id,
                task_id: task_id.clone(),
                attempt_id: attempt_id.clone(),
                category: category.clone(),
                confidence: *confidence,
                action: action.clone(),
                signature: signature.clone(),
                repro: repro.clone(),
                created_at: ts,
            });
        }
        MissionEvent::TournamentStarted {
            tournament_id,
            task_id,
            mode,
            variants,
        } => {
            state.tournaments.push(TournamentState {
                id: tournament_id.clone(),
                task_id: task_id.clone(),
                mode: mode.clone(),
                variants: variants.clone(),
                status: "running".into(),
                ranking: Vec::new(),
                winner_attempt_id: None,
                rationale: None,
                created_at: ts,
            });
        }
        MissionEvent::TournamentJudging { tournament_id } => {
            if let Some(t) = state
                .tournaments
                .iter_mut()
                .find(|t| &t.id == tournament_id)
            {
                if t.status == "running" {
                    t.status = "judging".into();
                }
            }
        }
        MissionEvent::TournamentJudged {
            tournament_id,
            ranking,
            winner_attempt_id,
            rationale,
        } => {
            if let Some(t) = state
                .tournaments
                .iter_mut()
                .find(|t| &t.id == tournament_id)
            {
                t.status = "judged".into();
                t.ranking = ranking.clone();
                t.winner_attempt_id = Some(winner_attempt_id.clone());
                t.rationale = rationale.clone();
            }
        }
        MissionEvent::AttemptSuperseded { attempt_id } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.status = "superseded".into();
            }
        }
        MissionEvent::FindingOpened { finding } => {
            state.findings.push(FindingState {
                id: finding.id.clone(),
                source: finding.source.clone(),
                category: finding.category.clone(),
                severity: finding.severity.clone(),
                target: finding.target.clone(),
                message: finding.message.clone(),
                evidence: finding.evidence.clone(),
                status: "open".into(),
                created_at: ts,
            });
        }
        MissionEvent::RegressionTestAdded { test } => {
            state.regression_tests.push(RegressionTestState {
                id: test.id.clone(),
                attack_id: test.attack_id.clone(),
                task_id: test.task_id.clone(),
                kind: test.kind.clone(),
                repro: test.repro.clone(),
                created_at: ts,
            });
        }
        MissionEvent::MissionForked {
            parent_id,
            fork_seq,
            variant,
            reason,
            at_stage_id,
            budget,
        } => {
            state.parent_id = Some(parent_id.clone());
            state.fork_seq = Some(*fork_seq);
            state.fork_variant = Some(variant.clone());
            state.fork_reason = reason.clone();
            state.budget = budget.clone();
            if !state.policy.is_object() {
                state.policy = serde_json::json!({});
            }
            state.policy["forkVariant"] = serde_json::json!(variant);
            if let Some(at) = at_stage_id {
                state.policy["forkAtStage"] = serde_json::json!(at);
            }
            let ledger = &mut state.budget_ledger;
            ledger.max_tokens = budget
                .get("maxTokens")
                .and_then(|v| v.as_i64())
                .or_else(|| budget.get("tokens").and_then(|v| v.as_i64()));
            ledger.max_cost_usd = budget
                .get("maxCostUsd")
                .and_then(|v| v.as_f64())
                .or_else(|| budget.get("costUsd").and_then(|v| v.as_f64()));
            ledger.reserved_tokens = 0;
            ledger.spent_tokens = 0;
            ledger.reserved_cost_usd = 0.0;
            ledger.spent_cost_usd = 0.0;
            if matches!(state.status.as_str(), "completed" | "failed" | "cancelled") {
                state.status = STATUS_PAUSED.into();
                state.pause_reason = Some("forked".into());
                state.finished_at = None;
            }
        }
        MissionEvent::ForkAdopted { snapshot, .. } => {
            if let Ok(child) = serde_json::from_value::<MissionState>(snapshot.clone()) {
                state.stages = child.stages;
                state.tasks = child.tasks;
                state.attempts = child.attempts;
                state.gates = child.gates;
                state.inbox = child.inbox;
                state.blackboard = child.blackboard;
                state.plan_version = child.plan_version;
                state.plan_proposals = child.plan_proposals;
                state.triage = child.triage;
                state.findings = child.findings;
                state.regression_tests = child.regression_tests;
                state.tournaments = child.tournaments;
                state.budget = child.budget;
                state.budget_ledger = child.budget_ledger;
                state.policy = child.policy;
                state.autonomy = child.autonomy;
                state.status = child.status;
                state.pause_reason = child.pause_reason;
                state.finished_at = child.finished_at;
            }
        }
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
