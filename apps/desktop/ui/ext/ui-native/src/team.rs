//! Multi-agent team mode: planner agent, parallel task scheduler over the shared
//! Pi runtime, live per-task streaming, approvals and history reconstruction.

use super::*;
use forge_knowledge::MemoryBriefOptions;

use forge_context::{assemble_context, ContextItem};
use forge_domain::{
    ExecutionStrategy, FileScope, ResourceAccess, ResourceRequirement, RiskLevel, RunId, RunStatus,
    Task, TaskGraph, TaskId, TaskKind, TaskStatus, VerificationLevel,
};
use forge_execution::{AsyncFnExecutor, SchedulerConfig, SchedulerHandle, TaskExecutor};
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_store::NewEvent;
use forge_tools::{ToolGateway, WritePolicy};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

mod live;
mod plan;
mod run;

pub(crate) use live::*;
pub(crate) use plan::*;
pub(crate) use run::*;

pub(crate) fn plan_team_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let prompt = params.get("prompt").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    if prompt.is_empty() {
        return Err("请先描述要用团队完成的目标".into());
    }
    let model = parse_model_param(params);
    let incoming = attachments::parse_attachments(params.get("attachments"))?;
    let settings = load_ui_settings(data_dir);
    let default_thinking = settings
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into());
    let thinking_level = params
        .get("thinkingLevel")
        .and_then(|v| v.as_str())
        .map(|v| if valid_thinking_level(v) { Ok(v.to_string()) } else { Err(format!("无效的思考程度: {v}")) })
        .transpose()?
        .unwrap_or(default_thinking);
    let forge = forge_for(data_dir)?;
    let root = PathBuf::from(workspace);
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let request = format!("团队规划：{}", truncate_chars(prompt, 120));
    let mut run = forge
        .runs
        .create_run(&project.id, &request, ExecutionStrategy::Focused, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    forge.storage.set_run_thread_id(&run_id, &run_id).map_err(|e| e.to_string())?;
    let staged = match attachments::stage_attachments(data_dir, &run_id, &incoming) {
        Ok(staged) => staged,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
    };
    let plan_prompt = format!("{prompt}{}", staged.suffix);
    let session_id = format!("session-{run_id}");
    insert_live_run(&run_id, session_id, run_id.clone(), "正在生成团队计划…");
    let data_dir_c = data_dir.to_path_buf();
    let project_id = project.id.to_string();
    let prompt_c = plan_prompt;
    let run_id_c = run_id.clone();
    let images = staged.images;
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    tokio_rt().spawn(async move {
        let result = plan_team_worker(
            &data_dir_c,
            &project_id,
            &run_id_c,
            root,
            prompt_c,
            model,
            images,
            thinking_level,
        )
        .await;
        let msg = match result {
            Ok(plan) => Ok(json!({"runId": run_id_c, "plan": plan})),
            Err(err) => Err(err),
        };
        let _ = tx.send(msg);
    });
    let value = rx.recv().map_err(|e| e.to_string())??;
    Ok(value.to_string())
}

