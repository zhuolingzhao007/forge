use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_protocol::runtime::{ModelRef, SessionCreateParams};
use forge_tools::{ToolGateway, WritePolicy};
use serde_json::{json, Value};


use super::decide::Command;
use super::service::MissionService;
use super::state::MissionState;
use crate::ui_live::TokenUsage;
use crate::{accumulate_usage, event_field, shared_runtime, tokio_rt, tool_router};

static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static PLANNERS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Enable automatic Pi worker spawning (called once when the desktop app boots).
pub fn enable() {
    ENABLED.store(true, Ordering::SeqCst);
}

/// Auto-schedule queued attempts only when the app has enabled the runner.
pub fn auto_schedule(forge: &Arc<Forge>, state: &MissionState) {
    if ENABLED.load(Ordering::SeqCst) {
        schedule(forge, state);
    }
}

/// Spawn Pi SDK workers for every queued attempt. Idempotent per attempt id.
pub fn schedule(forge: &Arc<Forge>, state: &MissionState) {
    if state.status != super::state::STATUS_RUNNING {
        return;
    }
    maybe_plan(forge, state);
    for attempt in &state.attempts {
        if attempt.status != "queued" {
            continue;
        }
        if state
            .tournaments
            .iter()
            .any(|t| matches!(t.status.as_str(), "running" | "judging") && t.variants.iter().any(|v| v.attempt_id == attempt.id))
        {
            // tournament variants are driven by the competition judge via API
            continue;
        }
        let key = attempt.id.clone();
        if !RUNNING.lock().unwrap().insert(key.clone()) {
            continue;
        }
        let forge_c = forge.clone();
        let mission_id = state.id.clone();
        let attempt_id = attempt.id.clone();
        tokio_rt().spawn(async move {
            let svc = MissionService::new(&forge_c);
            if let Err(err) = run_attempt(forge_c.clone(), mission_id.clone(), attempt_id.clone()).await {
                let _ = svc.execute(
                    &mission_id,
                    Command::FailAttempt {
                        attempt_id: attempt_id.clone(),
                        reason: err.chars().take(240).collect::<String>(),
                    },
                    "runner",
                    None,
                );
            }
            RUNNING.lock().unwrap().remove(&attempt_id);
            if let Ok(st) = svc.state(&mission_id) {
                schedule(&forge_c, &st);
            }
        });
    }
}

fn model_from_settings(forge: &Forge) -> Option<ModelRef> {
    let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
    let raw = settings.model?;
    let (provider, id) = raw.split_once("::")?;
    Some(ModelRef { provider: provider.to_string(), id: id.to_string() })
}

fn trace(forge: &Forge, mission_id: &str, attempt_id: &str, kind: &str, tool: Option<&str>, text: &str) {
    let text: String = text.chars().take(2000).collect();
    let _ = forge
        .storage
        .mission_trace_append(mission_id, attempt_id, crate::now_ms(), kind, tool, &text);
}

fn recent_messages(state: &MissionState) -> String {
    let list: Vec<&super::state::MessageState> = state.messages.iter().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    list.iter().map(|m| format!("- {}", m.text)).collect::<Vec<_>>().join("\n")
}

fn model_for(state: &MissionState, forge: &Forge) -> Option<ModelRef> {
    if let Some(raw) = state.policy.get("model").and_then(|v| v.as_str()) {
        if let Some((provider, id)) = raw.split_once("::") {
            return Some(ModelRef { provider: provider.to_string(), id: id.to_string() });
        }
    }
    model_from_settings(forge)
}

