use serde_json::{json, Value};

use crate::service::MissionService;

pub fn directed_notes(svc: &MissionService, p: &Value) -> Result<Value, String> {
    let id = p
        .get("id")
        .or_else(|| p.get("missionId"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "id is required".to_string())?;
    let st = svc.state(id)?;
    let notes = serde_json::to_value(&st.directed_notes).unwrap_or_else(|_| json!([]));
    let limit_inbox: Vec<Value> = st
        .inbox
        .iter()
        .filter(|i| i.kind == "peer_exchange_limit" && i.status == "open")
        .map(|i| {
            json!({
                "id": i.id,
                "kind": i.kind,
                "status": i.status,
                "payload": i.payload,
            })
        })
        .collect();
    Ok(json!({ "notes": notes, "limitInbox": limit_inbox }))
}
