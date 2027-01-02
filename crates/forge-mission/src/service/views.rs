//! JSON views are derived from state without writing storage or execution state.
use crate::state::{MissionState, is_failure_inbox};
use forge_store::{MissionRow, StoredMissionEvent};
use serde_json::{Value, json};

pub(super) fn detail_value(state: &MissionState) -> Result<Value, String> {
    let mut value = serde_json::to_value(state).map_err(|e| e.to_string())?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("blockingInbox".into(), json!(state.blocking_inbox() as i64));
        obj.insert(
            "activeStageId".into(),
            json!(state.active_stage().map(|s| s.id.clone())),
        );
        obj.insert("attention".into(), json!(state.attention()));
        if let Some(items) = obj.get_mut("inbox").and_then(Value::as_array_mut) {
            for (value, item) in items.iter_mut().zip(&state.inbox) {
                if item.status == "open" && is_failure_inbox(&item.kind) {
                    let task = item.payload.get("taskId").and_then(Value::as_str);
                    value["actions"] = match task.is_some_and(|t| state.can_skip(t)) {
                        true => json!(["retry", "skip"]),
                        false => json!(["retry"]),
                    };
                }
            }
        }
    }
    Ok(value)
}

pub fn mission_summary(row: &MissionRow) -> Value {
    json!({
        "id": row.id,
        "projectId": row.project_id,
        "parentId": row.parent_id,
        "title": row.title,
        "objective": row.objective,
        "pipeline": row.pipeline,
        "autonomy": row.autonomy,
        "status": row.status,
        "pauseReason": row.pause_reason,
        "priority": row.priority,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
        "finishedAt": row.finished_at,
    })
}

pub fn event_json(event: &StoredMissionEvent) -> Value {
    json!({
        "seq": event.seq,
        "missionId": event.mission_id,
        "ts": event.ts,
        "actor": event.actor,
        "type": event.event_type,
        "payload": event.payload,
        "causation": event.causation,
        "correlation": event.correlation,
        "idemKey": event.idem_key,
    })
}
