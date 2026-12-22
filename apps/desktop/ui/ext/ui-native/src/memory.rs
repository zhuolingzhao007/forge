//! Memory Center routes: project knowledge CRUD, auto-learned experiences,
//! workspace rule-file status and the last context-assembly manifest.

use super::*;

use forge_domain::{ExperienceStatus, KnowledgeItem};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

fn param_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

fn knowledge_json(item: &KnowledgeItem) -> Value {
    json!({
        "id": item.id,
        "projectId": item.project_id,
        "kind": item.kind,
        "title": item.title,
        "content": item.content,
        "source": item.source,
        "enabled": item.enabled,
        "appliedCount": item.applied_count,
        "lastAppliedAt": item.last_applied_at,
        "createdAt": item.created_at,
        "updatedAt": item.updated_at,
    })
}

/// Count how many `evolution.applied` events referenced each experience id.
fn experience_applied_counts(storage: &forge_store::Storage) -> Result<HashMap<String, usize>, String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut after_seq = 0i64;
    for _ in 0..50 {
        let batch = storage
            .list_events(None, after_seq, 1000)
            .map_err(|e| e.to_string())?;
        if batch.is_empty() {
            break;
        }
        after_seq = batch[batch.len() - 1].seq;
        for event in &batch {
            if event.event_type != "evolution.applied" {
                continue;
            }
            if let Ok(payload) = serde_json::from_str::<Value>(&event.payload_json) {
                for id in payload
                    .get("experienceIds")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                {
                    *counts.entry(id.to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    Ok(counts)
}

/// GET `/knowledge`: knowledge items (project + global), project-relevant
/// experiences with usage stats, loaded workspace rule files and the most
/// recent context manifest for the project.
pub(crate) fn knowledge_list(data_dir: &Path, params: &Value) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let project_id = param_str(params, "project_id");
    let service = forge.knowledge();
    let items: Vec<Value> = service
        .list_knowledge(project_id, 100)
        .map_err(|e| e.to_string())?
        .iter()
        .map(knowledge_json)
        .collect();

    let applied = experience_applied_counts(&forge.storage)?;
    let experiences: Vec<Value> = service
        .list_experiences(None, 200)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|exp| forge_knowledge::experience_in_scope(&exp.scope_json, project_id))
        .map(|exp| {
            let scope: Value = serde_json::from_str(&exp.scope_json).unwrap_or(Value::Null);
            let project = scope
                .get("projectId")
                .or_else(|| scope.get("project_id"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            json!({
                "id": exp.id,
                "title": exp.title,
                "rule": exp.rule,
                "status": exp.status.as_str(),
                "occurrences": exp.occurrences,
                "confidence": exp.confidence,
                "createdAt": exp.created_at,
                "lastAppliedAt": exp.last_applied_at,
                "appliedCount": applied.get(&exp.id).copied().unwrap_or(0),
                "projectId": if project.is_empty() { Value::Null } else { json!(project) },
                "scope": if project.is_empty() || project == "global" { "global" } else { "project" },
            })
        })
        .collect();

    let mut instructions: Vec<Value> = Vec::new();
    if let Some(pid) = project_id {
        if let Ok(projects) = forge.projects.list() {
            if let Some(project) = projects.iter().find(|p| p.id.as_str() == pid) {
                let root = std::path::PathBuf::from(&project.root);
                if root.is_dir() {
                    instructions = crate::handlers::workspace_instruction_files(&root)
                        .into_iter()
                        .map(|file| {
                            json!({
                                "name": file.name,
                                "totalChars": file.total_chars,
                                "injectedChars": file.injected_chars,
                                "truncated": file.truncated,
                                "mode": file.mode,
                                "indexedEntries": file.indexed_entries,
                                "recentEntries": file.recent_entries,
                                "injectedContent": file.content,
                            })
                        })
                        .collect();
                }
            }
        }
    }

    let last_manifest = forge
        .storage
        .latest_event_by_type(project_id, "context.manifest")
        .map_err(|e| e.to_string())?
        .and_then(|event| {
            let mut payload: Value = serde_json::from_str(&event.payload_json).unwrap_or_else(|_| json!({}));
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("runId".into(), json!(event.run_id));
                obj.insert("createdAt".into(), json!(event.created_at));
            }
            Some(payload)
        });

    Ok(json!({
        "items": items,
        "experiences": experiences,
        "instructions": instructions,
        "lastManifest": last_manifest,
    })
    .to_string())
}

pub(crate) fn knowledge_add(data_dir: &Path, params: &Value) -> Result<String, String> {
    let title = param_str(params, "title").ok_or("标题不能为空")?;
    let content = param_str(params, "content").ok_or("内容不能为空")?;
    let kind = param_str(params, "kind").unwrap_or("fact");
    let project_id = param_str(params, "project_id");
    let forge = forge_for(data_dir)?;
    let item = forge
        .knowledge()
        .add_knowledge(project_id, kind, title, content, Some("ui"))
        .map_err(|e| e.to_string())?;
    Ok(json!({"item": knowledge_json(&item)}).to_string())
}

pub(crate) fn knowledge_update(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = param_str(params, "id").ok_or("missing id")?;
    let title = param_str(params, "title").ok_or("标题不能为空")?;
    let content = param_str(params, "content").ok_or("内容不能为空")?;
    let kind = param_str(params, "kind").unwrap_or("fact");
    let project_id = param_str(params, "project_id");
    let forge = forge_for(data_dir)?;
    let item = forge
        .knowledge()
        .update_knowledge(id, project_id, kind, title, content)
        .map_err(|e| e.to_string())?;
    Ok(json!({"item": knowledge_json(&item)}).to_string())
}

pub(crate) fn knowledge_delete(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = param_str(params, "id").ok_or("missing id")?;
    let forge = forge_for(data_dir)?;
    let deleted = forge.knowledge().delete_knowledge(id).map_err(|e| e.to_string())?;
    if !deleted {
        return Err("knowledge item not found".into());
    }
    Ok(json!({"ok": true}).to_string())
}

pub(crate) fn knowledge_toggle(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = param_str(params, "id").ok_or("missing id")?;
    let enabled = params.get("enabled").and_then(|v| v.as_bool()).ok_or("missing enabled")?;
    let forge = forge_for(data_dir)?;
    let changed = forge.knowledge().set_knowledge_enabled(id, enabled).map_err(|e| e.to_string())?;
    if !changed {
        return Err("knowledge item not found".into());
    }
    Ok(json!({"ok": true, "enabled": enabled}).to_string())
}

pub(crate) fn experience_status(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = param_str(params, "id").ok_or("missing id")?;
    let raw = param_str(params, "status").ok_or("missing status")?;
    let status = match raw {
        "active" => ExperienceStatus::Active,
        "deprecated" => ExperienceStatus::Deprecated,
        other => return Err(format!("unsupported experience status: {other}")),
    };
    let forge = forge_for(data_dir)?;
    let changed = forge
        .knowledge()
        .set_experience_status(id, status)
        .map_err(|e| e.to_string())?;
    if !changed {
        return Err("experience not found".into());
    }
    Ok(json!({"ok": true, "status": raw}).to_string())
}

/// Create an Evolution Center knowledge proposal from an auto-learned
/// experience (still requires approval/evidence before it becomes knowledge).
pub(crate) fn knowledge_from_experience(data_dir: &Path, params: &Value) -> Result<String, String> {
    let experience_id = param_str(params, "experience_id").ok_or("missing experience_id")?;
    let project_id = param_str(params, "project_id");
    let forge = forge_for(data_dir)?;
    let exp = forge
        .storage
        .get_experience(experience_id)
        .map_err(|e| e.to_string())?
        .ok_or("experience not found")?;
    let mut scope = serde_json::Map::new();
    if let Ok(Value::Object(existing)) = serde_json::from_str::<Value>(&exp.scope_json) {
        for key in ["projectId", "project_id", "observation_kind", "category"] {
            if let Some(value) = existing.get(key) {
                scope.insert(key.to_string(), value.clone());
            }
        }
    }
    if !scope.contains_key("projectId") && !scope.contains_key("project_id") {
        if let Some(pid) = project_id {
            scope.insert("projectId".into(), json!(pid));
        }
    }
    scope.insert("source".into(), json!("experience"));
    scope.insert("experienceId".into(), json!(exp.id));
    let hypothesis = format!(
        "从自动经验「{}」沉淀为项目知识（置信度 {:.2}，已注入 {} 次），请审批后生效。",
        exp.title, exp.confidence, exp.occurrences
    );
    let proposal = forge
        .evolution()
        .create_knowledge_candidate(None, &exp.title, &exp.rule, Value::Object(scope), &hypothesis)
        .map_err(|e| e.to_string())?;
    Ok(json!({"proposal": proposal}).to_string())
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
