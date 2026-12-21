//! Task history: a task is one conversation thread, grouping the runs created by
//! follow-up messages and retries. Provides thread-aware run listing and deletion.

use super::*;

/// Resolves the conversation thread from a persisted agent transcript payload.
pub(crate) fn transcript_thread_id(payload: &Value) -> Option<String> {
    if let Some(tid) = payload.get("threadId").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        return Some(tid.to_string());
    }
    let session = payload.get("sessionId").and_then(|v| v.as_str())?;
    session.strip_prefix("session-").filter(|s| !s.is_empty()).map(str::to_string)
}

pub(crate) fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && id != "."
        && id != ".."
}

/// Lists recent runs with their effective task/thread id for sidebar grouping.
pub(crate) fn list_runs_json(forge: &Forge) -> Result<Vec<Value>, String> {
    let projects = forge.projects.list().map_err(|e| e.to_string())?;
    let mut runs = Vec::new();
    for project in projects {
        let entries = forge
            .storage
            .list_runs_with_thread(Some(project.id.as_str()), 200)
            .map_err(|e| e.to_string())?;
        for (run, thread_id) in entries {
            runs.push(json!({
                "id": run.id,
                "projectId": project.id,
                "project": project.name,
                "status": run.status.as_str(),
                "strategy": run.strategy.as_str(),
                "request": run.request,
                "createdAt": run.created_at,
                "updatedAt": run.updated_at,
                "threadId": thread_id,
            }));
        }
    }
    runs.sort_by(|a, b| b["createdAt"].as_i64().unwrap_or(0).cmp(&a["createdAt"].as_i64().unwrap_or(0)));
    runs.truncate(200);
    Ok(runs)
}

fn remove_data_entry(dir: &Path, name: &str) {
    if !is_safe_id(name) {
        return;
    }
    let target = dir.join(name);
    let Ok(meta) = std::fs::symlink_metadata(&target) else { return };
    if meta.is_dir() {
        let _ = std::fs::remove_dir_all(&target);
    } else {
        let _ = std::fs::remove_file(&target);
    }
}

/// Deletes a task: every run in its thread, their owned DB rows and session/attachment files.
pub(crate) fn delete_task_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let task_id = params
        .get("taskId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing taskId")?;
    if !is_safe_id(task_id) {
        return Err("invalid taskId".into());
    }
    let forge = forge_for(data_dir)?;
    let entries = forge
        .storage
        .list_runs_with_thread(None, 100_000)
        .map_err(|e| e.to_string())?;
    let mut ids: Vec<String> = Vec::new();
    let mut thread_ids: Vec<String> = Vec::new();
    for (run, thread_id) in entries {
        if run.id.as_str() == task_id || thread_id == task_id {
            ids.push(run.id.to_string());
            if !thread_ids.contains(&thread_id) {
                thread_ids.push(thread_id);
            }
        }
    }
    if ids.is_empty() {
        return Err("任务不存在或已删除".into());
    }

    // Guard against deleting a live run (stale DB statuses from a previous process are deletable).
    if let Ok(map) = live_map().lock() {
        if ids.iter().any(|id| map.get(id).map(|l| l.running).unwrap_or(false)) {
            return Err("任务正在执行，请先停止后再删除".into());
        }
    }
    if let Ok(map) = team::team_map().lock() {
        if ids.iter().any(|id| map.get(id).map(|t| t.running).unwrap_or(false)) {
            return Err("团队任务正在执行，请先停止后再删除".into());
        }
    }

    let deleted = forge.storage.delete_runs(&ids).map_err(|e| e.to_string())?;
    if let Ok(mut map) = live_map().lock() {
        for id in &ids {
            map.remove(id);
        }
    }
    if let Ok(mut map) = team::team_map().lock() {
        for id in &ids {
            map.remove(id);
        }
    }
    if let Ok(mut set) = cancel_set().lock() {
        for id in &ids {
            set.remove(id);
        }
    }
    for id in &ids {
        release_approvals_for_run(id);
    }

    // Best-effort cleanup of persisted Pi sessions, staged attachments and per-conversation policy.
    let sessions_dir = data_dir.join("sessions");
    let attachments_dir = data_dir.join("attachments");
    let policies_dir = data_dir.join("policies");
    for id in std::iter::once(task_id.to_string())
        .chain(ids.iter().cloned())
        .chain(thread_ids.iter().cloned())
    {
        remove_data_entry(&sessions_dir, &format!("session-{id}"));
        remove_data_entry(&attachments_dir, &id);
        remove_data_entry(&policies_dir, &format!("{id}.json"));
    }
    Ok(json!({"ok": true, "deleted": deleted, "taskId": task_id}).to_string())
}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