async fn plan_team_worker(
    data_dir: &Path,
    project_id: &str,
    run_id: &str,
    root: PathBuf,
    prompt: String,
    model: Option<(String, String)>,
    images: Vec<PromptImage>,
    thinking_level: String,
) -> Result<Value, String> {
    let forge = forge_for(data_dir)?;
    let root = root.canonicalize().unwrap_or(root);
    let session_id = format!("session-{run_id}");
    let invocation_prefix = format!("plan-inv-{run_id}");
    let started = now_ms();

    let outcome: Result<Value, String> = async {
        let gateway = Arc::new(
            ToolGateway::new(&root, WritePolicy::Deny)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(RunId::from(run_id))),
        );
        tool_router().register(&session_id, gateway);
        let runtime = shared_runtime(data_dir).await?;
        let registry = skills::load_registry(data_dir).unwrap_or_default();
        let mut items = vec![
            ContextItem::new(
                "base-instructions",
                "instruction",
                "You are Forge's planning lead. Break the user's goal into 2-5 concrete tasks that can run in parallel where possible, with disjoint write scopes. You MUST call the submit_plan tool exactly once. submit_plan takes camelCase fields: objective (string), acceptanceCriteria ([{id, description}], keep 1-3 and make sure every criterion id appears in some task's acceptanceIds, or omit criteria), contracts ([{id, owner (task localId), version, paths, frozen, consumers}] optional shared contracts between tasks), tasks ([{localId (short slug like contract/backend/tests), objective, dependsOn (localIds), skills: [] (skill ids from the Available skills list when a task needs one, e.g. 'model-check' or 'verify-sync' for formal property checks and 'review-changes' for review tasks; on a kind 'verify' task a 'verify:L2'..'verify:L5' id runs Forge's verification engine at that level instead of an agent worker, and L4/L5 include declared model-check commands), agent (optional preset id from the Available agents list; omit for the default worker), kind: explore|analyze|specify|design|implement|test|verify|review|integrate|audit (optional, default implement; use kind 'verify' for a task that only runs checks without editing files), resources: [exclusive resource keys when needed, e.g. heavy_build, light_tests, llm_sessions, worktrees, integration_tests], isolation: layerfs|shared (optional; default layerfs runs each task in its own LayerFS branch workspace and merges changes; use shared only for tiny read-only tasks), writeScope (workspace-relative globs the task may edit), acceptanceIds: [], consumes: [] (contract ids this task depends on)}]). Every acceptance criterion must be checkable and referenced by at least one task's acceptanceIds. For concurrency, ordering, retries, state machines, parsers or invariants that tests rarely reach, add a verify task that states the property, bounds and covered files: a verify:L4/L5 task when model-check commands are declared, or a kind 'verify' task with skills ['model-check'] and a writeScope for the model and its record. Do not modify files; use only read tools (list_files, read_file, search_code, get_project_info) if needed. After submit_plan succeeds, reply with a one-line summary.",
                100, 1.0, true,
            ),
            ContextItem::new("goal", "objective", prompt.clone(), 95, 1.0, true),
        ];
        items.extend(project_instruction_items(&root, 90));
        let agent_lines: Vec<String> = forge
            .agents()
            .list(false)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|def| {
                let rev = forge.agents().revision(def.id.as_str(), def.active_revision).ok()?;
                let description = if !rev.identity.description.trim().is_empty() {
                    rev.identity.description.trim().to_string()
                } else {
                    def.description.clone()
                };
                Some(format!("- {}: {}", def.id.as_str(), description))
            })
            .collect();
        if !agent_lines.is_empty() {
            items.push(ContextItem::new(
                "available-agents",
                "agents",
                format!("Available agent presets for task.agent (optional):\n{}", agent_lines.join("\n")),
                70, 0.9, false,
            ));
        }
        let skill_lines: Vec<String> = registry
            .skills
            .iter()
            .map(|skill| {
                let description: String = skill.description.chars().take(140).collect();
                format!("- {}: {}", skill.id, description)
            })
            .collect();
        if !skill_lines.is_empty() {
            items.push(ContextItem::new(
                "available-skills",
                "skills",
                format!("Available skills for task.skills (optional; pick ids only when a task needs one):\n{}", skill_lines.join("\n")),
                68, 0.9, false,
            ));
        }
        if let Some(item) = mentions::mention_items(&root, &prompt, 92) {
            items.push(item);
        }
        if let Some(item) = mentions::repo_map_item(&root, 85) {
            items.push(item);
        }
        for skill in registry.select_for_phase("plan").into_iter().take(1) {
            items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 60, 0.85, false));
        }
        let knowledge = forge.knowledge();
        let mut applied_memory: Option<(Vec<String>, Vec<String>)> = None;
        let memory_opts = MemoryBriefOptions {
            query: &prompt,
            agent: None,
            skills: &[],
        };
        if let Ok((fragment, experience_ids, knowledge_ids)) =
            knowledge.context_fragment_with_refs_for(Some(project_id), 4, &memory_opts)
        {
            if !fragment.trim().is_empty() {
                items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 65, 0.75, false));
                applied_memory = Some((experience_ids, knowledge_ids));
            }
        }
        let budget = forge.evolution().context_budget(6000);
        let system_prompt = match assemble_context(items, budget) {
            Ok(artifact) => {
                if artifact.manifest.iter().any(|(_, id, _)| id == "project-knowledge") {
                    if let Some((experience_ids, knowledge_ids)) = &applied_memory {
                        if let Err(err) =
                            knowledge.record_applied_memory(run_id, Some(project_id), experience_ids, knowledge_ids)
                        {
                            eprintln!("[evolve] failed to record applied memory: {err}");
                        }
                    }
                }
                forge.record_context_manifest(
                    run_id,
                    Some(project_id),
                    "team-plan",
                    budget,
                    artifact.used_tokens,
                    &artifact.manifest,
                    &artifact.dropped,
                );
                artifact.text
            }
            Err(_) => "You are Forge's planning lead. Call submit_plan once.".into(),
        };
        let session_dir = data_dir.join("sessions").join(&session_id);
        let created = runtime
            .create_session(SessionCreateParams {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: root.to_string_lossy().into_owned(),
                system_prompt,
                model: model.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
                thinking_level: Some(thinking_level),
                skills: vec![],
                tools: vec![
                    "get_project_info".into(),
                    "list_files".into(),
                    "read_file".into(),
                    "search_code".into(),
                    "memory_search".into(),
                    "memory_get".into(),
                    "submit_plan".into(),
                    "submit_result".into(),
                ],
                persistence: Some(SessionPersistence {
                    mode: "persistent".into(),
                    directory: Some(session_dir.to_string_lossy().into_owned()),
                    restore: false,
                }),
            })
            .await
            .map_err(|e| e.to_string())?;
        let model_label = created.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_default();
        update_live(run_id, |l| {
            l.model = model_label.clone();
            l.status = if model_label.is_empty() { "正在生成团队计划…".into() } else { format!("正在调用模型 {model_label}") };
        });
        let mut events = runtime.subscribe();
        let mut last_error: Option<String> = None;
        let mut normalized: Option<Value> = None;
        for attempt in 0..2 {
            let invocation_id = format!("{invocation_prefix}-{attempt}");
            let message = if attempt == 0 {
                prompt.clone()
            } else {
                format!("You did not call submit_plan yet. Call the submit_plan tool now with the structured plan for this goal: {prompt}")
            };
            if attempt > 0 {
                update_live(run_id, |l| l.status = "正在重新请求结构化计划…".into());
            }
            if let Err(err) = runtime
                .prompt_with_images(&session_id, &invocation_id, &message, images.clone())
                .await
            {
                last_error = Some(format!("规划 Agent 启动失败: {err}"));
                break;
            }
            let mut failed = false;
            loop {
                let event = match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
                    Err(_) => continue,
                    Ok(Ok(e)) => e,
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                        last_error = Some("runtime event stream closed".into());
                        failed = true;
                        break;
                    }
                };
                let params = &event.params;
                if event_field(params, "sessionId") != session_id || event_field(params, "invocationId") != invocation_id {
                    continue;
                }
                match event.method.as_str() {
                    "agent.textDelta" => {
                        let text = event_field(params, "text").to_string();
                        update_live(run_id, |l| l.push_text(&text));
                    }
                    "agent.thinkingDelta" => {
                        let text = event_field(params, "text").to_string();
                        update_live(run_id, |l| l.push_thinking(&text));
                    }
                    "agent.toolStarted" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                        let arg = summarize_args(&name, &args);
                        update_live(run_id, |l| {
                            l.push_tool(LiveTool {
                                id,
                                name: name.clone(),
                                arg,
                                state: "running".into(),
                                duration_ms: 0,
                                started_at_ms: now_ms(),
                            });
                            l.status = format!("正在调用工具 {name}");
                        });
                    }
                    "agent.toolFinished" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                        let now = now_ms();
                        update_live(run_id, |l| {
                            let idx = l
                                .tools
                                .iter()
                                .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                                .or_else(|| l.tools.iter().rposition(|t| t.state == "running"));
                            if let Some(idx) = idx {
                                let start = l.tools[idx].started_at_ms;
                                l.tools[idx].state = if ok { "done" } else { "failed" }.into();
                                l.tools[idx].duration_ms = (now - start).max(0) as u64;
                            }
                            l.status = "正在整理团队计划…".into();
                        });
                    }
                    "agent.usage" => {
                        record_usage_span(&forge.storage, run_id, None, params);
                        update_live(run_id, |l| accumulate_usage(&mut l.usage, params));
                    }
                    "agent.completed" => break,
                    "agent.aborted" => {
                        last_error = Some("计划生成已取消".into());
                        failed = true;
                        break;
                    }
                    "agent.failed" => {
                        let err = event_field(params, "error").to_string();
                        last_error = Some(format!("规划 Agent 失败: {}", if err.is_empty() { "模型返回错误" } else { &err }));
                        failed = true;
                        break;
                    }
                    _ => {}
                }
            }
            if failed {
                break;
            }
            if let Ok(Some((_rev, proposal_json))) = forge.storage.latest_plan_revision(run_id) {
                if let Ok(value) = serde_json::from_str::<Value>(&proposal_json) {
                    match parse_plan(&value) {
                        Ok(spec) => {
                            normalized = Some(plan_to_value(&spec));
                            break;
                        }
                        Err(err) => {
                            last_error = Some(format!("模型提交的计划无效: {err}"));
                            break;
                        }
                    }
                }
            }
            last_error = Some("模型没有提交结构化计划".into());
        }
        let _ = runtime.close_session(&session_id).await;
        match normalized {
            Some(plan) => Ok(plan),
            None => Err(last_error.unwrap_or_else(|| "模型没有提交结构化计划".into())),
        }
    }
    .await;

    tool_router().unregister(&session_id);
    release_approvals_for_run(run_id);
    release_questions_for_run(run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(run_id);
    }

    let duration_ms = (now_ms() - started).max(0);
    let (text, segments, usage, model_label, live_err) = live_map()
        .lock()
        .ok()
        .and_then(|map| map.get(run_id).cloned())
        .map(|l| {
            let segments = l.segments_json();
            (l.text, segments, l.usage, l.model, l.error)
        })
        .unwrap_or((String::new(), Vec::new(), TokenUsage::default(), String::new(), None));
    let error_message = outcome.as_ref().err().cloned().or(live_err);
    update_live(run_id, |l| {
        l.running = false;
        l.status = match &outcome {
            Ok(_) => "团队计划已生成".into(),
            Err(err) => format!("失败: {err}"),
        };
        l.finished_at = Some(now_ms());
        if let Some(err) = &outcome.as_ref().err() {
            l.error = Some(err.to_string());
        }
    });
    let payload = json!({
        "text": text, "segments": segments, "sessionId": session_id, "threadId": run_id, "model": model_label,
        "usage": usage.json(), "durationMs": duration_ms, "error": error_message,
    });
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "agent.transcript".into(),
        payload_json: payload.to_string(),
    });
    if let Ok(Some(mut run)) = forge.storage.get_run(run_id) {
        let final_status = if outcome.is_ok() { RunStatus::Completed } else { RunStatus::Failed };
        let _ = forge.runs.transition(&mut run, final_status);
    }
    outcome
}

