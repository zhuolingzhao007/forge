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
        let system_prompt = format!(
            "You are a Forge Mission worker executing task {}.\nObjective: {}\nTask card: {}\nRules:\n- Only modify files matching the write scope: {}.\n- Read files before editing; use write_file/edit_file to make changes.\n- When finished, reply with a concise summary of the changes. Do not ask questions.",
            task.id, task.card.objective, card_json, scope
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
                model: model_from_settings(&forge),
                thinking_level: Some("medium".into()),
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
                "agent.textDelta" => assistant_text.push_str(event_field(params, "text")),
                "agent.toolStarted" => {
                    let name = event_field(params, "name");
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
        let _ = runtime.close_session(&session_id).await;
        if let Some(err) = failure {
            return Err(err);
        }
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
        svc.execute(&mission_id, Command::AcceptAttempt { attempt_id: attempt_id.clone() }, "runner", None)?;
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
    let session_id = format!("mission-plan-{}-{}", mission_id, stage_id);
    let gateway = Arc::new(
        ToolGateway::new(&workspace, WritePolicy::Deny)
            .map_err(|e| e.to_string())?
            .with_sandbox_tier(forge_tools::SandboxTier::Workspace),
    );
    tool_router().register(&session_id, gateway);
    let result: Result<(), String> = async {
        let runtime = shared_runtime(&forge.data_dir).await?;
        let system_prompt = "You are the Forge Mission planner. Analyze the goal and the workspace (read-only tools only) and produce a task DAG. Reply with ONLY a JSON object, no prose, no markdown fences:\n{\"tasks\":[{\"id\":\"T1\",\"objective\":\"...\",\"dependsOn\":[],\"writeScope\":[\"src/**\"],\"risk\":\"low\",\"verifyLevel\":2}]}\nRules: 1-5 tasks; unique ids T1..; dependsOn references only earlier ids; writeScope are concrete repo-relative globs (never '**' or .git/.agent); risk is low|medium|high (high requires verifyLevel>=3); verifyLevel 1-5.";
        let user_prompt = format!(
            "Goal: {}\nProject root: {}\nProduce the JSON task plan now.",
            state.objective,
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
                system_prompt: system_prompt.into(),
                model: model_from_settings(&forge),
                thinking_level: Some("medium".into()),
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
                "agent.textDelta" => text.push_str(event_field(params, "text")),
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
        let _ = runtime.close_session(&session_id).await;
        if let Some(err) = failure {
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
        svc.execute(
            &mission_id,
            Command::AddTasks {
                plan_version: state.plan_version,
                tasks,
            },
            "planner",
            None,
        )?;
        Ok(())
    }
    .await;
    tool_router().unregister(&session_id);
    result
}
