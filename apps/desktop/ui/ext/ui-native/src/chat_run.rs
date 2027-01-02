use crate::{
    approvals, delegation, event_field, now_ms, read_u64, record_usage_span, skills,
    summarize_args, truncate_chars,
};
use crate::host_runtime::tool_router;
use crate::ui_live::{
    LiveCompaction, LiveTool, UiApprovalGate, UiQuestionGate, cancel_set, is_cancelled, live_map,
    release_approvals_for_run, release_plans_for_run, release_questions_for_run, update_live,
    usage_json,
};
use crate::ui_settings::load_ui_settings;
use forge_application::Forge;
use forge_context::{ContextItem, assemble_context};
use forge_domain::RunStatus;
use forge_protocol::runtime::{PromptImage, SessionPersistence};
use forge_tools::{PluginTools, ToolGateway, WritePolicy, session_tool_names};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use forge_knowledge::MemoryBriefOptions;

use forge_protocol::desktop::{ExecutionMode, PlanSource};
pub(crate) struct ChatInput {
    pub handoff: forge_mission::delegation::DelegationRequest,
    pub plan_source: Option<PlanSource>,
    pub project_id: String,
    pub thread_id: String,
    pub session_id: String,
    pub workspace: PathBuf,
    pub prompt: String,
    pub model_prompt: String,
    pub model: Option<(String, String)>,
    pub restore: bool,
    pub images: Vec<PromptImage>,
    pub attachment_meta: Vec<Value>,
    pub plugins: Arc<PluginTools>,
    pub thinking_level: String,
    pub approval_policy: String,
    pub agent: Option<forge_domain::AgentRevision>,
    pub selected_skills: Vec<String>,
}

