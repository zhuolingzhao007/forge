use super::*;
use forge_knowledge::MemoryBriefOptions;

pub(crate) use crate::instructions::{
    extract_relevant_paths, nested_instruction_index, normalize_relevant_path,
    project_instruction_items, project_instruction_items_for, smart_compress_rules,
    workspace_instruction_files, workspace_instruction_files_for, workspace_instructions,
    INSTRUCTION_FILES, MAX_INSTRUCTION_FILE_CHARS, MAX_INSTRUCTION_TOTAL_CHARS,
    MAX_NESTED_FILE_CHARS, MAX_NESTED_TOTAL_CHARS,
};

pub(crate) fn start_run(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
    let raw_prompt = params.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let incoming = attachments::parse_attachments(params.get("attachments"))?;
    if raw_prompt.is_empty() && incoming.is_empty() {
        return Err("prompt is empty".into());
    }
    let prompt = if raw_prompt.is_empty() { "请查看并处理我上传的附件。".to_string() } else { raw_prompt };
    let selected_skills: Vec<String> = params
        .get("skills")
        .and_then(|v| v.as_array())
        .map(|list| {
            let mut out: Vec<String> = Vec::new();
            for item in list {
                if let Some(id) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if !out.iter().any(|x| x == id) {
                        out.push(id.to_string());
                    }
                }
            }
            out
        })
        .unwrap_or_default();
    if selected_skills.len() > 8 {
        return Err("一次最多选择 8 个技能".into());
    }
    let context_prefix = params
        .get("contextPrefix")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if context_prefix.chars().count() > 8000 {
        return Err("contextPrefix 不能超过 8000 个字符".into());
    }
    let requested_thread = params
        .get("threadId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(thread_id) = &requested_thread {
        if !crate::tasks::is_safe_id(thread_id) {
            return Err("invalid threadId".into());
        }
    }
    let mut model = params.get("model").and_then(|m| {
        let provider = m.get("provider")?.as_str()?.to_string();
        let id = m.get("id")?.as_str()?.to_string();
        Some((provider, id))
    });
    let requested_agent = params
        .get("agent")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(*s, "auto" | "default"))
        .map(str::to_string);
    let settings = load_ui_settings(data_dir);
    let context_mode = settings.context_mode.unwrap_or(false);
    if let Some(raw) = params.get("thinkingLevel").and_then(|v| v.as_str()) {
        if !valid_thinking_level(raw) {
            return Err(format!("无效的思考程度: {raw}"));
        }
    }
    let thinking_level = crate::services::profile::resolve_thinking_with(
        &settings,
        None,
        params.get("thinkingLevel").and_then(|v| v.as_str()),
    );
    let requested_policy = params
        .get("approvalPolicy")
        .and_then(|v| v.as_str())
        .map(|p| if valid_approval_policy(p) { Ok(p.to_string()) } else { Err(format!("无效的审批策略: {p}")) })
        .transpose()?;
    let forge = forge_for(data_dir)?;
    let project = forge.projects.open_project(&workspace).map_err(|e| e.to_string())?;
    if !selected_skills.is_empty() {
        let registry =
            skills::load_registry_for_project(data_dir, Some(project.id.as_str())).unwrap_or_default();
        for id in &selected_skills {
            if registry.get(id).is_none() {
                return Err(format!("技能不存在: {id}"));
            }
        }
    }
    let agent = match &requested_agent {
        Some(id) => {
            let registry = forge.agents();
            let def = registry.get(id).map_err(|e| e.to_string())?;
            if def.status == forge_domain::AgentDefinitionStatus::Archived {
                return Err(format!("agent 已归档: {}", def.id));
            }
            Some(
                forge
                    .evolution()
                    .agent_revision_for_project(def.id.as_str(), Some(project.id.as_str()))
                    .map_err(|e| e.to_string())?,
            )
        }
        None => None,
    };
    let agent_id_value = agent.as_ref().map(|r| r.agent_id.to_string());
    if model.is_none() {
        if let Some(rev) = &agent {
            if let (Some(provider), Some(model_id)) = (&rev.model_policy.provider, &rev.model_policy.model) {
                if !provider.trim().is_empty()
                    && !model_id.trim().is_empty()
                    && provider != "auto"
                    && model_id != "auto"
                {
                    model = Some((provider.clone(), model_id.clone()));
                }
            }
        }
        if model.is_none() {
            if let Some(raw) = forge.evolution().preferred_default_model() {
                if let Some(allowed) = crate::services::profile::configured_model_ref(&forge.data_dir, &raw) {
                    model = Some((allowed.provider, allowed.id));
                }
            }
        }
    }
    let mut session_lease = if let Some(thread_id) = &requested_thread {
        Some(crate::services::agent_session::acquire_session_lease(
            data_dir,
            &format!("session-{thread_id}"),
        )?)
    } else {
        None
    };
    let mut run = forge
        .runs
        .create_run(&project.id, &prompt, ExecutionStrategy::Focused, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    let thread_id = requested_thread.unwrap_or_else(|| run_id.clone());
    if let Err(err) = forge.storage.set_run_thread_id(&run_id, &thread_id) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
        return Err(err.to_string());
    }
    let approval_policy = if let Some(policy) = requested_policy {
        if let Err(err) = save_thread_policy(data_dir, &thread_id, &policy) {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
        policy
    } else {
        default_or_thread_policy(data_dir, &thread_id)
    };
    let staged = match attachments::stage_attachments(data_dir, &run_id, &incoming) {
        Ok(staged) => staged,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
    };
    let model_prompt = if context_prefix.is_empty() {
        format!("{prompt}{}", staged.suffix)
    } else {
        format!(
            "[Forked conversation context — background only, do not repeat it]\n{context_prefix}\n\n[Current user request]\n{prompt}{}",
            staged.suffix
        )
    };
    let session_id = format!("session-{thread_id}");
    if session_lease.is_none() {
        match crate::services::agent_session::acquire_session_lease(data_dir, &session_id) {
            Ok(lease) => session_lease = Some(lease),
            Err(err) => {
                let _ = forge.runs.transition(&mut run, RunStatus::Failed);
                return Err(err);
            }
        }
    }
    let session_dir = data_dir.join("sessions").join(&session_id);
    let restore = has_session_files(&session_dir);
    let recovery_payload = json!({
        "workspace": project.root.clone(),
        "provider": model.as_ref().map(|(provider, _)| provider.clone()),
        "model": model.as_ref().map(|(_, id)| id.clone()),
        "system_prompt": "",
        "read_only": approval_policy == "readonly",
        "ask": approval_policy == "ask",
        "context_mode": context_mode,
        "worktree": false,
        "verify": null,
        "mission": null,
        "agent": agent_id_value.clone(),
        "conversation": null,
        "prompt": prompt.clone(),
        "base_revision": null,
        "start_snapshot_id": null,
        "runtime_bundle_id": null,
    });
    let recovery = forge.recovery();
    if let Err(err) = recovery.start_run(
        &run_id,
        "run",
        Some(&session_id),
        &project.root,
        None,
        0,
        &recovery_payload,
    ) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
        return Err(err.to_string());
    }
    let owner = format!("pid:{}", std::process::id());
    let lease_guard = match recovery.acquire_lease(
        &run_id,
        &owner,
        Some(std::process::id() as i64),
        30_000,
    ) {
        Ok(guard) => guard,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err.to_string());
        }
    };
    {
        let mut map = live_map().lock().map_err(|e| e.to_string())?;
        if map.len() > 120 {
            let mut finished: Vec<(String, i64)> = map
                .iter()
                .filter(|(_, l)| !l.running)
                .map(|(id, l)| (id.clone(), l.started_at))
                .collect();
            finished.sort_by_key(|(_, started)| *started);
            for (id, _) in finished.into_iter().take(map.len().saturating_sub(100)) {
                map.remove(&id);
            }
        }
        map.insert(run_id.clone(), LiveRun::new(session_id.clone(), thread_id.clone()));
    }
    let data_dir_c = data_dir.to_path_buf();
    let workspace_c = PathBuf::from(workspace);
    let prompt_c = prompt;
    let model_prompt_c = model_prompt;
    let images_c = staged.images;
    let attachment_meta_c = staged.meta;
    let run_id_c = run_id.clone();
    let project_id_c = project.id.to_string();
    let thread_id_c = thread_id.clone();
    let session_id_c = session_id.clone();
    let session_lease = session_lease.expect("session lease acquired above");
    tokio_rt().spawn(async move {
        crate::chat_run::run_agent_background(
            data_dir_c,
            project_id_c,
            run_id_c,
            thread_id_c,
            session_id_c,
            workspace_c,
            prompt_c,
            model_prompt_c,
            model,
            restore,
            images_c,
            attachment_meta_c,
            context_mode,
            thinking_level,
            approval_policy,
            agent,
            selected_skills,
            lease_guard,
            session_lease,
        )
        .await;
    });
    Ok(json!({"runId": run_id, "threadId": thread_id, "sessionId": session_id}).to_string())
}

