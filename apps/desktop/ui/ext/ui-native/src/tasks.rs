//! Task history: a task is one conversation thread, grouping the runs created by
//! follow-up messages and retries. Provides thread-aware run listing and deletion.

use crate::{delegation, mission};
use crate::host_runtime::forge_for;
use crate::ui_live::{
    cancel_set, live_map, release_approvals_for_run, release_plans_for_run,
    release_questions_for_run,
};
use forge_application::Forge;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Resolves the conversation thread from a persisted agent transcript payload.
pub(crate) fn transcript_thread_id(payload: &Value) -> Option<String> {
    if let Some(tid) = payload
        .get("threadId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(tid.to_string());
    }
    let session = payload.get("sessionId").and_then(|v| v.as_str())?;
    session
        .strip_prefix("session-")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && id != "."
        && id != ".."
}

/// Lists recent runs with their effective task/thread id for sidebar grouping.
pub(crate) fn list_runs_json(forge: &Forge) -> Result<Vec<Value>, String> {
    let entries = forge
        .storage
        .list_recent_runs_with_project(200)
        .map_err(|e| e.to_string())?;
    Ok(entries
        .into_iter()
        .map(|(run, thread_id, project)| {
            json!({
                "id": run.id,
                "projectId": run.project_id,
                "project": project,
                "status": run.status.as_str(),
                "strategy": run.strategy.as_str(),
                "request": run.request,
                "createdAt": run.created_at,
                "updatedAt": run.updated_at,
                "threadId": thread_id,
            })
        })
        .collect())
}

pub(crate) fn remove_data_entry(dir: &Path, name: &str) {
    if !is_safe_id(name) {
        return;
    }
    let target = dir.join(name);
    let Ok(meta) = std::fs::symlink_metadata(&target) else {
        return;
    };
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
        .list_runs_for_task(task_id, 100_000)
        .map_err(|e| e.to_string())?;
    let mut ids: Vec<String> = Vec::new();
    let mut thread_ids: Vec<String> = Vec::new();
    for (run, thread_id) in entries {
        ids.push(run.id.to_string());
        if !thread_ids.contains(&thread_id) {
            thread_ids.push(thread_id);
        }
    }
    if ids.is_empty() {
        return Err("任务不存在或已删除".into());
    }

    // Cancel live runs first and give their loops a brief window to close Pi sessions cleanly.
    let mut cancel_requested = Vec::new();
    if let Ok(map) = live_map().lock() {
        for id in &ids {
            if map.get(id).map(|l| l.running).unwrap_or(false) {
                cancel_requested.push(id.clone());
            }
        }
    }
    if !cancel_requested.is_empty() {
        if let Ok(mut set) = cancel_set().lock() {
            for id in &cancel_requested {
                set.insert(id.clone());
            }
        }
        for id in &ids {
            release_approvals_for_run(id);
            release_questions_for_run(id);
            release_plans_for_run(id);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            let any_running = live_map()
                .lock()
                .map(|map| {
                    cancel_requested
                        .iter()
                        .any(|id| map.get(id).map(|l| l.running).unwrap_or(false))
                })
                .unwrap_or(false);
            if !any_running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    // A different desktop may still be prompting or compacting this thread.
    let _leases = thread_ids
        .iter()
        .map(|id| crate::services::agent_session::acquire_session_lease(data_dir, id))
        .collect::<Result<Vec<_>, _>>()?;
    let current = forge
        .storage
        .list_runs_for_task(task_id, 100_000)
        .map_err(|e| e.to_string())?;
    if !current
        .iter()
        .map(|(run, _)| run.id.as_str())
        .eq(ids.iter().map(String::as_str))
    {
        return Err("任务已更新，请刷新后重新删除".into());
    }
    let delegated = forge
        .storage
        .thread_missions(task_id)
        .map_err(|e| e.to_string())?;
    let service = mission::service::MissionService::new(&forge);
    for id in &delegated {
        delegation::stop(&service, id)?;
        wait_for_workers(id)?;
    }
    let deleted = forge.storage.delete_runs(&ids).map_err(|e| e.to_string())?;
    for id in &delegated {
        service.invalidate_cache(id);
        remove_mission_sessions(data_dir, id);
    }
    if let Ok(mut map) = live_map().lock() {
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
        release_questions_for_run(id);
        release_plans_for_run(id);
    }

    // Best-effort cleanup of persisted Pi sessions, staged attachments, per-conversation policy and undo backups.
    let sessions_dir = data_dir.join("sessions");
    let attachments_dir = data_dir.join("attachments");
    let policies_dir = data_dir.join("policies");
    let checkpoints_dir = data_dir.join("checkpoints");
    let approvals_dir = data_dir.join("approvals");
    for id in std::iter::once(task_id.to_string())
        .chain(ids.iter().cloned())
        .chain(thread_ids.iter().cloned())
    {
        remove_data_entry(&sessions_dir, &format!("session-{id}"));
        remove_data_entry(&attachments_dir, &id);
        remove_data_entry(&policies_dir, &format!("{id}.json"));
        remove_data_entry(&checkpoints_dir, &id);
        remove_data_entry(&approvals_dir, &format!("{id}.json"));
    }
    Ok(json!({"ok": true, "deleted": deleted, "taskId": task_id}).to_string())
}

/// Deletes a team mission even while it is running: cancels execution, releases gates, removes data.
pub(crate) fn delete_mission_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = params
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "id is required".to_string())?;
    let forge = forge_for(data_dir)?;
    let svc = mission::service::MissionService::new(&forge);
    if !forge
        .storage
        .mission_threads(&[id])
        .map_err(|e| e.to_string())?
        .is_empty()
    {
        return Err("manage this execution through its conversation".into());
    }
    // Mark cancelled first so in-flight workers/planners/reviewers abort on their next tick.
    if let Ok(st) = svc.load_state(id) {
        if !matches!(st.status.as_str(), "completed" | "failed" | "cancelled") {
            let _ = svc.execute(
                id,
                mission::decide::Command::Cancel {
                    reason: Some("deleted by user".into()),
                },
                "user",
                None,
            );
        }
    }
    wait_for_workers(id)?;
    let deleted = forge
        .storage
        .mission_delete(id)
        .map_err(|e| e.to_string())?;
    if !deleted {
        return Err("团队任务不存在或已删除".into());
    }
    svc.invalidate_cache(id);
    remove_mission_sessions(data_dir, id);
    Ok(json!({ "ok": true, "deleted": deleted }).to_string())
}