fn project_context(workspace: &std::path::Path, state: &MissionState) -> String {
    let mut ctx = String::new();
    let mut relevant: Vec<String> = Vec::new();
    for t in state.tasks.iter().filter(|t| !matches!(t.status.as_str(), "stale" | "superseded")) {
        relevant.extend(t.card.write_scope.iter().cloned());
        relevant.extend(t.card.read_scope.iter().cloned());
    }
    relevant.extend(crate::handlers::extract_relevant_paths(&state.objective));
    for m in &state.messages {
        relevant.extend(crate::handlers::extract_relevant_paths(&m.text));
    }
    let rules = crate::handlers::workspace_instruction_files_for(workspace, &relevant);
    if !rules.is_empty() {
        ctx.push_str("\n\n[Project rules]\n");
        for file in rules {
            ctx.push_str(&format!("--- {} ---\n{}\n", file.name, file.content));
            if ctx.chars().count() > 8000 {
                break;
            }
        }
    }
    if let Some(index) = crate::handlers::nested_instruction_index(workspace) {
        ctx.push_str("\n\n[Nested instruction files index]\n");
        ctx.push_str(&index);
    }
    if let Some(map) = crate::mentions::repo_map_item(workspace, 80) {
        ctx.push_str("\n\n[Repository map]\n");
        ctx.push_str(&map.content);
    }
    if let Some(atts) = state.policy.get("attachments").and_then(|v| v.as_array()) {
        ctx.push_str("\n\n[User attachments]\n");
        for a in atts {
            if let Some(name) = a.get("name").and_then(|v| v.as_str()) {
                ctx.push_str(&format!("- {name} ({})\n", a.get("mimeType").and_then(|v| v.as_str()).unwrap_or("")));
                if let Some(t) = a.get("text").and_then(|v| v.as_str()) {
                    if !t.is_empty() {
                        ctx.push_str(t);
                        ctx.push('\n');
                    }
                }
            }
        }
    }
    ctx.chars().take(9000).collect()
}