/// Shared projection of a persisted tool call row for `/events` and `/tool/retry`.
pub(crate) fn tool_call_json(call: &forge_store::ToolCallRecord) -> Value {
    let args: Value = serde_json::from_str(&call.arguments_json).unwrap_or(Value::Null);
    let result: Value = serde_json::from_str(&call.result_json).unwrap_or(Value::Null);
    let output = result
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.get("text"))
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    let diff = result
        .get("metadata")
        .and_then(|m| m.get("diff"))
        .and_then(|d| d.as_str())
        .unwrap_or("")
        .to_string();
    let meta_path = result
        .get("metadata")
        .and_then(|m| m.get("path"))
        .and_then(|p| p.as_str())
        .map(str::to_string);
    let arg_path = args.get("path").and_then(|p| p.as_str()).map(str::to_string);
    let path = meta_path.or(arg_path);
    let error = result
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    let diff_truncated = diff.chars().count() > 4000 || call.result_json.ends_with("…(truncated)");
    json!({
        "id": call.id,
        "toolCallId": call.tool_call_id,
        "name": call.name,
        "argSummary": summarize_args(&call.name, &args),
        "args": args,
        "success": call.success,
        "durationMs": call.duration_ms,
        "createdAt": call.created_at,
        "output": truncate_chars(&output, 1500),
        "diff": truncate_chars(&diff, 4000),
        "diffTruncated": diff_truncated,
        "path": path,
        "error": error,
    })
}

