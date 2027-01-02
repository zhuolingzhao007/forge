//! Manual context compaction for an idle chat task: restores the thread's persisted
//! Pi session, summarizes older history via `session.compact`, and records the
//! compaction marker so the timeline shows what happened.

use crate::{has_session_files, truncate_chars};
use crate::host_runtime::{forge_for, shared_runtime};
use crate::ui_live::live_map;
use crate::ui_settings::{load_ui_settings, valid_thinking_level};
use forge_application::Forge;
use forge_protocol::runtime::SessionPersistence;
use forge_store::NewEvent;
use serde_json::{Value, json};
use std::path::Path;

fn latest_model_ref(forge: &Forge, run_ids: &[String]) -> Option<forge_protocol::runtime::ModelRef> {
    for id in run_ids {
        let Ok((_, Some(event), _)) = forge.storage.run_detail_transcript(id) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) else { continue };
        let Some(model) = v.get("modelRef") else { continue };
        let provider = model["provider"].as_str().unwrap_or("");
        let model_id = model["id"].as_str().unwrap_or("");
        if !provider.is_empty() && !model_id.is_empty() {
            return Some(forge_protocol::runtime::ModelRef { provider: provider.into(), id: model_id.into() });
        }
    }
    None
}

pub(crate) async fn compact_thread_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let thread_id = params
        .get("threadId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing threadId")?;
    if !crate::tasks::is_safe_id(thread_id) {
        return Err("invalid threadId".into());
    }
    let instructions = params
        .get("instructions")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, 2000));

    let _session_lease = crate::services::agent_session::acquire_session_lease(data_dir, thread_id)?;
    let forge = forge_for(data_dir)?;
    let entries = forge
        .storage
        .list_runs_for_task(thread_id, 100_000)
        .map_err(|e| e.to_string())?;
    let Some((latest_run, _)) = entries.first() else {
        return Err("任务不存在或已删除".into());
    };
    let run_ids: Vec<String> = entries.iter().map(|(run, _)| run.id.to_string()).collect();
    if let Ok(map) = live_map().lock() {
        if run_ids.iter().any(|id| map.get(id).map(|l| l.running).unwrap_or(false)) {
            return Err("任务正在执行，请等待完成后再压缩上下文".into());
        }
    }
    let project = forge
        .projects
        .project_for_workspace(latest_run.project_id.as_str())
        .map_err(|e| e.to_string())?;
    let session_id = format!("session-{thread_id}");
    let session_dir = data_dir.join("sessions").join(&session_id);
    if !has_session_files(&session_dir) {
        return Err("这个任务还没有可压缩的会话记录".into());
    }
    let settings = load_ui_settings(data_dir);
    let thinking_level = settings
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into());
    let model = latest_model_ref(&forge, &run_ids);
    let runtime = shared_runtime(data_dir).await?;
    let spec = crate::services::agent_session::SessionSpec {
        session_id: session_id.clone(),
        workspace_id: "workspace-local".into(),
        cwd: project.root.clone(),
        system_prompt: "You compact an existing conversation history into a concise summary.".into(),
        model,
        thinking_level: Some(thinking_level),
        skills: vec![],
        tools: vec![],
        custom_tools: vec![],
        persistence: Some(SessionPersistence {
            mode: "persistent".into(),
            directory: Some(session_dir.to_string_lossy().into_owned()),
            restore: true,
        }),
    };
    runtime
        .create_session(spec.into_params())
        .await
        .map_err(|e| e.to_string())?;
    let compacted = runtime.compact_session(&session_id, instructions.as_deref()).await;
    if compacted.is_err() {
        let _ = runtime.abort(&session_id).await;
    }
    let close_result = runtime.close_session(&session_id).await;
    if let Err(err) = close_result {
        return Err(format!("failed to close session {session_id}: {err}"));
    }
    let result = compacted.map_err(|e| e.to_string())?;
    let summary = result.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let tokens_before = result.get("tokensBefore").and_then(|v| v.as_u64()).unwrap_or(0);
    let context_usage = result.get("contextUsage").filter(|v| v.is_object()).cloned();
    let segment = json!({
        "type": "compaction",
        "reason": "manual",
        "tokensBefore": tokens_before,
        "summary": summary,
        "aborted": false,
        "errorMessage": Value::Null,
        "done": true,
    });
    let payload = json!({"segment": segment, "contextUsage": context_usage});
    forge.storage.append_event(NewEvent {
        project_id: Some(latest_run.project_id.to_string()),
        run_id: Some(latest_run.id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "thread.compacted".into(),
        payload_json: payload.to_string(),
    }).map_err(|err| format!("压缩已完成，记录保存失败: {err}"))?;
    Ok(json!({
        "ok": true,
        "summary": summary,
        "tokensBefore": tokens_before,
        "contextUsage": context_usage,
        "reason": "manual",
    })
    .to_string())
}
