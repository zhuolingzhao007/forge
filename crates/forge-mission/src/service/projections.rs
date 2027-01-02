//! The existing persistence boundary owns row and event encoding in one place.
use crate::{events::MissionEvent, state::MissionState};
use forge_store::{
    AttemptRow, GateRow, InboxRow, MissionProjections, MissionRow, NewMissionEvent, StageRow,
    TaskRow,
};
use serde_json::Value;

pub fn row_from_state(state: &MissionState, archived_at: Option<i64>) -> MissionRow {
    MissionRow {
        id: state.id.clone(),
        project_id: state.project_id.clone(),
        parent_id: state.parent_id.clone(),
        fork_seq: state.fork_seq,
        title: state.title.clone(),
        objective: state.objective.clone(),
        pipeline: state.pipeline.clone(),
        autonomy: state.autonomy as i64,
        status: state.status.clone(),
        pause_reason: state.pause_reason.clone(),
        priority: state.priority,
        policy_json: state.policy.to_string(),
        budget_json: state.budget.to_string(),
        playbook_id: state.playbook_id.clone(),
        trigger_id: state.trigger_id.clone(),
        created_at: state.created_at,
        updated_at: state.updated_at,
        finished_at: state.finished_at,
        archived_at,
    }
}

pub fn projections_from_state(state: &MissionState) -> MissionProjections {
    let mid = &state.id;
    MissionProjections {
        stages: state
            .stages
            .iter()
            .map(|s| StageRow {
                id: s.id.clone(),
                mission_id: mid.clone(),
                kind: s.kind.clone(),
                seq: s.seq,
                status: s.status.clone(),
                iteration: s.iteration,
                checkpoint: s.checkpoint.clone(),
            })
            .collect(),
        tasks: state
            .tasks
            .iter()
            .map(|t| TaskRow {
                id: t.id.clone(),
                mission_id: mid.clone(),
                plan_version: t.plan_version,
                card: serde_json::to_string(&t.card).unwrap_or_default(),
                status: t.status.clone(),
                risk: t.risk.clone(),
                verify_level: t.verify_level,
                attempts: t.attempts,
                branch: t.branch.clone(),
                est: Some(t.est.to_string()),
            })
            .collect(),
        attempts: state
            .attempts
            .iter()
            .map(|a| AttemptRow {
                id: a.id.clone(),
                mission_id: mid.clone(),
                task_id: a.task_id.clone(),
                stage_id: a.stage_id.clone(),
                role: a.role.clone(),
                profile: a.profile.clone(),
                model: a.model.clone(),
                variant: a.variant.clone(),
                status: a.status.clone(),
                run_id: a.run_id.clone(),
                snap_start: a.snap_start.clone(),
                snap_end: a.snap_end.clone(),
                tokens: a.tokens,
                cost: a.cost,
                started_at: a.started_at,
                ended_at: a.ended_at,
            })
            .collect(),
        gates: state
            .gates
            .iter()
            .map(|g| GateRow {
                id: g.id.clone(),
                mission_id: mid.clone(),
                stage_id: g.stage_id.clone(),
                seq: g.seq,
                kind: g.kind.clone(),
                name: g.name.clone(),
                status: g.status.clone(),
                attempt: g.attempt,
                result: Some(g.result.to_string()),
                decided_by: g.decided_by.clone(),
            })
            .collect(),
        inbox: state
            .inbox
            .iter()
            .map(|i| InboxRow {
                id: i.id.clone(),
                mission_id: mid.clone(),
                kind: i.kind.clone(),
                blocking: i.blocking,
                payload: i.payload.to_string(),
                status: i.status.clone(),
                answer: i.answer.as_ref().map(|a| a.to_string()),
                created_at: i.created_at,
                answered_at: i.answered_at,
            })
            .collect(),
    }
}

pub(super) fn event_rows(
    events: &[MissionEvent],
    actor: &str,
    ts: i64,
    causation: Option<i64>,
    idem_key: Option<&str>,
) -> Vec<NewMissionEvent> {
    events
        .iter()
        .enumerate()
        .map(|(index, event)| NewMissionEvent {
            ts,
            actor: actor.to_string(),
            event_type: event.event_type().to_string(),
            payload: serde_json::to_value(event).unwrap_or(Value::Null),
            causation,
            correlation: idem_key.map(str::to_string),
            idem_key: if index == 0 {
                idem_key.map(str::to_string)
            } else {
                None
            },
        })
        .collect()
}