pub(crate) fn events_json(forge: &Forge, run_id: &str) -> Result<String, String> {
    let events = forge.runs.events(run_id, 0, 500).map_err(|e| e.to_string())?;
    let report = build_run_report(&forge.storage, run_id).ok();
    let calls = forge.storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let (run, latest_transcript, compactions) = forge
        .storage
        .run_detail_transcript(run_id)
        .map_err(|e| e.to_string())?;
    let verification_raw = forge.storage.list_verification_results(run_id).map_err(|e| e.to_string())?;
    let plan_raw = forge.storage.latest_plan_revision(run_id).ok().flatten();

    let mut transcript = String::new();
    let mut transcript_error: Option<String> = None;
    let mut usage: Option<Value> = None;
    let mut model = String::new();
    let mut model_ref: Option<Value> = None;
    let mut thinking_level: Option<String> = None;
    let mut agent_id: Option<String> = None;
    let mut thread_id: Option<String> = None;
    let mut attachments: Vec<Value> = Vec::new();
    let mut skills: Vec<String> = Vec::new();
    let mut selected_skills: Vec<String> = Vec::new();
    let mut segments: Vec<Value> = Vec::new();
    let mut context_usage: Option<Value> = None;
    if let Some(event) = &latest_transcript {
        if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
            if let Some(t) = v.get("text").and_then(|x| x.as_str()) {
                transcript = t.to_string();
            }
            if let Some(arr) = v.get("segments").and_then(|x| x.as_array()) {
                segments = arr.clone();
            }
            if let Some(tid) = transcript_thread_id(&v) {
                thread_id = Some(tid);
            }
            if let Some(u) = v.get("usage") {
                usage = Some(u.clone());
            }
            if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
                model = m.to_string();
            }
            if let Some(mr) = v.get("modelRef").filter(|x| x.is_object()) {
                model_ref = Some(mr.clone());
            }
            if let Some(t) = v.get("thinkingLevel").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                thinking_level = Some(t.to_string());
            }
            if let Some(a) = v.get("agentId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                agent_id = Some(a.to_string());
            }
            if let Some(arr) = v.get("attachments").and_then(|x| x.as_array()) {
                attachments = arr.clone();
            }
            if let Some(arr) = v.get("skills").and_then(|x| x.as_array()) {
                skills = arr.iter().filter_map(|s| s.as_str()).map(str::to_string).collect();
            }
            if let Some(arr) = v.get("selectedSkills").and_then(|x| x.as_array()) {
                selected_skills = arr.iter().filter_map(|s| s.as_str()).map(str::to_string).collect();
            }
            if let Some(cu) = v.get("contextUsage").filter(|x| x.is_object()) {
                context_usage = Some(cu.clone());
            }
            transcript_error = v.get("error").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
        }
    }
    for event in &compactions {
        if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
            if let Some(segment) = v.get("segment") {
                segments.push(segment.clone());
            }
            if let Some(cu) = v.get("contextUsage").filter(|x| x.is_object()) {
                context_usage = Some(cu.clone());
            }
        }
    }

    let mut files: Vec<Value> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    for call in &calls {
        let item = tool_call_json(call);
        if call.success && matches!(call.name.as_str(), "write_file" | "edit_file") {
            if let Some(path) = item.get("path").and_then(|p| p.as_str()) {
                if seen_files.insert(path.to_string()) {
                    files.push(json!({"path": path, "tool": call.name}));
                }
            }
        }
        tool_calls.push(item);
    }

    let verification: Vec<Value> = verification_raw
        .iter()
        .map(|(outcome, level, result_json)| {
            let parsed: Value = serde_json::from_str(result_json).unwrap_or(Value::Null);
            json!({"outcome": outcome, "level": level, "result": parsed})
        })
        .collect();

    let plan = plan_raw.map(|(rev, json_text)| {
        let parsed: Value = serde_json::from_str(&json_text).unwrap_or(Value::Null);
        json!({"revision": rev, "plan": parsed})
    });

    let run_json = match run {
        Some(r) => json!({
            "id": r.id, "projectId": r.project_id, "request": r.request,
            "status": r.status.as_str(), "strategy": r.strategy.as_str(),
            "createdAt": r.created_at, "updatedAt": r.updated_at,
            "transcript": transcript,
            "transcriptError": transcript_error,
            "usage": usage,
            "model": model,
            "threadId": thread_id.clone(),
        }),
        None => Value::Null,
    };
    let policy_thread = forge
        .storage
        .get_run_thread_id(run_id)
        .ok()
        .flatten()
        .or_else(|| thread_id.clone())
        .unwrap_or_else(|| run_id.to_string());
    let approval_policy = load_thread_policy(&forge.data_dir, &policy_thread);
    let default_thinking = load_ui_settings(&forge.data_dir)
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into());
    let event_list: Vec<Value> = events
        .iter()
        .map(|e| json!({"seq": e.seq, "type": e.event_type, "createdAt": e.created_at}))
        .collect();
    Ok(json!({
        "run": run_json,
        "events": event_list,
        "report": report,
        "toolCalls": tool_calls,
        "files": files,
        "verification": verification,
        "plan": plan,
        "attachments": attachments,
        "transcript": transcript,
        "segments": segments,
        "threadId": thread_id,
        "usage": usage,
        "contextUsage": context_usage,
        "model": model,
        "modelRef": model_ref,
        "skills": skills,
        "selectedSkills": selected_skills,
        "thinkingLevel": thinking_level.unwrap_or(default_thinking),
        "approvalPolicy": approval_policy,
        "agentId": agent_id,
    })
    .to_string())
}