// ---------------------------------------------------------------------------
// Route: /team/start (parallel worker team)
// ---------------------------------------------------------------------------

/// A team run is always its own task; a source conversation `threadId` is ignored.
fn team_thread_id(_params: &Value, run_id: &str) -> String {
    run_id.to_string()
}

pub(crate) fn start_team_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let plan_value = params.get("plan").ok_or("missing plan")?;
    let spec = parse_plan(plan_value)?;
    let max_agents = params.get("maxAgents").and_then(|v| v.as_u64()).unwrap_or(2).clamp(1, 8) as usize;
    let verify_level = params
        .get("verifyLevel")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "none")
        .map(|s| VerificationLevel::parse(s).ok_or(format!("无效的验证级别: {s}")))
        .transpose()?;
    let verify_nodes = params
        .get("verifyNodes")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "none")
        .map(|s| VerificationLevel::parse(s).ok_or(format!("无效的每任务验证级别: {s}")))
        .transpose()?;
    let model = parse_model_param(params);
    let incoming = attachments::parse_attachments(params.get("attachments"))?;
    let settings = load_ui_settings(data_dir);
    let context_mode = settings.context_mode.unwrap_or(false);
    let default_thinking = settings
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into());
    let thinking_level = params
        .get("thinkingLevel")
        .and_then(|v| v.as_str())
        .map(|v| if valid_thinking_level(v) { Ok(v.to_string()) } else { Err(format!("无效的思考程度: {v}")) })
        .transpose()?
        .unwrap_or(default_thinking);
    let requested_policy = params
        .get("approvalPolicy")
        .and_then(|v| v.as_str())
        .map(|p| if valid_approval_policy(p) { Ok(p.to_string()) } else { Err(format!("无效的审批策略: {p}")) })
        .transpose()?;
    let forge = forge_for(data_dir)?;
    let agent_by_local = resolve_plan_agents(&forge, &spec)?;
    let contract_registry = prepare_contracts(&spec)?;
    let root = PathBuf::from(workspace);
    let root = root.canonicalize().map_err(|e| format!("无法打开工作区: {e}"))?;
    let env_config = forge_environment::load_config(&root).unwrap_or_default();
    let model_router = build_team_model_router(&env_config, model.as_ref(), data_dir);
    let root_key = root.to_string_lossy().to_string();
    if active_teams().lock().map_err(|e| e.to_string())?.contains_key(&root_key) {
        return Err("该工作区已有团队任务正在执行，请等待完成或先停止".into());
    }
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    // Capture the effective workspace (including uncommitted/untracked files) so
    // the run can attribute its own changes and report pre-existing dirty state.
    let object_store = forge_artifacts::ObjectStore::new(data_dir, forge.storage.clone());
    let start_snapshot = match object_store.capture_snapshot(
        &project.id,
        &root,
        &forge_artifacts::CaptureOptions::default(),
    ) {
        Ok(snapshot) => Some(snapshot),
        Err(err) => {
            eprintln!("[team] start snapshot unavailable: {err}");
            None
        }
    };
    let dirty_at_start: Vec<String> = start_snapshot.as_ref().map(dirty_paths_at_start).unwrap_or_default();
    let canonical_plan = plan_to_value(&spec);
    let title = if spec.objective.trim().is_empty() {
        spec.tasks.first().map(|t| t.objective.clone()).unwrap_or_else(|| "团队任务".into())
    } else {
        spec.objective.clone()
    };
    let request = format!("团队任务：{}", truncate_chars(&title, 120));
    let strategy = if spec.tasks.len() > 1 { ExecutionStrategy::Parallel } else { ExecutionStrategy::Planned };
    let mut run = forge
        .runs
        .create_run(&project.id, &request, strategy, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    let thread_id = team_thread_id(params, &run_id);
    forge.storage.set_run_thread_id(&run_id, &thread_id).map_err(|e| e.to_string())?;
    let approval_policy = requested_policy.unwrap_or_else(|| "allow".into());
    if let Err(err) = save_thread_policy(data_dir, &thread_id, &approval_policy) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
        return Err(err);
    }
    let staged = match attachments::stage_attachments(data_dir, &run_id, &incoming) {
        Ok(staged) => staged,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
    };
    let team_suffix = staged.suffix;
    let team_images = staged.images;
    let project_id = project.id.to_string();
    let model_label = model.as_ref().map(|(p, id)| format!("{p}/{id}")).unwrap_or_default();

    let mut used_ids: HashSet<String> = HashSet::new();
    let mut local_to_internal: HashMap<String, String> = HashMap::new();
    for (index, task) in spec.tasks.iter().enumerate() {
        let internal = internal_task_id(&run_id, &task.local_id, index, &mut used_ids);
        local_to_internal.insert(task.local_id.clone(), internal);
    }

    // Topologically insert tasks (TaskGraph requires dependencies to exist first).
    let mut ordered: Vec<&PlanTaskSpec> = Vec::new();
    let mut remaining: Vec<&PlanTaskSpec> = spec.tasks.iter().collect();
    while !remaining.is_empty() {
        let before = remaining.len();
        let mut next = Vec::new();
        for task in remaining {
            if task.depends_on.iter().all(|dep| ordered.iter().any(|o| &o.local_id == dep)) {
                ordered.push(task);
            } else {
                next.push(task);
            }
        }
        if next.len() == before {
            return Err("计划中的任务依赖无法满足".into());
        }
        remaining = next;
    }
    let mut graph = TaskGraph::new();
    let mut resources_caps: HashMap<String, usize> = HashMap::from([
        ("heavy_build".into(), 1),
        ("light_tests".into(), 4),
        ("llm_sessions".into(), 4),
        ("worktrees".into(), 3),
        ("integration_tests".into(), 1),
    ]);
    let mut task_agents: HashMap<String, forge_domain::AgentRevision> = HashMap::new();
    let mut task_models: HashMap<String, Option<(String, String)>> = HashMap::new();
    let mut task_contracts: HashMap<String, Vec<String>> = HashMap::new();
    let mut task_contract_ids: HashMap<String, Vec<String>> = HashMap::new();
    for task_spec in &ordered {
        let internal = local_to_internal.get(&task_spec.local_id).cloned().ok_or("task id map missing")?;
        let agent_rev = agent_by_local.get(&task_spec.local_id).cloned();
        if let Some(rev) = &agent_rev {
            task_agents.insert(internal.clone(), rev.clone());
        }
        let task_model = resolve_task_model(model.as_ref(), agent_rev.as_ref(), &task_spec.kind, &model_router);
        task_models.insert(internal.clone(), task_model);
        let contract_lines = contract_lines_for_task(&contract_registry, &task_spec.local_id);
        if !contract_lines.is_empty() {
            task_contracts.insert(internal.clone(), contract_lines);
        }
        let owned_contracts = owned_contract_ids(&contract_registry, &task_spec.local_id);
        if !owned_contracts.is_empty() {
            task_contract_ids.insert(internal.clone(), owned_contracts);
        }
        let dependency_ids = task_dependencies_with_contracts(task_spec, &contract_registry)?;
        let resources: Vec<ResourceRequirement> = task_spec
            .resources
            .iter()
            .map(|key| {
                resources_caps.entry(key.clone()).or_insert(1);
                ResourceRequirement { key: key.clone(), units: 1, access: ResourceAccess::Exclusive }
            })
            .collect();
        let task_kind = parse_task_kind(&task_spec.kind);
        let task = Task {
            id: TaskId::from(internal.as_str()),
            run_id: RunId::from(run_id.as_str()),
            objective: task_spec.objective.clone(),
            kind: task_kind,
            status: TaskStatus::Pending,
            dependencies: dependency_ids
                .iter()
                .filter_map(|d| local_to_internal.get(d).map(|id| TaskId::from(id.as_str())))
                .collect(),
            profile: task_kind.profile(&task_spec.skills).into(),
            skills: task_spec.skills.clone(),
            scope: FileScope {
                read: vec!["**".into()],
                write: task_spec.write_scope.clone(),
                exclude: vec![],
                protected: vec![".agent/**".into()],
            },
            isolation: task_spec.isolation.clone(),
            risk: RiskLevel::Low,
            acceptance: task_spec
                .acceptance_ids
                .iter()
                .map(|id| forge_domain::AcceptanceId::from(id.as_str()))
                .collect(),
            resources,
            revision: 0,
        };
        graph
            .add_task(task.clone())
            .map_err(|e| format!("计划校验失败: {e}"))?;
        forge.storage.save_task(&task).map_err(|e| e.to_string())?;
    }
    let lint = graph.lint();
    if !lint.errors.is_empty() {
        return Err(format!("计划校验失败: {}", lint.errors.join("; ")));
    }
    // Shift-left: verifyNodes runs inline inside each task workspace before merge
    // instead of expanding separate post-hoc verification nodes.
    let acceptance_map: HashMap<String, Vec<String>> = ordered
        .iter()
        .filter_map(|t| {
            let internal = local_to_internal.get(&t.local_id)?;
            let descriptions = acceptance_for_task(&spec, t);
            if descriptions.is_empty() {
                None
            } else {
                Some((internal.clone(), descriptions))
            }
        })
        .collect();

    let plan_event_payload = json!({
        "objective": spec.objective,
        "acceptanceCriteria": spec.acceptance_criteria.iter().map(|(id, d)| json!({"id": id, "description": d})).collect::<Vec<_>>(),
        "contracts": spec.contracts,
        "tasks": spec.tasks.iter().map(|t| json!({
            "localId": t.local_id,
            "taskId": local_to_internal.get(&t.local_id),
            "objective": t.objective,
            "kind": t.kind,
            "dependsOn": t.depends_on,
            "writeScope": t.write_scope,
            "resources": t.resources,
            "isolation": t.isolation,
            "acceptanceIds": t.acceptance_ids,
            "agent": t.agent,
            "consumes": t.consumes,
        })).collect::<Vec<_>>(),
        "maxAgents": max_agents,
        "verifyLevel": verify_level.map(|l| l.as_str()),
        "verifyNodes": verify_nodes.map(|l| l.as_str()),
        "model": model_label,
        "request": request,
        "startSnapshotId": start_snapshot.as_ref().map(|s| s.id.as_str()),
        "dirtyAtStart": dirty_at_start.clone(),
    });
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.clone()),
        run_id: Some(run_id.clone()),
        task_id: None,
        attempt_id: None,
        event_type: "team.plan".into(),
        payload_json: plan_event_payload.to_string(),
    });

    // Persist a CLI-compatible plan plus durable resume cursor/lease so an
    // interrupted desktop team run can be resumed by `forge recover --resume`.
    let resume_plan = json!({
        "contracts": spec.contracts,
        "tasks": ordered
            .iter()
            .map(|t| {
                let internal = local_to_internal.get(&t.local_id).cloned().unwrap_or_default();
                json!({
                    "id": internal,
                    "objective": t.objective,
                    "depends_on": t.depends_on.iter().filter_map(|d| local_to_internal.get(d).cloned()).collect::<Vec<_>>(),
                    "kind": t.kind,
                    "skills": t.skills,
                    "write_scope": t.write_scope,
                    "resources": t.resources,
                    "isolation": t.isolation,
                    "consumes": t.consumes,
                    "affinity": null,
                    "acceptance": t.acceptance_ids,
                    "agent": t.agent,
                })
            })
            .collect::<Vec<_>>(),
    });
    let resume_plan_path = data_dir.join("runs").join(&run_id).join("plan.json");
    if let Some(parent) = resume_plan_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&resume_plan) {
        let _ = std::fs::write(&resume_plan_path, text);
    }
    if !spec.contracts.is_empty() {
        if let Ok(text) = serde_json::to_string_pretty(&spec.contracts) {
            let _ = std::fs::write(data_dir.join("runs").join(&run_id).join("contracts.json"), text);
        }
    }
    let recovery_payload = json!({
        "workspace": root_key.clone(),
        "plan_path": resume_plan_path.to_string_lossy(),
        "max_agents": max_agents,
        "resources": resources_caps,
        "provider": model.as_ref().map(|(provider, _)| provider.clone()),
        "model": model.as_ref().map(|(_, id)| id.clone()),
        "read_only": approval_policy == "readonly",
        "ask": approval_policy == "ask",
        "context_mode": context_mode,
        "verify": verify_level.map(|level| level.as_str()),
        "verify_nodes": verify_nodes.map(|level| level.as_str()),
        "mission": null,
        "team": null,
        "team_instance": null,
        "base_revision": null,
        "start_snapshot_id": start_snapshot.as_ref().map(|s| s.id.to_string()),
    });
    let recovery = forge.recovery();
    if let Err(err) = recovery.start_run(&run_id, "team", None, &root_key, None, 0, &recovery_payload) {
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

    let started_at = now_ms();
    let mut live_tasks: Vec<TeamLiveTask> = spec
        .tasks
        .iter()
        .map(|t| TeamLiveTask {
            task_id: local_to_internal.get(&t.local_id).cloned().unwrap_or_default(),
            local_id: t.local_id.clone(),
            objective: t.objective.clone(),
            kind: t.kind.clone(),
            depends_on: t.depends_on.clone(),
            write_scope: t.write_scope.clone(),
            resources: t.resources.clone(),
            acceptance_ids: t.acceptance_ids.clone(),
            agent: t.agent.clone(),
            changed_files: Vec::new(),
            contracts: Vec::new(),
            status: "pending".into(),
            text: String::new(),
            summary: String::new(),
            error: None,
            started_at: None,
            finished_at: None,
            duration_ms: 0,
            usage: TokenUsage::default(),
            tools: Vec::new(),
            pending_approvals: Vec::new(),
            pending_question: None,
        })
        .collect();
    let reverse_local: HashMap<String, String> = local_to_internal
        .iter()
        .map(|(local, internal)| (internal.clone(), local.clone()))
        .collect();
    for task in graph.tasks.values() {
        if local_to_internal.values().any(|id| id == task.id.as_str()) {
            continue;
        }
        live_tasks.push(TeamLiveTask {
            task_id: task.id.to_string(),
            local_id: task.id.to_string(),
            objective: task.objective.clone(),
            kind: task.kind.as_str().to_string(),
            depends_on: task
                .dependencies
                .iter()
                .filter_map(|d| reverse_local.get(d.as_str()).cloned())
                .collect(),
            write_scope: Vec::new(),
            resources: Vec::new(),
            acceptance_ids: Vec::new(),
            agent: None,
            changed_files: Vec::new(),
            contracts: Vec::new(),
            status: "pending".into(),
            text: String::new(),
            summary: String::new(),
            error: None,
            started_at: None,
            finished_at: None,
            duration_ms: 0,
            usage: TokenUsage::default(),
            tools: Vec::new(),
            pending_approvals: Vec::new(),
            pending_question: None,
        });
    }
    let team = TeamLive {
        run_id: run_id.clone(),
        running: true,
        status: "executing".into(),
        objective: spec.objective.clone(),
        plan: canonical_plan.clone(),
        max_agents,
        verify_level: verify_level.map(|l| l.as_str().to_string()),
        model: model_label,
        started_at,
        finished_at: None,
        duration_ms: 0,
        tasks: live_tasks,
        verification: None,
        failures: Vec::new(),
        error: None,
        change_set: None,
        dirty_at_start: dirty_at_start.clone(),
    };
    let initial_team_json = team.json();
    {
        let mut map = team_map().lock().map_err(|e| e.to_string())?;
        if map.len() > 120 {
            let mut finished: Vec<(String, i64)> = map
                .iter()
                .filter(|(_, t)| !t.running)
                .map(|(id, t)| (id.clone(), t.started_at))
                .collect();
            finished.sort_by_key(|(_, start)| *start);
            for (id, _) in finished.into_iter().take(map.len().saturating_sub(100)) {
                map.remove(&id);
            }
        }
        map.insert(run_id.clone(), team);
    }
    if let Ok(mut active) = active_teams().lock() {
        active.insert(root_key, run_id.clone());
    }

    let data_dir_c = data_dir.to_path_buf();
    let forge_c = forge.clone();
    let run_id_c = run_id.clone();
    let root_c = root.clone();
    let project_id_c = project_id.clone();
    let spec_c = spec;
    tokio_rt().spawn(async move {
        run_team_background(
            forge_c,
            data_dir_c,
            project_id_c,
            run_id_c,
            root_c,
            spec_c,
            graph,
            local_to_internal,
            acceptance_map,
            task_agents,
            task_models,
            task_contracts,
            task_contract_ids,
            start_snapshot,
            max_agents,
            resources_caps,
            verify_level,
            verify_nodes,
            model,
            started_at,
            context_mode,
            approval_policy,
            thinking_level,
            team_suffix,
            team_images,
            lease_guard,
        )
        .await;
    });

    Ok(json!({
        "runId": run_id,
        "threadId": thread_id,
        "request": request,
        "strategy": strategy.as_str(),
        "team": initial_team_json,
    })
    .to_string())
}


