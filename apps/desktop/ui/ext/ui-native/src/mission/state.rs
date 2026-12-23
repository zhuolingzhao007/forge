use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::MissionEvent;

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
    pub card: Value,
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
}

impl MissionState {
    pub fn blocking_inbox(&self) -> usize {
        self.inbox
            .iter()
            .filter(|i| i.blocking && i.status == "open")
            .count()
    }

    pub fn active_stage(&self) -> Option<&StageState> {
        self.stages.iter().find(|s| s.status == "running" || s.status == "gating")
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
        MissionEvent::GateFinished {
            gate_id,
            status,
            result,
            decided_by,
        } => {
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