pub(crate) fn verify(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
    let level_raw = params.get("level").and_then(|v| v.as_str()).unwrap_or("L2");
    let level = VerificationLevel::parse(level_raw).ok_or(format!("invalid level: {level_raw}"))?;
    let run_id = params.get("run_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let forge = forge_for(data_dir)?;
    let root = PathBuf::from(&workspace);
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    if !run_id.is_empty() {
        let run = forge
            .storage
            .get_run(&run_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("run not found: {run_id}"))?;
        if run.project_id.as_str() != project.id.as_str() {
            return Err(format!(
                "run {run_id} does not belong to project {}",
                project.id
            ));
        }
    }
    let mut changed: Vec<String> = Vec::new();
    if !run_id.is_empty() {
        if let Ok(calls) = forge.storage.list_tool_calls(&run_id) {
            for call in calls {
                if call.success && matches!(call.name.as_str(), "write_file" | "edit_file") {
                    if let Ok(v) = serde_json::from_str::<Value>(&call.arguments_json) {
                        if let Some(p) = v.get("path").and_then(|p| p.as_str()) {
                            if !changed.iter().any(|c| c == p) {
                                changed.push(p.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    let plan = forge.verification.plan(&root, level, &changed).map_err(|e| e.to_string())?;
    let forge_c = forge.clone();
    let root_c = root.clone();
    let pid = project.id.to_string();
    let rid = run_id.clone();
    let level_label = plan.level.as_str().to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    tokio_rt().spawn(async move {
        let outcome = forge_c.verification.execute(&root_c, &plan, Some(&pid), Some(&rid)).await;
        let msg = match outcome {
            Ok(result) => serde_json::to_value(&result).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.send(msg);
    });
    let result = rx.recv().map_err(|e| e.to_string())??;
    Ok(json!({"ok": true, "level": level_label, "result": result}).to_string())
}
