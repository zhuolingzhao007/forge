use crate::{
    attachments, delegation, has_session_files, project, skills, summarize_args, truncate_chars,
};
use crate::host_runtime::{forge_for, tokio_rt};
use crate::tasks::transcript_thread_id;
use crate::ui_live::{LiveRun, live_map};
use crate::ui_settings::{
    default_or_thread_policy, load_thread_policy, load_ui_settings, save_thread_policy,
    valid_approval_policy, valid_thinking_level,
};
use forge_application::Forge;
use forge_domain::VerificationLevel;
use forge_observability::build_run_report;
use forge_tools::PluginTools;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use forge_protocol::desktop::{ExecutionMode, RunRequest, RunResponse};
pub(crate) use crate::instructions::{
    extract_relevant_paths, nested_instruction_index, project_instruction_items_for,
    workspace_instruction_files, workspace_instruction_files_for,
};
pub(crate) fn start_run(data_dir: &Path, request: RunRequest) -> Result<String, String> {
    let workspace = request.workspace;
    let raw_prompt = request.prompt.trim();
    let incoming = attachments::parse_attachments(request.attachments.unwrap_or_default())?;
    if raw_prompt.is_empty() && incoming.is_empty() {
        return Err("prompt is empty".into());
    }
    let prompt = if raw_prompt.is_empty() { "请查看并处理我上传的附件。" } else { raw_prompt }.to_string();
    let mut selected_skills = Vec::new();
    for skill in request.skills.unwrap_or_default() {
        let id = skill.trim();
        if !id.is_empty() && !selected_skills.iter().any(|existing| existing == id) {
            selected_skills.push(id.to_string());
            if selected_skills.len() > 8 {
                return Err("一次最多选择 8 个技能".into());
            }
        }
    }
    let context_prefix = request.context_prefix.as_deref().unwrap_or_default().trim();
    if context_prefix.chars().count() > 8000 {
        return Err("contextPrefix 不能超过 8000 个字符".into());
    }
    let requested_thread = request.thread_id.filter(|s| !s.is_empty());
    if let Some(thread_id) = &requested_thread {
        if !crate::tasks::is_safe_id(thread_id) {
            return Err("invalid threadId".into());
        }
    }
    let mut model = request.model.map(|m| (m.provider, m.id));
    let mut requested_agent: Option<String> = request.agent.as_deref().map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(*s, "auto" | "default"))
        .map(str::to_string);
    let settings = load_ui_settings(data_dir);
    let plugins = PluginTools::load(data_dir);
    if let Some(raw) = request.thinking_level.as_deref() {
        if !valid_thinking_level(raw) {
            return Err(format!("无效的思考程度: {raw}"));
        }
    }
    let requested_policy = request.approval_policy;
    if let Some(policy) = &requested_policy {
        if !valid_approval_policy(policy) {
            return Err(format!("无效的审批策略: {policy}"));
        }
    }
    let forge = forge_for(data_dir)?;
    let project = project::resolve(&forge, request.project_id.as_deref(), Some(&workspace))?;
    let lane = match &requested_thread {
        Some(t) => forge
            .storage
            .agent_chat_lane_for_thread(t)
            .map_err(|e| e.to_string())?,
        None => None,
    };
    if let Some(lane) = &lane {
        if lane.project_id != project.id.to_string() {
            return Err("该对话角色车道属于另一个项目".into());
        }
        requested_agent = Some(lane.agent_id.clone());
    }
    if !selected_skills.is_empty() {
        let registry =
            skills::load_registry_for_project(data_dir, Some(project.id.as_str())).unwrap_or_default();
        for id in &selected_skills {
            if registry.get(id).is_none() {
                return Err(format!("技能不存在: {id}"));
            }
        }
    }
    let agent = match requested_agent.as_deref() {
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
    let role_thinking_policy = agent
        .as_ref()
        .and_then(|rev| rev.thinking_level.as_deref())
        .map(|lvl| json!({"thinkingLevel": lvl}));
    let thinking_level = crate::services::profile::resolve_thinking_with(
        &settings, role_thinking_policy.as_ref(), request.thinking_level.as_deref(),
    );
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
    let turn = forge_application::PreparedTurn::new(&project, &prompt, requested_thread);
    let run_id = turn.run_id().to_string();
    let thread_id = turn.thread_id().to_string();
    let session_id = turn.session_id().to_string();
    let session_lease = crate::services::agent_session::acquire_session_lease(data_dir, &thread_id)?;
    if forge.storage.list_runs_for_task(&thread_id, 1).map_err(|e| e.to_string())?
        .iter().any(|(run, _)| run.project_id != project.id) {
        return Err("该对话属于另一个项目".into());
    }
    let requested_mode = if lane.is_some() {
        match request.execution_mode {
            None | Some(ExecutionMode::Auto) => ExecutionMode::Single,
            Some(m) => m,
        }
    } else {
        request.execution_mode.unwrap_or(ExecutionMode::Auto)
    };
    let mode = delegation::validate(
        &forge,
        requested_mode,
        project.id.as_str(),
        &thread_id,
        request.plan_source.as_ref(),
        agent.as_ref(),
    )?;
    let mut options = json!({
        "projectId": project.id,
        "pipeline": request.pipeline,
        "confirmMode": request.confirm_mode,
    });
    if mode != ExecutionMode::Single {
        delegation::configure(&forge, &settings, &mut options)?;
    }
    let role_readonly = agent
        .as_ref()
        .is_some_and(|rev| rev.role_write == Some(forge_domain::RoleWriteMode::ReadOnly));
    let approval_policy = if role_readonly {
        "readonly".to_string()
    } else {
        if let Some(policy) = &requested_policy {
            save_thread_policy(data_dir, &thread_id, policy)?;
            policy.clone()
        } else {
            default_or_thread_policy(data_dir, &thread_id)
        }
    };
    let staged = attachments::stage_attachments(data_dir, &run_id, &incoming).inspect_err(|_| {
        crate::tasks::remove_data_entry(&data_dir.join("attachments"), &run_id);
    })?;
    let model_prompt = if context_prefix.is_empty() {
        format!("{prompt}{}", staged.suffix)
    } else {
        format!(
            "[Forked conversation context — background only, do not repeat it]\n{context_prefix}\n\n[Current user request]\n{prompt}{}",
            staged.suffix
        )
    };
    let session_dir = data_dir.join("sessions").join(&session_id);
    let restore = has_session_files(&session_dir);
    let recovery_payload = json!({
        "workspace": project.root,
        "provider": model.as_ref().map(|(provider, _)| provider),
        "model": model.as_ref().map(|(_, id)| id),
        "system_prompt": "",
        "read_only": approval_policy == "readonly",
        "ask": approval_policy == "ask",
        "plugins": plugins.enabled_ids(),
        "worktree": false,
        "verify": null,
        "mission": null,
        "agent": agent_id_value,
        "conversation": null,
        "prompt": prompt,
        "base_revision": null,
        "start_snapshot_id": null,
        "runtime_bundle_id": null,
    });
    let execution = turn.start(&forge, &recovery_payload).map_err(|err| {
        crate::tasks::remove_data_entry(&data_dir.join("attachments"), &run_id);
        err.to_string()
    })?;
    {
        let mut map = live_map().lock().unwrap_or_else(|e| e.into_inner());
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
    crate::ui_sync::runs_changed();
    let response = serde_json::to_string(&RunResponse {
        run_id: run_id.clone(),
        thread_id: thread_id.clone(),
        session_id: session_id.clone(),
    })
    .map_err(|e| e.to_string())?;
    let mut policy = options["policy"].take();
    if mode != ExecutionMode::Single {
        policy["model"] = json!(model.as_ref().map(|(p, id)| format!("{p}::{id}")));
        policy["thinkingLevel"] = json!(thinking_level);
        policy["approvalPolicy"] = json!(approval_policy);
        policy["agent"] = json!(agent_id_value);
        policy["skills"] = json!(selected_skills);
        policy["attachmentRunId"] = json!(run_id);
        policy["attachments"] = Value::Array(
            incoming
                .iter()
                .zip(staged.meta.iter())
                .map(|(file, meta)| {
                    let mut preview = meta.clone();
                    if file.kind == "file" {
                        if let Ok(text) = std::str::from_utf8(&file.bytes) {
                            preview["text"] = json!(truncate_chars(text, 4000));
                        }
                    }
                    preview
                })
                .collect(),
        );
        if !context_prefix.is_empty() {
            policy["forkContext"] = json!(context_prefix);
        }
        if let Some(revision) = &agent {
            let available = forge_tools::session_tool_names(&plugins);
            let refs: Vec<&str> = available.iter().map(String::as_str).collect();
            let tools = forge_application::resolve_agent_tools(revision, &refs);
            policy["agentTools"] = json!(tools.tools);
        }
    }
    let handoff = forge_mission::delegation::DelegationRequest {
        project: project.id.to_string(),
        thread: thread_id.clone(),
        objective: prompt.clone(),
        mode,
        pipeline: options["pipeline"].as_str().map(str::to_owned),
        policy,
    };
    let input = crate::chat_run::ChatInput {
        handoff,
        plan_source: request.plan_source,
        project_id: project.id.to_string(),
        thread_id,
        session_id,
        workspace: PathBuf::from(&project.root),
        prompt,
        model_prompt,
        model,
        restore,
        images: staged.images,
        attachment_meta: staged.meta,
        plugins,
        thinking_level,
        approval_policy,
        agent,
        selected_skills,
    };
    tokio_rt().spawn(crate::chat_run::run_agent_background(forge, execution, input, session_lease));
    Ok(response)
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
        if call.success && matches!(call.name.as_str(), "write_file" | "edit_file" | "replace_symbol_body") {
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

    let mission_id = forge
        .storage
        .mission_for_run(run_id)
        .map_err(|e| e.to_string())?;
    let plan = if let Some((revision, json_text)) = plan_raw {
        let parsed: Value = serde_json::from_str(&json_text).unwrap_or(Value::Null);
        let delegated = forge
            .storage
            .delegated_plan(run_id, revision)
            .map_err(|e| e.to_string())?;
        Some(json!({"revision": revision, "plan": parsed, "delegated": delegated}))
    } else {
        None
    };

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
            "missionId": mission_id,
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
    let id = params.get("projectId").or_else(|| params.get("project_id")).and_then(Value::as_str);
    let project = project::resolve(&forge, id, Some(&workspace))?;
    let root = PathBuf::from(&project.root);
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
                if call.success && matches!(call.name.as_str(), "write_file" | "edit_file" | "replace_symbol_body") {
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
    let verification = forge.verification.as_ref().clone()
        .with_codegraph(forge.workspace_graph(&project).map_err(|e|e.to_string())?);
    let plan = verification.plan(&root, level, &changed).map_err(|e| e.to_string())?;
    let root_c = root.clone();
    let pid = project.id.to_string();
    let rid = run_id.clone();
    let level_label = plan.level.as_str().to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    tokio_rt().spawn(async move {
        let outcome = verification.execute(&root_c, &plan, Some(&pid), Some(&rid)).await;
        let msg = match outcome {
            Ok(result) => serde_json::to_value(&result).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.send(msg);
    });
    let result = rx.recv().map_err(|e| e.to_string())??;
    Ok(json!({"ok": true, "level": level_label, "result": result}).to_string())
}
