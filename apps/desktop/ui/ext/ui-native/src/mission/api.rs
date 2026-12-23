use std::sync::Arc;

use forge_application::Forge;
use serde_json::{json, Value};

use super::decide::Command;
use super::pipeline;
use super::service::{event_json, mission_summary, MissionService};

fn str_field(p: &Value, key: &str) -> Result<String, String> {
    p.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

fn id_field(p: &Value) -> Result<String, String> {
    p.get("id")
        .or_else(|| p.get("missionId"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "id is required".to_string())
}

pub fn list_json(forge: &Arc<Forge>, project_id: Option<&str>, limit: usize) -> Result<Value, String> {
    let rows = MissionService::new(forge).list(project_id, limit.clamp(1, 500))?;
    Ok(Value::Array(rows.iter().map(mission_summary).collect()))
}

pub fn dispatch(forge: &Arc<Forge>, route: &str, p: &Value) -> Result<Value, String> {
    let svc = MissionService::new(forge);
    match route {
        "/mission/advise" => {
            let objective = p.get("objective").and_then(|v| v.as_str()).unwrap_or("");
            Ok(json!({ "advice": pipeline::advise(objective) }))
        }
        "/mission/list" => {
            let project_id = p.get("projectId").and_then(|v| v.as_str());
            let limit = p.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
            Ok(json!({ "missions": list_json(forge, project_id, limit)? }))
        }
        "/mission/create" => {
            let project_id = str_field(p, "projectId")?;
            let projects = forge.storage.list_projects().map_err(|e| e.to_string())?;
            if !projects.iter().any(|pr| pr.id.as_str() == project_id) {
                return Err(format!("project not found: {project_id}"));
            }
            let objective = str_field(p, "objective")?;
            let title = p.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let pipeline = p.get("pipeline").and_then(|v| v.as_str()).map(str::to_string);
            let autonomy = p.get("autonomy").and_then(|v| v.as_u64()).map(|n| n as u8);
            let policy = p.get("policy").cloned().unwrap_or_else(|| json!({}));
            let budget = p.get("budget").cloned().unwrap_or_else(|| json!({}));
            let idem = p.get("idemKey").and_then(|v| v.as_str());
            let state = svc.create(project_id, title, objective, pipeline, autonomy, policy, budget, "user", idem)?;
            Ok(json!({ "mission": state }))
        }
        "/mission/detail" => {
            let id = id_field(p)?;
            Ok(json!({ "mission": svc.detail(&id)? }))
        }
        "/mission/events" => {
            let id = id_field(p)?;
            let since = p.get("since").and_then(|v| v.as_i64()).unwrap_or(0);
            let events: Vec<Value> = svc.events(&id, since)?.iter().map(event_json).collect();
            Ok(json!({ "events": events }))
        }
        "/mission/start" => run_command(&svc, p, Command::Start),
        "/mission/pause" => {
            let reason = p.get("reason").and_then(|v| v.as_str()).map(str::to_string);
            run_command(&svc, p, Command::Pause { reason })
        }
        "/mission/resume" => run_command(&svc, p, Command::Resume),
        "/mission/cancel" => {
            let reason = p.get("reason").and_then(|v| v.as_str()).map(str::to_string);
            run_command(&svc, p, Command::Cancel { reason })
        }
        "/mission/archive" => {
            let id = id_field(p)?;
            svc.archive(&id)?;
            Ok(json!({ "ok": true }))
        }
        "/mission/answer" => {
            let item_id = p
                .get("itemId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "itemId is required".to_string())?
                .to_string();
            let answer = p.get("answer").cloned().unwrap_or(Value::Null);
            run_command(&svc, p, Command::AnswerInbox { item_id, answer })
        }
        "/mission/gate" => {
            let gate_id = p
                .get("gateId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "gateId is required".to_string())?
                .to_string();
            let decision = p.get("decision").and_then(|v| v.as_str()).unwrap_or("pass").to_string();
            let result = p.get("result").cloned();
            let decided_by = p.get("decidedBy").and_then(|v| v.as_str()).unwrap_or("user").to_string();
            run_command(&svc, p, Command::DecideGate { gate_id, decision, result, decided_by })
        }
        _ => Err(format!("unknown mission route: {route}")),
    }
}

fn run_command(svc: &MissionService, p: &Value, command: Command) -> Result<Value, String> {
    let id = id_field(p)?;
    let idem = p.get("idemKey").and_then(|v| v.as_str());
    let state = svc.execute(&id, command, "user", idem)?;
    Ok(json!({ "mission": state }))
}