pub(crate) async fn run_agent_background(
    forge: Arc<Forge>,
    execution: forge_application::RunExecution,
    input: ChatInput,
    session_lease: std::fs::File,
) {
    let ChatInput {
        handoff,
        plan_source,
        project_id,
        thread_id,
        session_id,
        workspace,
        prompt,
        mut model_prompt,
        model,
        restore,
        images,
        attachment_meta,
        plugins,
        thinking_level,
        approval_policy,
        agent,
        selected_skills,
    } = input;
    let data_dir = forge.data_dir.clone();
    let run_id = execution.run_id().to_string();
    let mode = handoff.mode;
    let team = Arc::new(delegation::Turn::new(
        forge.clone(),
        execution.fence(),
        handoff,
    ));
    let requested_model = model.clone();
    let agent_id_value = agent.as_ref().map(|r| r.agent_id.to_string());
    let selected_skills_payload = selected_skills.clone();
    let mut used_skills: Vec<String> = Vec::new();
    let mut registered_gateway: Option<Arc<ToolGateway>> = None;
    let result: Result<RunStatus, String> = async {
        let policy = match approval_policy.as_str() {
            "readonly" => WritePolicy::Deny,
            "ask" => WritePolicy::Ask(Arc::new(UiApprovalGate {
                run_id: run_id.clone(),
                data_dir: Some(data_dir.clone()),
                thread_id: Some(thread_id.clone()),
            })),
            _ => WritePolicy::Allow,
        };
        let remembered = approvals::load(&data_dir, &thread_id);
        let sandbox_tier = crate::services::profile::resolve_sandbox_tier(&load_ui_settings(&data_dir));
        let project = forge.projects.project_for_workspace(&project_id).map_err(|e| e.to_string())?;
        if Path::new(&project.root) != workspace { return Err("项目工作目录已变化".into()); }
        let graph = forge.workspace_graph(&project).map_err(|e|e.to_string())?;
        let gateway = Arc::new(
            ToolGateway::new(&workspace, policy)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(forge_domain::RunId::from(run_id.as_str())))
                .with_codegraph(graph.clone())
                .with_plugins(plugins.clone())
                .with_checkpoint_dir(data_dir.join("checkpoints"))
                .with_mcp_dir(data_dir.clone())
                .with_command_allowlist(remembered.command_prefixes.clone())
                .with_action_allowlist(remembered.actions.clone())
                .with_sandbox_tier(forge_tools::SandboxTier::parse(&sandbox_tier))
                .with_question_gate(Arc::new(UiQuestionGate { run_id: run_id.clone() }))
                .with_plan_gate(team.clone()),
        );
        tool_router()
            .register(&session_id, gateway.clone())
            .map_err(|e| e.to_string())?;
        registered_gateway = Some(gateway.clone());
        let invocation_id = format!("invocation-{run_id}");
        let registry = skills::load_registry_for_project(&data_dir, Some(project_id.as_str())).unwrap_or_default();
        const BASE_INSTRUCTIONS: &str = "You are Forge's coding agent. Read files before editing; read_file returns a `[metadata]` JSON line whose `sha256` field (BLAKE3, whole file) must be passed verbatim as expected_hash to edit_file/write_file. Never compute hashes externally. Never modify source files through run_command (no python/sed heredocs, redirection or tee): always use edit_file/write_file so write scope, conflict checks and the edit journal apply. Stay inside the workspace. Be efficient: search first and read only relevant line ranges with read_file offset/limit; implement the change and run tests instead of reading unrelated files. For multi-step tasks or changes touching multiple files, call submit_plan first with a concise plan; the user approves or rejects it before you edit, so wait for the result and revise on rejection. Whenever you need to ask the user anything (a clarification, a choice, or confirmation), you MUST call the ask_user tool with a concise question and 2-6 short options — never ask the user in plain text and end your turn; ask_user blocks until the user answers. Do not stop until the requested task is complete. If external tools or resources are needed, discover configured MCP servers with mcp_list_tools / mcp_list_resources, then use mcp_call / mcp_read_resource. Keep answers concise.";
        let extra = plugins.instructions();
        let mut base_instructions = if extra.is_empty() { BASE_INSTRUCTIONS.to_string() } else { format!("{BASE_INSTRUCTIONS}\n\n{extra}") };
        if let Some(rev) = &agent {
            if !rev.instructions.trim().is_empty() {
                base_instructions = format!("{}\n\n{}", rev.instructions.trim(), base_instructions);
            }
        }
        if mode == ExecutionMode::Auto {
            base_instructions.push_str("\nFor independent implementation tasks, submit one plan with concrete non-overlapping writeScope paths, real dependsOn edges and acceptance criteria. Do not split simple changes or questions. When submit_plan returns delegation, the team already executed the work. Report its actual outcome, including failed or skipped checks. Do not repeat it.");
        }
        if mode == ExecutionMode::Team {
            let mut heartbeat = execution.heartbeat();
            let outcome = team.execute(plan_source.as_ref(), || heartbeat().map_err(|e| e.to_string())).await?;
            if outcome["status"] == "cancelled" {
                return Ok(RunStatus::Cancelled);
            }
            base_instructions = "Summarize the team's result for the user in their language. The work has already been attempted. Report actual changes, failures and skipped checks. Do not execute it again.".into();
            model_prompt.push_str(&format!("\n\n[Delegated execution result]\n{outcome}"));
        } else if let Some(outcome) = team.previous_result()? {
            model_prompt = format!("[Previous team execution, historical evidence only]\n{outcome}\n\n[Current user request]\n{model_prompt}");
        }
        let mut items = vec![
            ContextItem::new("base-instructions", "instruction", base_instructions, 100, 1.0, true),
            ContextItem::new("objective", "objective", prompt.clone(), 90, 1.0, true),
        ];
        let brief = forge.workspace_brief(&project_id);
        items.extend(crate::services::context::base_context_items(graph.as_ref(), &workspace, &prompt, &brief, 85));
        let agent_skill_ids = agent.as_ref().map(|r| r.skills.all()).unwrap_or_default();
        let mut skill_ids: Vec<String> = if !selected_skills.is_empty() {
            selected_skills.iter().take(8).cloned().collect()
        } else if !agent_skill_ids.is_empty() {
            agent_skill_ids.iter().take(4).cloned().collect()
        } else {
            Vec::new()
        };
        if skill_ids.is_empty() {
            skill_ids = skills::default_chat_skill_ids(&registry);
        }
        for skill_id in &skill_ids {
            if let Some(skill) = registry.get(skill_id) {
                if !used_skills.iter().any(|s| s == &skill.id) {
                    used_skills.push(skill.id.clone());
                    items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 70, 0.9, false));
                }
            }
        }
        let knowledge = forge.knowledge();
        let mut applied_memory: Option<(Vec<String>, Vec<String>)> = None;
        let memory_opts = MemoryBriefOptions {
            query: &prompt,
            agent: agent_id_value.as_deref(),
            skills: &skill_ids,
        };
        if let Ok((fragment, experience_ids, knowledge_ids)) =
            knowledge.context_fragment_with_refs_for(Some(project_id.as_str()), 6, &memory_opts)
        {
            if !fragment.trim().is_empty() {
                items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 72, 0.8, false));
                applied_memory = Some((experience_ids, knowledge_ids));
            }
        }
        let budget = forge.evolution().context_budget_for_project(Some(project_id.as_str()), 8000);
        let system_prompt = match assemble_context(items, budget) {
            Ok(artifact) => {
                // Only count memory as applied when the budget actually kept it.
                if artifact.manifest.iter().any(|(_, id, _)| id == "project-knowledge") {
                    if let Some((experience_ids, knowledge_ids)) = &applied_memory {
                        if let Err(err) = knowledge.record_applied_memory(
                            &run_id,
                            Some(&project_id),
                            experience_ids,
                            knowledge_ids,
                        ) {
                            eprintln!("[evolve] failed to record applied memory: {err}");
                        }
                    }
                }
                forge.record_context_manifest(
                    &run_id,
                    Some(&project_id),
                    "chat",
                    budget,
                    artifact.used_tokens,
                    &artifact.manifest,
                    &artifact.dropped,
                );
                artifact.text
            }
            Err(_) => "You are Forge's coding agent.".into(),
        };
        let mut tools = match &agent {
            Some(rev) => {
                let available = session_tool_names(&plugins);
                let refs: Vec<&str> = available.iter().map(String::as_str).collect();
                forge_application::resolve_agent_tools(rev, &refs).tools
            }
            None => session_tool_names(&plugins),
        };
        if agent.is_some() {
            let allow_exec = tools.iter().any(|name| name == "run_command");
            plugins.extend_tools(&mut tools, allow_exec);
        }
        if mode == ExecutionMode::Team {
            tools.clear();
        }
        let session_dir = data_dir.join("sessions").join(&session_id);
        let spec = crate::services::agent_session::SessionSpec {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: workspace.to_string_lossy().into_owned(),
            system_prompt,
            model: model.as_ref().map(|(provider, id)| forge_protocol::runtime::ModelRef { provider: provider.clone(), id: id.clone() }),
            thinking_level: Some(thinking_level.clone()),
            skills: vec![],
            tools,
            custom_tools: plugins.custom_tool_schemas(),
            persistence: Some(SessionPersistence {
                mode: "persistent".into(),
                directory: Some(session_dir.to_string_lossy().into_owned()),
                restore,
            }),
        };
        let model_label = model.as_ref().map(|(provider, id)| format!("{provider}/{id}")).unwrap_or_default();
        update_live(&run_id, |l| {
            l.model = model_label.clone();
            l.status = if model_label.is_empty() { "正在调用模型".into() } else { format!("正在调用模型 {model_label}") };
        });
        execution.checkpoint("session_created", &json!({"restore": restore, "source": "desktop"}))
            .map_err(|err| err.to_string())?;
        let mut heartbeat = execution.heartbeat();
        let mut aborted = false;
        let mut cancelled = false;
        let run_result = crate::services::agent_session::run_prompt_session(
            &data_dir,
            spec,
            &invocation_id,
            &model_prompt,
            images,
            Duration::from_secs(24 * 3600),
            |method, params, _state| {
                use crate::services::agent_session::LoopControl;
                match method {
                    "agent.textDelta" => {
                        let text = event_field(params, "text").to_string();
                        update_live(&run_id, |l| l.push_text(&text));
                    }
                    "agent.thinkingDelta" => {
                        let text = event_field(params, "text").to_string();
                        update_live(&run_id, |l| l.push_thinking(&text));
                    }
                    "agent.toolStarted" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                        let arg = summarize_args(&name, &args);
                        update_live(&run_id, |l| {
                            l.push_tool(LiveTool {
                                id: id.clone(),
                                name: name.clone(),
                                arg,
                                state: "running".into(),
                                duration_ms: 0,
                                started_at_ms: now_ms(),
                                output: String::new(),
                                error: String::new(),
                                diff: String::new(),
                                path: String::new(),
                            });
                            l.status = format!("正在执行工具 {name}");
                        });
                    }
                    "agent.toolFinished" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                        let now = now_ms();
                        let stored_result = forge
                            .storage
                            .tool_call_result_json(&run_id, &id)
                            .ok()
                            .flatten();
                        update_live(&run_id, |l| {
                            let idx = l
                                .tools
                                .iter()
                                .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                                .or_else(|| l.tools.iter().rposition(|t| t.state == "running"));
                            if let Some(idx) = idx {
                                let started = l.tools[idx].started_at_ms;
                                l.tools[idx].state = if ok { "done" } else { "failed" }.into();
                                l.tools[idx].duration_ms = (now - started).max(0) as u64;
                                if let Some(raw) = &stored_result {
                                    let parsed: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
                                    let text = parsed
                                        .get("content")
                                        .and_then(|c| c.as_array())
                                        .and_then(|a| a.iter().filter_map(|x| x.get("text").and_then(|t| t.as_str())).next())
                                        .unwrap_or("");
                                    l.tools[idx].output = truncate_chars(text, 1500);
                                    l.tools[idx].error = parsed
                                        .get("error")
                                        .and_then(|e| e.get("message"))
                                        .and_then(|m| m.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    l.tools[idx].diff = parsed
                                        .get("metadata")
                                        .and_then(|m| m.get("diff"))
                                        .and_then(|d| d.as_str())
                                        .unwrap_or("")
                                        .chars()
                                        .take(4000)
                                        .collect();
                                    l.tools[idx].path = parsed
                                        .get("metadata")
                                        .and_then(|m| m.get("path"))
                                        .and_then(|p| p.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                }
                            }
                            l.status = "模型正在处理…".into();
                        });
                        if let Err(err) = execution.tool_finished(&name, &id, !ok) {
                            return LoopControl::Fail(err.to_string());
                        }
                    }
                    "agent.retryStart" => {
                        let attempt = read_u64(params, "attempt");
                        let max_attempts = read_u64(params, "maxAttempts").max(attempt);
                        let delay_ms = read_u64(params, "delayMs");
                        update_live(&run_id, |l| {
                            l.status = format!(
                                "模型请求失败，{:.1}s 后重试（{attempt}/{max_attempts}）…",
                                delay_ms as f64 / 1000.0
                            );
                        });
                    }
                    "agent.retryEnd" => {
                        let ok = params.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
                        update_live(&run_id, |l| {
                            if ok {
                                l.status = "模型重试成功，继续处理…".into();
                            }
                        });
                    }
                    "agent.compactionStart" => {
                        let reason = event_field(params, "reason").to_string();
                        update_live(&run_id, |l| {
                            l.status = "正在压缩上下文…".into();
                            l.push_compaction(LiveCompaction {
                                reason,
                                tokens_before: 0,
                                summary: String::new(),
                                aborted: false,
                                error_message: None,
                                done: false,
                            });
                        });
                    }
                    "agent.compactionEnd" => {
                        gateway.clear_read_ledger(&session_id);
                        let reason = event_field(params, "reason").to_string();
                        let aborted = params.get("aborted").and_then(|v| v.as_bool()).unwrap_or(false);
                        let error = params
                            .get("errorMessage")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let result = params.get("result").filter(|v| v.is_object());
                        let tokens_before = result.and_then(|r| r.get("tokensBefore")).and_then(|v| v.as_u64()).unwrap_or(0);
                        let summary = result
                            .and_then(|r| r.get("summary"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let context_usage = params.get("contextUsage").filter(|v| v.is_object()).cloned();
                        update_live(&run_id, |l| {
                            if let Some(cu) = context_usage {
                                l.context_usage = Some(cu);
                            }
                            l.finish_compaction(&reason, tokens_before, summary, aborted, error);
                            l.status = "上下文已压缩".into();
                        });
                    }
                    "agent.usage" => {
                        update_live(&run_id, |l| {
                            l.usage.accumulate(params);
                            if let Some(cu) = params.get("contextUsage").filter(|v| v.is_object()) {
                                l.context_usage = Some(cu.clone());
                            }
                        });
                        record_usage_span(&forge.storage, &run_id, None, params);
                    }
                    "agent.completed" => {
                        if let Err(err) = execution.checkpoint("agent_completed", &json!({"source": "desktop"})) {
                            return LoopControl::Fail(err.to_string());
                        }
                    }
                    "agent.aborted" => {
                        aborted = true;
                        return LoopControl::Break;
                    }
                    _ => {}
                }
                LoopControl::Continue
            },
            |_| {
                use crate::services::agent_session::LoopControl;
                if is_cancelled(&run_id) {
                    cancelled = true;
                    return Some(LoopControl::Fail("已取消".into()));
                }
                heartbeat().err().map(|err| LoopControl::Fail(err.to_string()))
            },
        )
        .await;
        if cancelled || aborted {
            return Ok(RunStatus::Cancelled);
        }
        run_result.map(|_| RunStatus::Completed)
    }
    .await;

    let result = team.finish(result);
    if let Some(gateway) = registered_gateway.take() {
        tool_router().unregister_if(&session_id, &gateway);
    }
    release_approvals_for_run(&run_id);
    release_questions_for_run(&run_id);
    release_plans_for_run(&run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(&run_id);
    }

    let final_status = match &result {
        Ok(status) => *status,
        Err(_) => RunStatus::Failed,
    };
    let status_label = match &result {
        Ok(RunStatus::Completed) => "已完成".to_string(),
        Ok(RunStatus::Cancelled) => "已取消".to_string(),
        Ok(other) => other.as_str().to_string(),
        Err(err) => format!("失败: {err}"),
    };
    let snapshot = live_map()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .get(&run_id)
        .cloned();
    let Some(snapshot) = snapshot else {
        // The user deleted this task during cancellation.
        return;
    };
    let payload = json!({
        "text": snapshot.text,
        "missionId": snapshot.mission_id,
        "executionMode": mode,
        "segments": snapshot.segments_json(),
        "sessionId": session_id,
        "threadId": thread_id,
        "model": snapshot.model,
        "usage": usage_json(&snapshot.usage),
        "contextUsage": snapshot.context_usage,
        "durationMs": (now_ms() - snapshot.started_at).max(0),
        "error": snapshot.error.as_ref().or_else(|| result.as_ref().err()),
        "attachments": attachment_meta,
        "approvalPolicy": approval_policy,
        "thinkingLevel": thinking_level,
        "skills": used_skills,
        "selectedSkills": selected_skills_payload,
        "agentId": agent_id_value,
        "modelRef": requested_model.map(|(provider, id)| json!({"provider": provider, "id": id})),
    });
    let commit_result = execution.complete(final_status, &payload, "desktop").await;
    update_live(&run_id, |live| {
        live.running = false;
        live.finished_at = Some(now_ms());
        live.pending_approval = None;
        live.pending_question = None;
        live.pending_plan = None;
        if let Err(err) = &commit_result {
            let save_error = format!("结果保存失败: {err}");
            live.save_failed = true;
            live.status = "保存失败（待恢复）".to_string();
            live.error = Some(match &result {
                Err(model_err) => format!("{model_err}; {save_error}"),
                Ok(_) => save_error,
            });
        } else {
            live.status = status_label;
            if let Err(err) = &result {
                live.error = Some(err.clone());
                live.text.push_str(&format!("\n错误: {err}"));
            }
        }
    });
    drop(session_lease);
    if let Err(err) = commit_result {
        eprintln!("[forge] failed to commit completion for {run_id}: {err}");
        return;
    }
    let _ = forge.knowledge().complete_evolution(&run_id);
    if let Err(err) = forge.observe_run_facts(&run_id) {
        eprintln!("[forge] observation collection unavailable for {run_id}: {err}");
    }
    crate::evolution_auto::schedule_auto_draft(&forge);
}
