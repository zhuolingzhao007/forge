//! Manual context compaction for an idle chat task: restores the thread's persisted
//! Pi session, summarizes older history via `session.compact`, and records the
//! compaction marker so the timeline shows what happened.

use super::*;

fn latest_model_ref(forge: &Forge, run_ids: &[String]) -> Option<forge_protocol::runtime::ModelRef> {
    for id in run_ids {
        let Ok(events) = forge.runs.events(id, 0, 500) else { continue };
        for event in events.iter().rev() {
            if event.event_type != "agent.transcript" {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) else { continue };
            let Some(mr) = v.get("modelRef").filter(|x| x.is_object()) else { continue };
            let provider = mr.get("provider").and_then(|x| x.as_str()).unwrap_or("");
            let model_id = mr.get("id").and_then(|x| x.as_str()).unwrap_or("");
            if !provider.is_empty() && !model_id.is_empty() {
                return Some(forge_protocol::runtime::ModelRef { provider: provider.into(), id: model_id.into() });
            }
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
        .list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|p| p.id.as_str() == latest_run.project_id.as_str())
        .ok_or("找不到任务对应的项目")?;
    let session_id = format!("session-{thread_id}");
    let session_dir = data_dir.join("sessions").join(&session_id);
    if !has_session_files(&session_dir) {
        return Err("这个任务还没有可压缩的会话记录".into());
    }
    let mut session_lease =
        crate::services::agent_session::acquire_session_lease(data_dir, &session_id)?;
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
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(latest_run.project_id.to_string()),
        run_id: Some(latest_run.id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "thread.compacted".into(),
        payload_json: payload.to_string(),
    });
    session_lease.release();
    Ok(json!({
        "ok": true,
        "summary": summary,
        "tokensBefore": tokens_before,
        "contextUsage": context_usage,
        "reason": "manual",
    })
    .to_string())
}