async fn run_attempt(forge: Arc<Forge>, mission_id: String, attempt_id: String) -> Result<(), String> {
    let svc = MissionService::new(&forge);
    let state = svc.state(&mission_id)?;
    let attempt = state
        .attempts
        .iter()
        .find(|a| a.id == attempt_id)
        .ok_or_else(|| format!("attempt not found: {attempt_id}"))?
        .clone();
    if attempt.status != "queued" {
        return Ok(());
    }
    let task = state
        .tasks
        .iter()
        .find(|t| Some(&t.id) == attempt.task_id.as_ref())
        .ok_or_else(|| format!("task not found for attempt {attempt_id}"))?
        .clone();
    // Mark the attempt running before spawning the session.
    svc.execute(
        &mission_id,
        Command::StartAttempt {
            attempt_id: attempt_id.clone(),
            run_id: None,
            snap_start: None,
        },
        "runner",
        None,
    )?;

    let projects = forge.storage.list_projects().map_err(|e| e.to_string())?;
    let project = projects
        .into_iter()
        .find(|p| p.id.as_str() == state.project_id)
        .ok_or_else(|| format!("project not found: {}", state.project_id))?;
    let workspace = PathBuf::from(&project.root);
    if !workspace.is_dir() {
        return Err(format!("workspace not found: {}", workspace.display()));
    }

    trace(&forge, &mission_id, &attempt_id, "status", None, &format!("开始执行任务：{}", task.card.objective));
    let session_id = format!("mission-{}-{}", mission_id, attempt_id);
    let gateway = Arc::new(
        ToolGateway::new(&workspace, WritePolicy::Allow)
            .map_err(|e| e.to_string())?
            .with_write_scope(task.card.write_scope.clone())
            .with_sandbox_tier(forge_tools::SandboxTier::Workspace),
    );
    tool_router().register(&session_id, gateway);

    let result: Result<(), String> = async {
        let runtime = shared_runtime(&forge.data_dir).await?;
        let card_json = serde_json::to_string(&task.card).unwrap_or_default();
        let scope = task.card.write_scope.join(", ");
        let context = project_context(&workspace, &state);
        let convo = recent_messages(&state);
        let convo_block = if convo.is_empty() { String::new() } else { format!("\n\n[User conversation / follow-up instructions]\n{convo}") };
        let system_prompt = format!(
            "You are a Forge Mission worker executing task {}.\nObjective: {}\nTask card: {}\nRules:\n- Only modify files matching the write scope: {}.\n- Read files before editing; use write_file/edit_file to make changes.\n- When finished, reply with a concise summary of the changes. Do not ask questions.{}{}\n",
            task.id, task.card.objective, card_json, scope, context, convo_block
        );
        let user_prompt = format!(
            "Execute task {}: {}\nWrite scope: {}.",
            task.id, task.card.objective, scope
        );
        let tools = forge_tools::session_tool_names(false);
        let created = runtime
            .create_session(SessionCreateParams {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt,
                model: model_for(&state, &forge),
                thinking_level: state.policy.get("thinkingLevel").and_then(|v| v.as_str()).map(str::to_string).or_else(|| Some("medium".into())),
                skills: vec![],
                tools,
                persistence: None,
            })
            .await
            .map_err(|e| e.to_string())?;
        let _ = created;
        let invocation_id = format!("mission-{}-{}", mission_id, attempt_id);
        let mut rx = runtime.subscribe();
        let accepted = runtime
            .prompt_with_images(&session_id, &invocation_id, &user_prompt, vec![])
            .await
            .map_err(|e| e.to_string())?;
        if !accepted.accepted {
            return Err("runtime rejected mission prompt".into());
        }
        let started = Instant::now();
        let mut changed: Vec<String> = Vec::new();
        let mut assistant_text = String::new();
        let mut usage = TokenUsage::default();
        let mut failure: Option<String> = None;
        let mut last_status_check = Instant::now();
        let mut text_buf = String::new();
        let mut last_text_flush = Instant::now();
        loop {
            if started.elapsed() > Duration::from_secs(300) {
                let _ = runtime.abort(&session_id).await;
                failure = Some("attempt timed out after 300s".into());
                break;
            }
            if last_status_check.elapsed() >= Duration::from_secs(2) {
                last_status_check = Instant::now();
                if let Ok(st) = svc.state(&mission_id) {
                    if st.status == "cancelled" {
                        let _ = runtime.abort(&session_id).await;
                        failure = Some("mission cancelled".into());
                        break;
                    }
                }
            }
            let event = match tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
                Err(_) => continue,
                Ok(Ok(e)) => e,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                    failure = Some("runtime event stream closed".into());
                    break;
                }
            };
            let params = &event.params;
            if event_field(params, "sessionId") != session_id
                || event_field(params, "invocationId") != invocation_id
            {
                continue;
            }
            match event.method.as_str() {
                "agent.textDelta" => {
                    let delta = event_field(params, "text");
                    assistant_text.push_str(delta);
                    text_buf.push_str(delta);
                    if last_text_flush.elapsed() >= Duration::from_millis(700) || text_buf.chars().count() > 320 {
                        trace(&forge, &mission_id, &attempt_id, "text", None, text_buf.trim());
                        text_buf.clear();
                        last_text_flush = Instant::now();
                    }
                }
                "agent.toolStarted" => {
                    let name = event_field(params, "name");
                    let args = params.get("arguments");
                    let detail = args
                        .and_then(|a| a.get("path").or_else(|| a.get("command")).or_else(|| a.get("pattern")))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| args.map(|a| a.to_string()).unwrap_or_default());
                    trace(&forge, &mission_id, &attempt_id, "tool", Some(name), &detail.chars().take(180).collect::<String>());
                    if matches!(name, "write_file" | "edit_file" | "replace_symbol_body") {
                        if let Some(path) = params
                            .get("arguments")
                            .and_then(|a| a.get("path"))
                            .and_then(|v| v.as_str())
                        {
                            let p = path.trim_start_matches("./").to_string();
                            if !changed.contains(&p) {
                                changed.push(p);
                            }
                        }
                    }
                }
                "agent.usage" => accumulate_usage(&mut usage, params),
                "agent.completed" => break,
                "agent.aborted" => {
                    failure = Some("agent aborted".into());
                    break;
                }
                "agent.failed" => {
                    let err = event_field(params, "error");
                    failure = Some(if err.is_empty() { "agent failed".into() } else { err.to_string() });
                    break;
                }
                _ => {}
            }
        }
        if !text_buf.trim().is_empty() {
            trace(&forge, &mission_id, &attempt_id, "text", None, text_buf.trim());
        }
        let _ = runtime.close_session(&session_id).await;
        if let Some(err) = failure {
            trace(&forge, &mission_id, &attempt_id, "status", None, &format!("执行失败：{err}"));
            return Err(err);
        }
        trace(&forge, &mission_id, &attempt_id, "status", None, "Agent 已完成，正在提交结果");
        let objective = task.card.objective.as_str();
        let verification_only = matches!(task.card.kind.as_str(), "verify" | "test" | "audit" | "review")
            || objective.contains("不修改")
            || objective.contains("不要修改")
            || objective.contains("只读")
            || objective.contains("核验")
            || objective.contains("校验");
        if changed.is_empty() && !verification_only {
            return Err("worker produced no file changes".into());
        }
        let summary: String = assistant_text.trim().chars().take(400).collect();
        svc.execute(
            &mission_id,
            Command::SubmitAttempt {
                attempt_id: attempt_id.clone(),
                changed_files: changed,
                summary,
                tokens: usage.total as i64,
                cost_usd: usage.cost_usd,
            },
            "runner",
            None,
        )?;
        // W2 scope verification is enforced at submit; accept and merge immediately.
        let accepted_state = svc.execute(&mission_id, Command::AcceptAttempt { attempt_id: attempt_id.clone() }, "runner", None)?;
        let merged = accepted_state.tasks.iter().find(|t| t.id == task.id).map(|t| t.status.clone()).unwrap_or_default();
        trace(&forge, &mission_id, &attempt_id, "status", None, &format!("任务 {} 已提交并合并（状态：{merged}）", task.id));
        Ok(())
    }
    .await;
    tool_router().unregister(&session_id);
    result
}


