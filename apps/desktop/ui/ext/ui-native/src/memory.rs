//! Memory Center routes: project knowledge CRUD, auto-learned experiences,
//! workspace rule-file status and the last context-assembly manifest.

use crate::host_runtime::forge_for;

use forge_domain::{ExperienceStatus, KnowledgeItem};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

fn param_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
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

type UsageCounts = (
    HashMap<String, usize>,
    HashMap<String, usize>,
    HashMap<String, usize>,
);

fn push_ids(map: &mut HashMap<String, usize>, value: &Value, key: &str) {
    for id in value
        .get(key)
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
    {
        *map.entry(id.to_string()).or_insert(0) += 1;
    }
}

/// Count `evolution.applied` (experience injections) and `memory.cited`
/// (memory_search/memory_get lookups) per entry id.
fn event_usage_counts(storage: &forge_store::Storage) -> Result<UsageCounts, String> {
    let mut applied: HashMap<String, usize> = HashMap::new();
    let mut cited_knowledge: HashMap<String, usize> = HashMap::new();
    let mut cited_experience: HashMap<String, usize> = HashMap::new();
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
            if event.event_type != "evolution.applied" && event.event_type != "memory.cited" {
                continue;
            }
            let Ok(payload) = serde_json::from_str::<Value>(&event.payload_json) else {
                continue;
            };
            if event.event_type == "evolution.applied" {
                push_ids(&mut applied, &payload, "experienceIds");
            } else {
                push_ids(&mut cited_knowledge, &payload, "knowledgeIds");
                push_ids(&mut cited_experience, &payload, "experienceIds");
            }
        }
    }
    Ok((applied, cited_knowledge, cited_experience))
}

/// GET `/knowledge`: knowledge items (project + global), project-relevant
/// experiences with usage stats, loaded workspace rule files and the most
/// recent context manifest for the project.
pub(crate) fn knowledge_list(data_dir: &Path, params: &Value) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let project_id = param_str(params, "project_id");
    let service = forge.knowledge();
    let (applied, knowledge_cited, experience_cited) = event_usage_counts(&forge.storage)?;
    let items: Vec<Value> = service
        .list_knowledge(project_id, 100)
        .map_err(|e| e.to_string())?
        .iter()
        .map(|item| {
            let mut value = knowledge_json(item);
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "citedCount".into(),
                    json!(knowledge_cited.get(&item.id).copied().unwrap_or(0)),
                );
            }
            value
        })
        .collect();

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
                "citedCount": experience_cited.get(&exp.id).copied().unwrap_or(0),
                "policy": exp.policy,
                "injected": forge_knowledge::experience_is_injected(&exp),
                "projectId": if project.is_empty() { Value::Null } else { json!(project) },
                "scope": if project.is_empty() || project == "global" { "global" } else { "project" },
            })
        })
        .collect();

    let mut instructions: Vec<Value> = Vec::new();
    if let Some(pid) = project_id {
        if let Ok(project) = forge.projects.project_for_workspace(pid) {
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

    let last_manifest = forge
        .storage
        .latest_event_by_type(project_id, "context.manifest")
        .map_err(|e| e.to_string())?
        .and_then(|event| {
            let mut payload: Value =
                serde_json::from_str(&event.payload_json).unwrap_or_else(|_| json!({}));
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("runId".into(), json!(event.run_id));
                obj.insert("createdAt".into(), json!(event.created_at));
            }
            Some(payload)
        });

    let playbook = match project_id {
        Some(pid) => forge
            .knowledge()
            .active_playbook(pid)
            .map_err(|e| e.to_string())?
            .map(|revision| {
                let source_ids: Value =
                    serde_json::from_str(&revision.source_ids_json).unwrap_or_else(|_| json!([]));
                json!({
                    "revision": revision.revision,
                    "content": revision.content,
                    "sourceIds": source_ids,
                    "updatedAt": revision.created_at,
                })
            }),
        None => None,
    };

    Ok(json!({
        "items": items,
        "experiences": experiences,
        "instructions": instructions,
        "lastManifest": last_manifest,
        "playbook": playbook,
    })
    .to_string())
}

pub(crate) fn knowledge_add(data_dir: &Path, params: &Value) -> Result<String, String> {
    let title = param_str(params, "title").ok_or("标题不能为空")?;
    let content = param_str(params, "content").ok_or("内容不能为空")?;
    let kind = param_str(params, "kind").unwrap_or("fact");
    let project_id = param_str(params, "project_id");
    let forge = forge_for(data_dir)?;
    if let Some(id) = project_id {
        forge.projects.project_for_workspace(id).map_err(|e| e.to_string())?;
    }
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
    let deleted = forge
        .knowledge()
        .delete_knowledge(id)
        .map_err(|e| e.to_string())?;
    if !deleted {
        return Err("knowledge item not found".into());
    }
    Ok(json!({"ok": true}).to_string())
}