pub(crate) fn team_detail_json(
    forge: &Forge,
    run_id: &str,
    events: &[forge_store::EventRecord],
    verification: &[Value],
) -> Option<Value> {
    let mut plan_meta: Option<Value> = None;
    let mut plan_time: Option<i64> = None;
    let mut task_updates: HashMap<String, Value> = HashMap::new();
    let mut result_payload: Option<Value> = None;
    let mut result_time: Option<i64> = None;
    for event in events {
        match event.event_type.as_str() {
            "team.plan" => {
                if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                    plan_meta = Some(v);
                    plan_time = Some(event.created_at);
                }
            }
            "team.task" => {
                if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                    let tid = v
                        .get("taskId")
                        .and_then(|x| x.as_str())
                        .or_else(|| v.get("localId").and_then(|x| x.as_str()))
                        .unwrap_or("")
                        .to_string();
                    if !tid.is_empty() {
                        let entry = task_updates.entry(tid).or_insert_with(|| json!({}));
                        if let (Some(map), Some(new)) = (entry.as_object_mut(), v.as_object()) {
                            for (k, val) in new {
                                map.insert(k.clone(), val.clone());
                            }
                        }
                    }
                }
            }
            "team.result" => {
                if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                    result_payload = Some(v);
                    result_time = Some(event.created_at);
                }
            }
            _ => {}
        }
    }
    let plan_meta = plan_meta?;
    let objective = plan_meta.get("objective").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let acceptance_criteria = plan_meta.get("acceptanceCriteria").cloned().unwrap_or_else(|| json!([]));
    let plan_tasks = plan_meta.get("tasks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let db_statuses: HashMap<String, String> = forge
        .storage
        .list_task_ids_by_status(run_id)
        .ok()
        .map(|rows| rows.into_iter().collect())
        .unwrap_or_default();
    let run = forge.storage.get_run(run_id).ok().flatten();

    let mut live_tasks: Vec<TeamLiveTask> = Vec::new();
    let mut plan_json_tasks: Vec<Value> = Vec::new();
    for pt in &plan_tasks {
        let local_id = pt.get("localId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let task_id = pt.get("taskId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let objective = pt.get("objective").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let kind = pt.get("kind").and_then(|v| v.as_str()).unwrap_or("implement").to_string();
        let depends_on = string_list(pt, &["dependsOn", "depends_on"]);
        let skills = string_list(pt, &["skills"]);
        let write_scope = string_list(pt, &["writeScope", "write_scope"]);
        let resources = string_list(pt, &["resources"]);
        let acceptance_ids = string_list(pt, &["acceptanceIds", "acceptance_ids"]);
        let consumes = string_list(pt, &["consumes"]);
        let agent = pt
            .get("agent")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        plan_json_tasks.push(json!({
            "id": local_id,
            "objective": objective,
            "dependsOn": depends_on,
            "skills": skills,
            "kind": kind,
            "writeScope": write_scope,
            "resources": resources,
            "acceptanceIds": acceptance_ids,
            "agent": agent.clone(),
            "consumes": consumes,
        }));
        let upd = task_updates
            .get(&task_id)
            .or_else(|| task_updates.get(&local_id))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let changed_files = string_list(&upd, &["changedFiles", "changed_files"]);
        let contracts = string_list(&upd, &["contracts"]);
        let status = db_statuses
            .get(&task_id)
            .cloned()
            .or_else(|| upd.get("status").and_then(|v| v.as_str()).map(str::to_string))
            .unwrap_or_else(|| "pending".into());
        let summary = upd
            .get("summary")
            .and_then(|v| v.as_str())
            .or_else(|| upd.get("text").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let error = upd
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| (status == "blocked").then(|| "依赖的任务未成功，已阻塞".to_string()));
        let duration_ms = upd.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(0);
        let started_at = upd.get("startedAt").and_then(|v| v.as_i64());
        let finished_at = upd.get("finishedAt").and_then(|v| v.as_i64());
        let usage = upd.get("usage").map(usage_from_value).unwrap_or_default();
        let tools: Vec<LiveTool> = upd
            .get("tools")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|t| LiveTool {
                        id: t.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        name: t.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        arg: t.get("arg").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        state: t.get("state").and_then(|x| x.as_str()).unwrap_or("done").to_string(),
                        duration_ms: t.get("durationMs").and_then(|x| x.as_u64()).unwrap_or(0),
                        started_at_ms: 0,
                    })
                    .collect()
            })
            .unwrap_or_default();
        live_tasks.push(TeamLiveTask {
            task_id,
            local_id,
            objective,
            kind,
            depends_on,
            write_scope,
            resources,
            acceptance_ids,
            agent,
            changed_files,
            contracts,
            status,
            text: summary.clone(),
            summary,
            error,
            started_at,
            finished_at,
            duration_ms,
            usage,
            tools,
            pending_approvals: Vec::new(),
            pending_question: None,
        });
    }
    let known_ids: HashSet<String> = live_tasks
        .iter()
        .flat_map(|t| [t.task_id.clone(), t.local_id.clone()])
        .collect();
    for (tid, upd) in &task_updates {
        if known_ids.contains(tid) {
            continue;
        }
        let status = upd.get("status").and_then(|v| v.as_str()).unwrap_or("pending").to_string();
        let summary = upd.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let error = upd
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let duration_ms = upd.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(0);
        let started_at = upd.get("startedAt").and_then(|v| v.as_i64());
        let finished_at = upd.get("finishedAt").and_then(|v| v.as_i64());
        let usage = upd.get("usage").map(usage_from_value).unwrap_or_default();
        live_tasks.push(TeamLiveTask {
            task_id: tid.clone(),
            local_id: upd
                .get("localId")
                .and_then(|v| v.as_str())
                .unwrap_or(tid.as_str())
                .to_string(),
            objective: upd
                .get("objective")
                .and_then(|v| v.as_str())
                .unwrap_or("验证任务")
                .to_string(),
            kind: upd.get("kind").and_then(|v| v.as_str()).unwrap_or("verify").to_string(),
            depends_on: Vec::new(),
            write_scope: Vec::new(),
            resources: Vec::new(),
            acceptance_ids: Vec::new(),
            agent: None,
            changed_files: string_list(upd, &["changedFiles", "changed_files"]),
            contracts: string_list(upd, &["contracts"]),
            status,
            text: summary.clone(),
            summary,
            error,
            started_at,
            finished_at,
            duration_ms,
            usage,
            tools: Vec::new(),
            pending_approvals: Vec::new(),
            pending_question: None,
        });
    }
    let plan_json = json!({
        "objective": objective,
        "acceptanceCriteria": acceptance_criteria,
        "contracts": plan_meta.get("contracts").cloned().unwrap_or_else(|| json!([])),
        "tasks": plan_json_tasks,
    });
    let status = run
        .as_ref()
        .map(|r| r.status.as_str().to_string())
        .or_else(|| result_payload.as_ref().and_then(|r| r.get("status")).and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_else(|| "completed".into());
    let started_at = plan_time.unwrap_or_else(now_ms);
    let finished_at = result_time.or_else(|| run.as_ref().map(|r| r.updated_at));
    let duration_ms = result_payload
        .as_ref()
        .and_then(|r| r.get("durationMs"))
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| finished_at.map(|f| (f - started_at).max(0) as u64).unwrap_or(0));
    let failures = result_payload
        .as_ref()
        .and_then(|r| r.get("failures"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let error = result_payload
        .as_ref()
        .and_then(|r| r.get("error"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let model = result_payload
        .as_ref()
        .and_then(|r| r.get("model"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| plan_meta.get("model").and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_default();
    let verification_item = verification
        .last()
        .cloned()
        .or_else(|| result_payload.as_ref().and_then(|r| r.get("verification")).filter(|v| !v.is_null()).cloned());
    let change_set = result_payload.as_ref().and_then(|r| r.get("changeSet")).filter(|v| !v.is_null()).cloned();
    let dirty_at_start = string_list(&plan_meta, &["dirtyAtStart"]);
    let team = TeamLive {
        run_id: run_id.to_string(),
        running: false,
        status,
        objective,
        plan: plan_json,
        max_agents: plan_meta.get("maxAgents").and_then(|v| v.as_u64()).unwrap_or(2) as usize,
        verify_level: plan_meta.get("verifyLevel").and_then(|v| v.as_str()).map(str::to_string),
        model,
        started_at,
        finished_at,
        duration_ms,
        tasks: live_tasks,
        verification: verification_item,
        failures,
        error,
        change_set,
        dirty_at_start,
    };
    Some(team.json())
}

#[cfg(test)]
#[path = "team_tests.rs"]
mod tests;