fn maybe_plan(forge: &Arc<Forge>, state: &MissionState) {
    if state.status != super::state::STATUS_RUNNING {
        return;
    }
    let Some(stage) = state.active_stage() else { return; };
    if stage.kind != "plan" {
        return;
    }
    if state
        .tasks
        .iter()
        .any(|t| !matches!(t.status.as_str(), "stale" | "superseded"))
    {
        return;
    }
    if state
        .inbox
        .iter()
        .any(|i| i.status == "open" && i.kind == "planner_error")
    {
        return;
    }
    let key = format!("{}:{}", state.id, stage.id);
    if !PLANNERS.lock().unwrap().insert(key.clone()) {
        return;
    }
    let forge_c = forge.clone();
    let mission_id = state.id.clone();
    let stage_id = stage.id.clone();
    tokio_rt().spawn(async move {
        let svc = MissionService::new(&forge_c);
        if let Err(err) = run_planner(forge_c.clone(), mission_id.clone(), stage_id.clone()).await {
            let _ = svc.execute(
                &mission_id,
                Command::OpenInbox {
                    kind: "planner_error".into(),
                    blocking: true,
                    payload: json!({"stageId": stage_id, "error": err.chars().take(300).collect::<String>()}),
                },
                "planner",
                None,
            );
        }
        PLANNERS.lock().unwrap().remove(&key);
    });
}