pub(crate) fn knowledge_toggle(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = param_str(params, "id").ok_or("missing id")?;
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or("missing enabled")?;
    let forge = forge_for(data_dir)?;
    let changed = forge
        .knowledge()
        .set_knowledge_enabled(id, enabled)
        .map_err(|e| e.to_string())?;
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
    // Manual enable pins the rule (always injected); manual disable mutes it.
    // Automatic learning keeps policy = auto and follows the status.
    let policy = if raw == "active" { "pinned" } else { "muted" };
    forge
        .knowledge()
        .set_experience_policy(id, policy)
        .map_err(|e| e.to_string())?;
    if raw == "active" {
        if let Ok(Some(ptr)) = forge
            .storage
            .get_active_revision("knowledge", id, "global", "*")
        {
            if ptr.active_revision == 0 {
                let mut next = ptr;
                next.active_revision = next
                    .previous_revision
                    .filter(|r| *r > 0)
                    .unwrap_or(1)
                    .max(1);
                next.generation += 1;
                next.updated_at = crate::now_ms();
                let _ = forge.storage.set_active_revision(&next);
            }
        }
    }
    Ok(json!({"ok": true, "status": raw, "policy": policy}).to_string())
}

pub(crate) fn experience_policy(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = param_str(params, "id").ok_or("missing id")?;
    let policy = param_str(params, "policy").ok_or("missing policy")?;
    let forge = forge_for(data_dir)?;
    let changed = forge
        .knowledge()
        .set_experience_policy(id, policy)
        .map_err(|e| e.to_string())?;
    if !changed {
        return Err("experience not found".into());
    }
    Ok(json!({"ok": true, "policy": policy}).to_string())
}

/// Deterministically compile (or ask the model to rewrite) active experiences
/// into a playbook revision candidate; promotion/approval happens in the
/// Evolution Center.
pub(crate) fn curate(data_dir: &Path, params: &Value) -> Result<String, String> {
    let project_id = param_str(params, "project_id").ok_or("请选择项目后再整理记忆")?;
    let forge = forge_for(data_dir)?;
    let service = forge.knowledge();
    let experiences: Vec<forge_domain::Experience> = service
        .list_experiences(None, 500)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(forge_knowledge::experience_is_injected)
        .filter(|exp| forge_knowledge::experience_in_scope(&exp.scope_json, Some(project_id)))
        .collect();
    if experiences.is_empty() {
        return Err("还没有可整理的经验（需要启用或固定的经验）".into());
    }
    let current = service
        .active_playbook(project_id)
        .map_err(|e| e.to_string())?;
    let knowledge = service
        .list_enabled_knowledge(Some(project_id), 20)
        .map_err(|e| e.to_string())?;

    let mut used_model = false;
    let mut model_error: Option<String> = None;
    let mut title = format!("项目记忆手册（{} 条经验）", experiences.len());
    let mut content = String::new();
    if let Some(draft) = params.get("draft") {
        let draft_title = draft
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let draft_content = draft
            .get("content")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (draft_title, draft_content) {
            (Some(draft_title), Some(draft_content)) => {
                title = draft_title.to_string();
                content = draft_content.to_string();
            }
            _ => return Err("draft 需要非空的 title 与 content".into()),
        }
    } else {
        let use_model = params
            .get("use_model")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if use_model {
            let model = crate::parse_model_param(params);
            let thinking = param_str(params, "thinkingLevel").map(str::to_string);
            match crate::memory_curator::curate_with_model(
                data_dir,
                project_id,
                &experiences,
                &knowledge,
                current.as_ref(),
                model,
                thinking,
            ) {
                Ok(curated) => {
                    title = curated.title;
                    content = curated.content;
                    used_model = true;
                }
                Err(err) => model_error = Some(err),
            }
        }
        if content.is_empty() {
            let (compiled, _) = forge_knowledge::compile_playbook(&experiences);
            if compiled.trim().is_empty() {
                return Err("没有可整理的经验内容".into());
            }
            title = format!("项目记忆手册（{} 条经验）", experiences.len());
            content = compiled;
        }
    }
    if content.chars().count() > 8000 {
        return Err("记忆手册内容超过 8000 字符上限，请精简经验后再试".into());
    }
    let (_, source_ids) = forge_knowledge::compile_playbook(&experiences);
    let hypothesis = format!(
        "由记忆园丁整理 {} 条启用经验{}生成，合并重复规则并分组为可执行手册；审批后生效。",
        experiences.len(),
        if used_model {
            "（模型整理）"
        } else {
            "（规则整理）"
        },
    );
    let proposal = forge
        .evolution()
        .create_playbook_candidate(project_id, &title, &content, &source_ids, &hypothesis)
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "proposal": proposal,
        "used_model": used_model,
        "model_error": model_error,
    })
    .to_string())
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
        .create_knowledge_candidate(
            None,
            &exp.title,
            &exp.rule,
            Value::Object(scope),
            &hypothesis,
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({"proposal": proposal}).to_string())
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
