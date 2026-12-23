use serde::{Deserialize, Serialize};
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
    InboxOpened {
        item: InboxSeed,
    },
    InboxAnswered {
        item_id: String,
        answer: Value,
    },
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
            MissionEvent::StageStarted { .. } => "stage.started",
            MissionEvent::StageGating { .. } => "stage.gating",
            MissionEvent::StagePassed { .. } => "stage.passed",
            MissionEvent::StageFailed { .. } => "stage.failed",
            MissionEvent::GateOpened { .. } => "gate.opened",
            MissionEvent::GateFinished { .. } => "gate.finished",
            MissionEvent::InboxOpened { .. } => "inbox.opened",
            MissionEvent::InboxAnswered { .. } => "inbox.answered",
        }
    }
}