async fn run_planner(forge: Arc<Forge>, mission_id: String, stage_id: String) -> Result<(), String> {
    let svc = MissionService::new(&forge);
    let state = svc.state(&mission_id)?;
    let projects = forge.storage.list_projects().map_err(|e| e.to_string())?;
    let project = projects
        .into_iter()
        .find(|p| p.id.as_str() == state.project_id)
        .ok_or_else(|| format!("project not found: {}", state.project_id))?;
    let workspace = PathBuf::from(&project.root);
    if !workspace.is_dir() {
        return Err(format!("workspace not found: {}", workspace.display()));
    }
    let trace_id = format!("planner:{}", stage_id);
    trace(&forge, &mission_id, &trace_id, "status", None, "规划 Agent 开始阅读项目并拆分任务");
    let session_id = format!("mission-plan-{}-{}", mission_id, stage_id);
    let gateway = Arc::new(
        ToolGateway::new(&workspace, WritePolicy::Deny)
            .map_err(|e| e.to_string())?
            .with_sandbox_tier(forge_tools::SandboxTier::Workspace),
    );
    tool_router().register(&session_id, gateway);
    let result: Result<(), String> = async {
        let runtime = shared_runtime(&forge.data_dir).await?;
        let context = project_context(&workspace, &state);
        let system_prompt = format!(
            "You are the Forge Mission planner. Analyze the goal and the workspace (read-only tools only) and produce a task DAG. Reply with ONLY a JSON object, no prose, no markdown fences:\n{{\"tasks\":[{{\"id\":\"T1\",\"objective\":\"...\",\"dependsOn\":[],\"writeScope\":[\"src/**\"],\"risk\":\"low\",\"verifyLevel\":2}}]}}\nRules: 1-5 tasks; unique ids T1..; dependsOn references only earlier ids; writeScope are concrete repo-relative globs (never '**' or .git/.agent); risk is low|medium|high (high requires verifyLevel>=3); verifyLevel 1-5. Verification-only tasks must say 不修改文件 in the objective. Use project rules and repository map below as context.{}",
            context
        );
        let convo = recent_messages(&state);
        let convo_block = if convo.is_empty() { String::new() } else { format!("\nUser follow-up instructions:\n{convo}\n") };
        let user_prompt = format!(
            "Goal: {}\n{}\nProject root: {}\nProduce the JSON task plan now.",
            state.objective,
            convo_block,
            workspace.display()
        );
        let tools: Vec<String> = forge_tools::session_tool_names(false)
            .into_iter()
            .filter(|n| !matches!(n.as_str(), "write_file" | "edit_file" | "replace_symbol_body" | "run_command" | "screenshot" | "web_search" | "mcp_call"))
            .collect();
        runtime
            .create_session(SessionCreateParams {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt,
                model: model_for(&state, &forge),
                thinking_level: state.policy.get("thinkingLevel").and_then(|v| v.as_str()).map(str::to_string).or_else(|| Some("medium".into())),
                skills: vec![],
                tools,
                persistence: None,
            })
            .await
            .map_err(|e| e.to_string())?;
        let invocation_id = format!("mission-plan-{}-{}", mission_id, stage_id);
        let mut rx = runtime.subscribe();
        let accepted = runtime
            .prompt_with_images(&session_id, &invocation_id, &user_prompt, vec![])
            .await
            .map_err(|e| e.to_string())?;
        if !accepted.accepted {
            return Err("runtime rejected planner prompt".into());
        }
        let started = Instant::now();
        let mut text = String::new();
        let mut failure: Option<String> = None;
        let mut buf = String::new();
        let mut last_flush = Instant::now();
        loop {
            if started.elapsed() > Duration::from_secs(180) {
                let _ = runtime.abort(&session_id).await;
                failure = Some("planner timed out".into());
                break;
            }
            let event = match tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
                Err(_) => continue,
                Ok(Ok(e)) => e,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                    failure = Some("runtime event stream closed".into());
                    break;
                }
            };
            let params = &event.params;
            if event_field(params, "sessionId") != session_id
                || event_field(params, "invocationId") != invocation_id
            {
                continue;
            }
            match event.method.as_str() {
                "agent.textDelta" => {
                    let delta = event_field(params, "text");
                    text.push_str(delta);
                    buf.push_str(delta);
                    if last_flush.elapsed() >= Duration::from_millis(700) || buf.chars().count() > 320 {
                        trace(&forge, &mission_id, &trace_id, "text", None, buf.trim());
                        buf.clear();
                        last_flush = Instant::now();
                    }
                }
                "agent.toolStarted" => {
                    let name = event_field(params, "name");
                    let args = params.get("arguments");
                    let detail = args
                        .and_then(|a| a.get("path").or_else(|| a.get("pattern")).or_else(|| a.get("file")))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| args.map(|a| a.to_string()).unwrap_or_default());
                    trace(&forge, &mission_id, &trace_id, "tool", Some(name), &detail.chars().take(180).collect::<String>());
                }
                "agent.completed" => break,
                "agent.aborted" => {
                    failure = Some("planner aborted".into());
                    break;
                }
                "agent.failed" => {
                    failure = Some(event_field(params, "error").to_string());
                    break;
                }
                _ => {}
            }
        }
        if !buf.trim().is_empty() {
            trace(&forge, &mission_id, &trace_id, "text", None, buf.trim());
        }
        let _ = runtime.close_session(&session_id).await;
        if let Some(err) = failure {
            trace(&forge, &mission_id, &trace_id, "status", None, &format!("规划失败：{err}"));
            return Err(err);
        }
        let start = text.find('{').ok_or_else(|| format!("planner returned no JSON: {}", text.chars().take(120).collect::<String>()))?;
        let end = text.rfind('}').ok_or_else(|| "planner JSON incomplete".to_string())?;
        let parsed: Value = serde_json::from_str(&text[start..=end]).map_err(|e| format!("planner JSON invalid: {e}"))?;
        let arr = parsed
            .get("tasks")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "planner JSON missing tasks[]".to_string())?;
        let tasks: Vec<super::events::TaskCard> = arr
            .iter()
            .map(|v| serde_json::from_value::<super::events::TaskCard>(v.clone()).map_err(|e| format!("invalid task card: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        if tasks.is_empty() {
            return Err("planner returned no tasks".into());
        }
        let count = tasks.len();
        let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
        svc.execute(
            &mission_id,
            Command::AddTasks {
                plan_version: state.plan_version,
                tasks,
            },
            "planner",
            None,
        )?;
        trace(&forge, &mission_id, &trace_id, "status", None, &format!("已生成 {count} 个任务：{}", ids.join(", ")));
        Ok(())
    }
    .await;
    tool_router().unregister(&session_id);
    result
}