pub(crate) fn wait_for_workers(id: &str) -> Result<(), String> {
    mission::approval::release_for_mission(id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while mission::runner::active_worker_count(id) > 0 {
        if std::time::Instant::now() >= deadline {
            return Err("workers are still stopping; retry deletion".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    mission::approval::release_for_mission(id);
    Ok(())
}

pub(crate) fn remove_mission_sessions(data_dir: &Path, id: &str) {
    let session_prefix = format!("mission-{id}-");
    let sessions_dir = data_dir.join("sessions");
    if let Ok(entries) = std::fs::read_dir(&sessions_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == format!("session-{id}") || name.starts_with(&session_prefix) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Resolves the project root and checkpoint directory for a finished run.
pub(crate) fn resolve_run_checkpoint(
    data_dir: &Path,
    run_id: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let forge = forge_for(data_dir)?;
    let run = forge
        .storage
        .get_run(run_id)
        .map_err(|e| e.to_string())?
        .ok_or("运行记录不存在")?;
    if let Ok(map) = live_map().lock() {
        if map.get(run_id).map(|l| l.running).unwrap_or(false) {
            return Err("任务正在执行，不能修改文件".into());
        }
    }
    let project = forge
        .projects
        .project_for_workspace(run.project_id.as_str())
        .map_err(|e| e.to_string())?;
    let root =
        std::fs::canonicalize(&project.root).map_err(|e| format!("无法打开项目目录: {e}"))?;
    let run_dir = data_dir.join("checkpoints").join(run_id);
    Ok((root, run_dir))
}

/// Restores every file changed by one run (or only `paths`) from the pre-edit backups
/// captured by the tool gateway.
pub(crate) fn undo_run_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let run_id = params
        .get("runId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing runId")?;
    if !is_safe_id(run_id) {
        return Err("invalid runId".into());
    }
    let wanted: Option<std::collections::HashSet<String>> = match params.get("paths") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            let mut set = std::collections::HashSet::new();
            for item in items {
                let rel = item.as_str().ok_or("invalid paths")?;
                if rel.is_empty()
                    || Path::new(rel).is_absolute()
                    || rel
                        .split('/')
                        .any(|c| c.is_empty() || c == "." || c == "..")
                {
                    return Err("invalid paths".into());
                }
                set.insert(rel.to_string());
            }
            if set.is_empty() {
                return Err("missing paths".into());
            }
            Some(set)
        }
        Some(_) => return Err("invalid paths".into()),
    };
    let (root, run_dir) = resolve_run_checkpoint(data_dir, run_id)?;
    let manifest_text = std::fs::read_to_string(run_dir.join("manifest.json"))
        .map_err(|_| "这轮修改没有可撤销的备份")?;
    let entries: Vec<Value> =
        serde_json::from_str(&manifest_text).map_err(|e| format!("撤销清单损坏: {e}"))?;
    let mut restored = 0usize;
    let mut removed = 0usize;
    let mut matched = 0usize;
    let mut remaining: Vec<Value> = Vec::new();
    for entry in &entries {
        let Some(rel) = entry.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(wanted) = &wanted {
            if !wanted.contains(rel) {
                remaining.push(entry.clone());
                continue;
            }
        }
        if rel.is_empty()
            || Path::new(rel).is_absolute()
            || rel.split('/').any(|c| c.is_empty() || c == "..")
        {
            continue;
        }
        let target = root.join(rel);
        if !target.starts_with(&root) {
            continue;
        }
        if entry
            .get("existed")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let Ok(bytes) = std::fs::read(run_dir.join("files").join(rel)) else {
                if wanted.is_some() {
                    remaining.push(entry.clone());
                }
                continue;
            };
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
            restored += 1;
        } else if target.exists() {
            std::fs::remove_file(&target).map_err(|e| e.to_string())?;
            removed += 1;
        }
        crate::project::file_changed(data_dir, &root, rel);
        matched += 1;
        if wanted.is_some() {
            let _ = std::fs::remove_file(run_dir.join("files").join(rel));
        }
    }
    let remaining_count = if wanted.is_some() {
        if matched == 0 {
            return Err("没有找到对应文件的备份".into());
        }
        if remaining.is_empty() {
            let _ = std::fs::remove_dir_all(&run_dir);
        } else {
            let manifest = serde_json::to_string(&remaining).map_err(|e| e.to_string())?;
            std::fs::write(run_dir.join("manifest.json"), manifest).map_err(|e| e.to_string())?;
        }
        remaining.len()
    } else {
        let _ = std::fs::remove_dir_all(&run_dir);
        0
    };
    Ok(
        json!({"ok": true, "restored": restored, "removed": removed, "remaining": remaining_count})
            .to_string(),
    )
}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;

/// Unified task view across ordinary chat runs and Mission team tasks.
/// Group linked work under the owning thread. Keep standalone history addressable.
pub(crate) fn unified_tasks_json(
    forge: &std::sync::Arc<Forge>,
    project_id: Option<&str>,
) -> Result<Vec<Value>, String> {
    let mut out: Vec<Value> = Vec::new();
    let runs = list_runs_json(forge)?;
    let mut groups: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    for r in runs {
        if let Some(pid) = project_id {
            if r.get("projectId").and_then(|v| v.as_str()) != Some(pid) {
                continue;
            }
        }
        let key = r
            .get("threadId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| r.get("id").and_then(|v| v.as_str()))
            .unwrap_or_default()
            .to_string();
        groups.entry(key).or_default().push(r);
    }
    for (id, mut list) in groups {
        list.sort_by_key(|r| r.get("createdAt").and_then(|v| v.as_i64()).unwrap_or(0));
        let first = &list[0];
        let latest = list.last().unwrap();
        out.push(json!({
            "id": id,
            "kind": "chat",
            "projectId": latest.get("projectId").cloned().unwrap_or(Value::Null),
            "project": latest.get("project").cloned().unwrap_or(Value::Null),
            "title": first.get("request").cloned().unwrap_or(Value::Null),
            "status": latest.get("status").cloned().unwrap_or(Value::Null),
            "strategy": latest.get("strategy").cloned().unwrap_or(Value::Null),
            "createdAt": first.get("createdAt").cloned().unwrap_or(Value::Null),
            "updatedAt": latest.get("updatedAt").cloned().unwrap_or(Value::Null),
            "runCount": list.len(),
            "latestRunId": latest.get("id").cloned().unwrap_or(Value::Null),
        }));
    }
    let missions = crate::mission::api::list_json(forge, project_id, 200)?;
    if let Some(arr) = missions.as_array() {
        for m in arr {
            if let Some(thread) = m["threadId"].as_str() {
                if let Some(parent) = out.iter_mut().find(|row| {
                    row["id"] == thread
                        && row["projectId"] == m["projectId"]
                        && row["latestRunId"] == m["runId"]
                }) {
                    parent["missionId"] = m["id"].clone();
                    if !mission::state::is_terminal(m["status"].as_str().unwrap_or_default()) {
                        parent["status"] = m["status"].clone();
                        parent["attention"] = m["attention"].clone();
                    }
                    if m["updatedAt"].as_i64() > parent["updatedAt"].as_i64() {
                        parent["updatedAt"] = m["updatedAt"].clone();
                    }
                }
                continue;
            }
            out.push(json!({
                "id": m.get("id").cloned().unwrap_or(Value::Null),
                "kind": "mission",
                "projectId": m.get("projectId").cloned().unwrap_or(Value::Null),
                "project": Value::Null,
                "title": m.get("title").cloned().unwrap_or(Value::Null),
                "objective": m.get("objective").cloned().unwrap_or(Value::Null),
                "status": m.get("status").cloned().unwrap_or(Value::Null),
                "pipeline": m.get("pipeline").cloned().unwrap_or(Value::Null),
                "autonomy": m.get("autonomy").cloned().unwrap_or(Value::Null),
                "createdAt": m.get("createdAt").cloned().unwrap_or(Value::Null),
                "updatedAt": m.get("updatedAt").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    out.sort_by(|a, b| {
        b.get("updatedAt")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .cmp(&a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0))
    });
    Ok(out)
}
