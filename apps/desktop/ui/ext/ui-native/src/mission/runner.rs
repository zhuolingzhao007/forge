use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_tools::WritePolicy;
use serde_json::{json, Value};

use super::decide::Command;
use super::review;
use super::approval::{self, MissionApprovalGate, MissionWriteGuard};
use super::service::MissionService;
use super::state::MissionState;
use crate::services::agent_session::{run_prompt_session, LoopControl, SessionSpec};
use crate::services::profile::resolve_execution;
use crate::{event_field, tokio_rt, tool_router};

static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static PLANNERS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static REVIEWERS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static ENABLED: AtomicBool = AtomicBool::new(false);
static MISSION_WORKERS: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

struct WorkerGuard(String);

impl WorkerGuard {
    fn enter(mission_id: &str) -> Self {
        *MISSION_WORKERS.lock().unwrap().entry(mission_id.to_string()).or_insert(0) += 1;
        Self(mission_id.to_string())
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = MISSION_WORKERS.lock() {
            if let Some(count) = map.get_mut(&self.0) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    map.remove(&self.0);
                }
            }
        }
    }
}

/// In-flight attempt/planner/reviewer tasks currently running for a mission.
pub(crate) fn active_worker_count(mission_id: &str) -> usize {
    MISSION_WORKERS.lock().ok().and_then(|m| m.get(mission_id).copied()).unwrap_or(0)
}

/// Enable automatic Pi worker spawning (called once when the desktop app boots).
pub fn enable() {
    ENABLED.store(true, Ordering::SeqCst);
    forge_mission::set_schedule_hook(|forge, state| schedule(forge, state));
}

/// Runs kernel recovery once and re-schedules queued attempts of running missions.
pub fn ensure_recovered(forge: &Arc<Forge>) -> Result<(), String> {
    forge_mission::service::ensure_recovered(forge)?;
    for state in forge_mission::service::running_states(forge)? {
        auto_schedule(forge, &state);
    }
    Ok(())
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
        evict_warm_sessions_for_mission(forge.data_dir.clone(), &state.id);
        return;
    }
    maybe_plan(forge, state);
    maybe_review(forge, state);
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
            let _worker_guard = WorkerGuard::enter(&mission_id);
            let svc = MissionService::new(&forge_c);
            if let Err(err) = run_attempt(forge_c.clone(), mission_id.clone(), attempt_id.clone()).await {
                let still_active = svc
                    .state(&mission_id)
                    .ok()
                    .and_then(|st| {
                        st.attempts
                            .into_iter()
                            .find(|a| a.id == attempt_id)
                            .map(|a| st.status == "running" && matches!(a.status.as_str(), "queued" | "running"))
                    })
                    .unwrap_or(false);
                if still_active {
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
            }
            approval::release_for_attempt(&mission_id, &attempt_id);
            RUNNING.lock().unwrap().remove(&attempt_id);
            if let Ok(st) = svc.state(&mission_id) {
                schedule(&forge_c, &st);
            }
            // Offload heavy trace scan + evolution observation aggregation off the DAG critical path.
            tokio_rt().spawn(async move {
                observe_terminal_attempt(&forge_c, &mission_id, &attempt_id);
            });
        });
    }
}

/// Collect deterministic observations for a finished attempt (idempotent per
/// attempt id) and trigger coalesced background proposal drafting.
fn observe_terminal_attempt(forge: &Arc<Forge>, mission_id: &str, attempt_id: &str) {
    let svc = MissionService::new(forge);
    let Ok(st) = svc.state(mission_id) else {
        return;
    };
    let Some(attempt) = st
        .attempts
        .iter()
        .find(|a| a.id == attempt_id && !matches!(a.status.as_str(), "queued" | "running" | "submitted"))
    else {
        return;
    };
    let attempt_number = st
        .attempts
        .iter()
        .filter(|a| a.task_id == attempt.task_id)
        .position(|a| a.id == attempt_id)
        .map(|i| (i + 1) as i64)
        .unwrap_or(1);
    let mut tool_events: Vec<(String, String)> = Vec::new();
    if let Ok(rows) = forge.storage.mission_trace_list(mission_id, 0, 20_000) {
        for row in rows {
            if row.get("attemptId").and_then(|v| v.as_str()) != Some(attempt_id) {
                continue;
            }
            if let Some(tool) = row.get("tool").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                tool_events.push((
                    tool.to_string(),
                    row.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                ));
            }
        }
    }
    let input = forge_application::MissionAttemptObservationInput {
        mission_id: st.id.clone(),
        project_id: st.project_id.clone(),
        task_id: attempt.task_id.clone().unwrap_or_default(),
        attempt_id: attempt.id.clone(),
        attempt_number,
        status: attempt.status.clone(),
        reason: attempt.reason.clone(),
        summary: attempt.summary.clone(),
        changed_files_count: attempt.changed_files.len(),
        tokens: attempt.tokens,
        cost_usd: attempt.cost,
        started_at: attempt.started_at,
        ended_at: attempt.ended_at,
        verification_passed: attempt.verification.as_ref().map(|v| v.passed),
        verification_summary: attempt.verification.as_ref().map(|v| v.summary.clone()),
        model: attempt.model.clone(),
        profile: attempt.profile.clone(),
        tool_events,
    };
    if let Err(err) = forge.observations().collect_mission_attempt(&input) {
        eprintln!("[mission-observe] collect failed for {attempt_id}: {err}");
        return;
    }
    if let Err(err) = forge.evolution().aggregate_opportunities() {
        eprintln!("[mission-observe] aggregate failed: {err}");
    }
    crate::evolution_auto::schedule_auto_draft();
}

pub(super) fn trace(forge: &Forge, mission_id: &str, attempt_id: &str, kind: &str, tool: Option<&str>, text: &str) {
    let text: String = text.chars().take(2000).collect();
    let _ = forge
        .storage
        .mission_trace_append(mission_id, attempt_id, crate::now_ms(), kind, tool, &text);
}

fn recent_messages(state: &MissionState) -> String {
    let list: Vec<&super::state::MessageState> = state.messages.iter().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    list.iter().map(|m| format!("- {}", m.text)).collect::<Vec<_>>().join("\n")
}

pub(super) fn tool_detail(params: &Value) -> String {
    let name = event_field(params, "name");
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    crate::summarize_args(name, &args).chars().take(180).collect()
}

fn context_for(workspace: &std::path::Path, state: &MissionState) -> String {
    super::context_packet::cached_workspace_context(workspace, state).to_string()
}

struct WarmTaskSession {
    session_id: String,
    workspace: PathBuf,
    model_key: String,
    parked_at: Instant,
}

static WARM_TASK_SESSIONS: LazyLock<Mutex<HashMap<(String, String), WarmTaskSession>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn pop_warm_session(mission_id: &str, task_id: &str, workspace: &Path, model_key: &str) -> Option<String> {
    let mut map = WARM_TASK_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let key = (mission_id.to_string(), task_id.to_string());
    let entry = map.remove(&key)?;
    if entry.workspace == workspace
        && entry.model_key == model_key
        && entry.parked_at.elapsed() < Duration::from_secs(240)
    {
        Some(entry.session_id)
    } else {
        None
    }
}

fn park_warm_session(mission_id: &str, task_id: &str, session_id: String, workspace: PathBuf, model_key: String) -> Option<String> {
    let mut map = WARM_TASK_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let old = map.insert(
        (mission_id.to_string(), task_id.to_string()),
        WarmTaskSession {
            session_id,
            workspace,
            model_key,
            parked_at: Instant::now(),
        },
    );
    old.map(|o| o.session_id)
}

pub(crate) fn evict_warm_sessions_for_mission(data_dir: PathBuf, mission_id: &str) {
    let stale: Vec<String> = {
        let mut map = WARM_TASK_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<(String, String)> = map
            .keys()
            .filter(|(mid, _)| mid == mission_id)
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|k| map.remove(&k).map(|v| v.session_id))
            .collect()
    };
    if stale.is_empty() {
        return;
    }
    tokio_rt().spawn(async move {
        for sid in stale {
            tool_router().unregister(&sid);
            crate::services::agent_session::close_runtime_session(&data_dir, &sid).await;
        }
    });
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
    let project_root = PathBuf::from(&project.root);
    if !project_root.is_dir() {
        return Err(format!("workspace not found: {}", project_root.display()));
    }
    let verification_only_pre = forge_mission::guard::is_verification_only(&task.card);
    let parallel_attempts = state
        .attempts
        .iter()
        .filter(|a| matches!(a.status.as_str(), "queued" | "running"))
        .count();
    let isolated_slot = if !verification_only_pre && parallel_attempts > 1 {
        let pool = forge_workspace::SlotPool::new(forge.data_dir.join("slots"), 8);
        match pool.acquire(&project_root) {
            Ok(slot) => Some(slot),
            Err(err) => {
                trace(&forge, &mission_id, &attempt_id, "status", None, &format!("工作区槽位不可用，回退共享目录：{err}"));
                None
            }
        }
    } else {
        None
    };
    let workspace = isolated_slot
        .as_ref()
        .map(|s| s.path.clone())
        .unwrap_or_else(|| project_root.clone());

    trace(&forge, &mission_id, &attempt_id, "status", None, &format!("开始执行任务：{}", task.card.objective));
    let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
    let mut profile = resolve_execution(&settings, Some(&state.policy), None, None);
    crate::services::profile::apply_evolved_model_preference(&forge.data_dir, Some(&state.policy), &mut profile);
    let model_key = profile
        .model
        .as_ref()
        .map(|m| format!("{}::{}", m.provider, m.id))
        .unwrap_or_else(|| "auto".into());
    let warm_session_id = if isolated_slot.is_none() {
        pop_warm_session(&mission_id, &task.id, &workspace, &model_key)
    } else {
        None
    };
    let reusing_warm = warm_session_id.is_some();
    let session_id = warm_session_id.unwrap_or_else(|| format!("mission-{}-{}", mission_id, attempt_id));
    let write_policy = match profile.approval_policy.as_str() {
        "readonly" => WritePolicy::Deny,
        "ask" => WritePolicy::Ask(Arc::new(MissionApprovalGate::new(
            forge.clone(),
            mission_id.clone(),
            attempt_id.clone(),
        ))),
        _ => WritePolicy::Allow,
    };
    let gateway = crate::services::gateway::scoped_gateway_with_storage(
        &workspace,
        &forge.data_dir,
        write_policy,
        Some(task.card.write_scope.clone()),
        forge_tools::SandboxTier::parse(&profile.sandbox_tier),
        Some(Arc::new(MissionWriteGuard::new(
            forge.clone(),
            mission_id.clone(),
            attempt_id.clone(),
        ))),
        Some(forge.storage.clone()),
    )?;
    if reusing_warm {
        tool_router().rebind(&session_id, gateway.clone());
    } else {
        tool_router()
            .register(&session_id, gateway.clone())
            .map_err(|e| e.to_string())?;
    }
    let profile_for_spec = profile.clone();
    let mut keep_session_parked = false;
    let mut session_still_open = false;

    let result: Result<(), String> = async {
        let card_json = serde_json::to_string(&task.card).unwrap_or_default();
        let scope = task.card.write_scope.join(", ");
        let auto_verify = super::verification::auto_verify_enabled(&state);
        let verification_only = forge_mission::guard::is_verification_only(&task.card);
        let verify_lvl = super::verification::clamp_level(task.card.verify_level);
        let prior_failures = super::verification::prior_failure_prompt(&state, &task.id, &attempt_id);
        let (create_spec, user_prompt) = if reusing_warm {
            // Warm KV-cache retry on the exact open Pi session: send ONLY the compact diagnostics
            // and any fresh user conversation context instead of re-sending 15KB of cold context.
            let convo = recent_messages(&state);
            let convo_block = if convo.is_empty() { String::new() } else { format!("\n\n[User follow-up]\n{convo}") };
            let retry_prompt = format!(
                "Execute task {} (warm retry — keep your existing context, fix ONLY the failing verification errors):\nWrite scope: {}{}{}",
                task.id, scope, prior_failures, convo_block
            );
            (None, retry_prompt)
        } else {
            let context = context_for(&workspace, &state);
            let convo = recent_messages(&state);
            let convo_block = if convo.is_empty() { String::new() } else { format!("\n\n[User conversation / follow-up instructions]\n{convo}") };
            let mcp_servers: Vec<String> = forge_tools::configured_servers(&workspace, Some(&forge.data_dir))
                .ok()
                .map(|list| {
                    list.iter()
                        .filter_map(|s| s.get("name").and_then(|n| n.as_str()).map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let has_mcp = !mcp_servers.is_empty();
            let mcp_hint = if has_mcp {
                format!(
                    "\n- Configured external MCP servers: {}. Discover schemas with mcp_list_tools and call via mcp_call / mcp_read_resource.",
                    mcp_servers.join(", ")
                )
            } else {
                String::new()
            };
            let verify_rule = if auto_verify {
                "- Forge automatically runs VerificationEngine on the project before merging; do NOT run full workspace test suites via run_command (only run fast targeted single-file/crate checks if needed)."
            } else {
                "- Ensure your changes compile and pass relevant checks before replying."
            };
            let system_prompt = format!(
                "You are a Forge Mission coding worker.\n\
                 Rules:\n\
                 - Only modify files matching the task's write scope.\n\
                 - Prefer batching independent tool calls in one turn (e.g., read_files + multi-hunk edit_file).\n\
                 - Avoid shell exploration commands (ls/find/grep/git status) when native search_code/list_files/read_file work.\n\
                 - Use write_file/edit_file with the blake3 sha256 expected_hash from read_file or pre-packed context.\n\
                 {verify_rule}\n\
                 - When finished, reply with a concise summary of the changes. Do not ask questions.{mcp_hint}{context}\n"
            );
            let packet = super::context_packet::build_task_context_packet(
                &workspace,
                &task.card.write_scope,
                &task.card.read_scope,
            );
            let prompt = format!(
                "Execute task {}: {}\nWrite scope: {}\nVerify level: L{}\nTask card: {}{}{}{}",
                task.id,
                task.card.objective,
                scope,
                verify_lvl,
                card_json,
                packet,
                convo_block,
                prior_failures
            );
            let spec = SessionSpec {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt,
                model: profile_for_spec.model,
                thinking_level: Some(profile_for_spec.thinking_level),
                skills: vec![],
                tools: forge_tools::worker_tool_names(has_mcp, false),
                persistence: None,
            };
            (Some(spec), prompt)
        };
        let keep_open_for_verify = auto_verify && !verification_only;
        let invocation_id = format!("mission-{}-{}", mission_id, attempt_id);
        let mut changed: Vec<String> = Vec::new();
        let mut pending_writes: HashMap<String, String> = HashMap::new();
        let mut text_buf = String::new();
        let mut last_text_flush = Instant::now();
        let mut sent_steer_count = 0usize;
        let run = crate::services::agent_session::run_prompt_turn(
            &forge.data_dir,
            &session_id,
            create_spec,
            &invocation_id,
            &user_prompt,
            Vec::new(),
            Duration::from_secs(300),
            keep_open_for_verify,
            |method, params, _state| {
                match method {
                    "agent.textDelta" => {
                        let delta = event_field(params, "text");
                        text_buf.push_str(delta);
                        if last_text_flush.elapsed() >= Duration::from_millis(700) || text_buf.chars().count() > 320 {
                            trace(&forge, &mission_id, &attempt_id, "text", None, text_buf.trim());
                            text_buf.clear();
                            last_text_flush = Instant::now();
                        }
                    }
                    "agent.usage" => {
                        crate::record_usage_span(&forge.storage, &mission_id, Some(&attempt_id), params);
                    }
                    "agent.compactionEnd" => {
                        gateway.clear_read_ledger(&session_id);
                    }
                    "agent.toolStarted" => {
                        let name = event_field(params, "name");
                        trace(&forge, &mission_id, &attempt_id, "tool", Some(name), &tool_detail(params));
                        if matches!(name, "write_file" | "edit_file" | "replace_symbol_body") {
                            if let Some(path) = params
                                .get("arguments")
                                .and_then(|a| a.get("path"))
                                .and_then(|v| v.as_str())
                            {
                                let call_id = params
                                    .get("toolCallId")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(name)
                                    .to_string();
                                pending_writes
                                    .insert(call_id, path.trim_start_matches("./").to_string());
                            }
                        }
                    }
                    "agent.toolFinished" => {
                        let name = event_field(params, "name");
                        let ok = !params
                            .get("isError")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if ok && matches!(name, "write_file" | "edit_file" | "replace_symbol_body") {
                            let call_id = params
                                .get("toolCallId")
                                .and_then(|v| v.as_str())
                                .unwrap_or(name)
                                .to_string();
                            if let Some(p) = pending_writes.remove(&call_id) {
                                if !changed.contains(&p) {
                                    changed.push(p);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                LoopControl::Continue
            },
            |_| {
                let Ok(st) = svc.state(&mission_id) else {
                    approval::release_for_mission(&mission_id);
                    return Some(LoopControl::Fail("mission deleted".into()));
                };
                if st.status != "running" {
                    approval::release_for_mission(&mission_id);
                    return Some(LoopControl::Fail(format!("mission {}", st.status)));
                }
                let active = st.attempts.iter().any(|a| {
                    a.id == attempt_id && matches!(a.status.as_str(), "running" | "takeover")
                });
                if !active {
                    approval::release_for_attempt(&mission_id, &attempt_id);
                    return Some(LoopControl::Fail("attempt no longer active".into()));
                }
                None
            },
            |_| {
                let Ok(st) = svc.state(&mission_id) else { return Vec::new() };
                let Some(att) = st.attempts.iter().find(|a| a.id == attempt_id) else { return Vec::new() };
                if att.steered.len() <= sent_steer_count {
                    return Vec::new();
                }
                let fresh: Vec<String> = att.steered[sent_steer_count..].to_vec();
                sent_steer_count = att.steered.len();
                for msg in &fresh {
                    trace(&forge, &mission_id, &attempt_id, "steer", None, &format!("↳ 收到你的补充指令：{msg}"));
                }
                fresh
            },
        )
        .await;
        if !text_buf.trim().is_empty() {
            trace(&forge, &mission_id, &attempt_id, "text", None, text_buf.trim());
        }
        let run = match run {
            Ok(r) => {
                session_still_open = keep_open_for_verify;
                r
            }
            Err(err) => {
                trace(&forge, &mission_id, &attempt_id, "status", None, &format!("执行失败：{err}"));
                return Err(err);
            }
        };
        if changed.is_empty() && !verification_only {
            return Err("worker produced no file changes".into());
        }

        // Pre-merge VerificationEngine gate at the task's verifyLevel (shift-left; runs outside mission lock).
        if super::verification::auto_verify_enabled(&state) && (!changed.is_empty() || verification_only) {
            let effective_level = forge
                .evolution()
                .workflow_policy_for_project(Some(state.project_id.as_str()))
                .effective_verify_level(task.card.verify_level);
            let lvl = super::verification::clamp_level(effective_level);
            trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                &format!("Agent 已完成，正在运行 L{lvl} 合并前自动验证…"),
            );
            match super::verification::verify_changes(
                &forge,
                &workspace,
                project.id.as_str(),
                effective_level,
                &changed,
            )
            .await
            {
                Ok(vout) => {
                    trace(&forge, &mission_id, &attempt_id, "status", None, &vout.summary);
                    let _ = svc.execute(
                        &mission_id,
                        Command::RecordAttemptVerification {
                            attempt_id: attempt_id.clone(),
                            verification: vout.record.clone(),
                        },
                        "runner",
                        None,
                    );
                    // User may have paused/cancelled/rolled back while verification ran — never act on stale state.
                    let fresh = svc.state(&mission_id)?;
                    let attempt_running = fresh.attempts.iter().any(|a| a.id == attempt_id && a.status == "running");
                    if fresh.status != "running" || !attempt_running {
                        return Ok(());
                    }
                    if vout.ran_checks && !vout.passed {
                        let next = svc.execute(
                            &mission_id,
                            Command::FailAttempt {
                                attempt_id: attempt_id.clone(),
                                reason: vout.failure_reason.clone(),
                            },
                            "runner",
                            None,
                        )?;
                        if super::verification::task_stopped_retrying(&next, &task.id) {
                            trace(&forge, &mission_id, &attempt_id, "status", None, "多次自动验证未通过，已暂停任务等待人工处理");
                            let _ = svc.execute(
                                &mission_id,
                                Command::Pause {
                                    reason: Some(format!(
                                        "任务 {} 自动验证多次未通过（最后失败：{}），已暂停。可在下方输入调整要求发送重试、点「继续」直接重试，或回滚到计划阶段重新规划",
                                        task.id, vout.summary
                                    )),
                                },
                                "runner",
                                None,
                            );
                        } else {
                            // Park the open warm Pi session (non-slot single-task path) so the immediate
                            // retry attempt reuses its KV cache instead of cold-starting.
                            if session_still_open && isolated_slot.is_none() {
                                if let Some(old_sid) = park_warm_session(
                                    &mission_id,
                                    &task.id,
                                    session_id.clone(),
                                    workspace.clone(),
                                    model_key.clone(),
                                ) {
                                    crate::services::agent_session::close_runtime_session(&forge.data_dir, &old_sid).await;
                                }
                                keep_session_parked = true;
                            }
                            trace(&forge, &mission_id, &attempt_id, "status", None, "验证未通过，已退回任务并携带错误诊断自动重试（复用暖会话）");
                        }
                        return Ok(());
                    }
                }
                Err(verr) => {
                    // Verification infrastructure/config error (e.g. broken project.toml), not worker code fault:
                    // end current attempt and pause so a queued retry only runs when the user resumes.
                    trace(&forge, &mission_id, &attempt_id, "status", None, &format!("自动验证执行异常：{verr}"));
                    let fresh = svc.state(&mission_id)?;
                    let attempt_active = fresh.attempts.iter().any(|a| a.id == attempt_id && matches!(a.status.as_str(), "running" | "queued"));
                    if fresh.status == "running" && attempt_active {
                        let _ = svc.execute(
                            &mission_id,
                            Command::FailAttempt {
                                attempt_id: attempt_id.clone(),
                                reason: format!("verification failed to execute engine checks (infrastructure, retry after fix): {}", verr.chars().take(300).collect::<String>()),
                            },
                            "runner",
                            None,
                        );
                        let after_fail = svc.state(&mission_id).unwrap_or(fresh);
                        if after_fail.status == "running" {
                            let _ = svc.execute(
                                &mission_id,
                                Command::Pause {
                                    reason: Some(format!("自动验证配置/执行异常（{verr}）。已暂停，请检查 .agent/project.toml 或验证环境后点击「继续」重试")),
                                },
                                "runner",
                                None,
                            );
                        }
                    }
                    return Ok(());
                }
            }
        }
        if let Some(slot) = &isolated_slot {
            slot.merge_back(&changed)
                .map_err(|e| format!("合并隔离槽位变更失败：{e}"))?;
        }
        trace(&forge, &mission_id, &attempt_id, "status", None, "验证检查完成，正在提交并合并结果");
        let summary: String = run.text.trim().chars().take(400).collect();
        svc.execute(
            &mission_id,
            Command::SubmitAttempt {
                attempt_id: attempt_id.clone(),
                changed_files: changed,
                summary,
                tokens: run.usage.total as i64,
                cost_usd: run.usage.cost_usd,
            },
            "runner",
            None,
        )?;
        let accepted_state = svc.execute(&mission_id, Command::AcceptAttempt { attempt_id: attempt_id.clone() }, "runner", None)?;
        let merged = accepted_state.tasks.iter().find(|t| t.id == task.id).map(|t| t.status.clone()).unwrap_or_default();
        trace(&forge, &mission_id, &attempt_id, "status", None, &format!("任务 {} 已提交并合并（状态：{merged}）", task.id));
        Ok(())
    }
    .await;
    if !keep_session_parked {
        tool_router().unregister_if(&session_id, &gateway);
        if session_still_open {
            crate::services::agent_session::close_runtime_session(&forge.data_dir, &session_id).await;
        }
    }
    result
}

fn maybe_plan(forge: &Arc<Forge>, state: &MissionState) {
    if state.status != super::state::STATUS_RUNNING {
        return;
    }
    if state.pending_followup.is_some() {
        let has_drafting_tasks = state.tasks.iter().any(|t| t.plan_version >= state.plan_version);
        if !has_drafting_tasks {
            let key = format!("{}:delta:{}", state.id, state.plan_version);
            if PLANNERS.lock().unwrap().insert(key.clone()) {
                spawn_planner_with_key(
                    forge.clone(),
                    state.id.clone(),
                    "delta".into(),
                    key,
                    true,
                );
            }
        }
        return;
    }
    let Some(stage) = state.active_stage() else { return };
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
    let key = format!("{}:{}:i{}", state.id, stage.id, stage.iteration);
    if !PLANNERS.lock().unwrap().insert(key.clone()) {
        return;
    }
    spawn_planner_with_key(forge.clone(), state.id.clone(), stage.id.clone(), key, false);
}

fn spawn_planner_with_key(
    forge: Arc<Forge>,
    mission_id: String,
    stage_id: String,
    key: String,
    is_delta: bool,
) {
    let forge_c = forge.clone();
    tokio_rt().spawn(async move {
        let _worker_guard = WorkerGuard::enter(&mission_id);
        let svc = MissionService::new(&forge_c);
        if let Err(err) = run_planner(forge_c.clone(), mission_id.clone(), stage_id.clone(), is_delta).await {
            if is_delta {
                trace(&forge_c, &mission_id, "planner", "status", None, &format!("增量规划失败：{err}"));
                let _ = svc.execute(
                    &mission_id,
                    Command::FailFollowUp {
                        reason: format!("增量规划失败：{err}"),
                    },
                    "planner",
                    None,
                );
            } else {
                let err_short: String = err.chars().take(300).collect();
                let _ = svc.execute(
                    &mission_id,
                    Command::OpenInbox {
                        kind: "planner_error".into(),
                        blocking: true,
                        payload: json!({"stageId": stage_id, "error": err_short}),
                    },
                    "planner",
                    None,
                );
                let _ = svc.execute(
                    &mission_id,
                    Command::Pause {
                        reason: Some(format!("规划失败：{err_short}")),
                    },
                    "planner",
                    None,
                );
            }
        }
        PLANNERS.lock().unwrap().remove(&key);
    });
}

fn maybe_review(forge: &Arc<Forge>, state: &MissionState) {
    for gate in state
        .gates
        .iter()
        .filter(|g| g.status == "waiting_review" && matches!(g.name.as_str(), "architect_review" | "redteam"))
    {
        let key = gate.id.clone();
        if !REVIEWERS.lock().unwrap().insert(key.clone()) {
            continue;
        }
        let forge_c = forge.clone();
        let mid = state.id.clone();
        let gid = gate.id.clone();
        let gate_name = gate.name.clone();
        tokio_rt().spawn(async move {
            let _worker_guard = WorkerGuard::enter(&mid);
            let svc = MissionService::new(&forge_c);
            if let Err(err) = review::run_review_gate(&forge_c, &mid, &gid, &gate_name).await {
                trace(&forge_c, &mid, &gid, "status", None, &format!("自动评审未完成：{}", err.chars().take(180).collect::<String>()));
                // Never fake-approve on error; pause with reason so user can Resume to retry cleanly.
                if let Ok(st) = svc.state(&mid) {
                    let still_waiting = st.gates.iter().any(|g| g.id == gid && g.status == "waiting_review");
                    if st.status == "running" && still_waiting {
                        let _ = svc.execute(
                            &mid,
                            Command::Pause {
                                reason: Some(review::review_pause_reason(&gate_name, &err)),
                            },
                            "reviewer",
                            None,
                        );
                    }
                }
            }
            REVIEWERS.lock().unwrap().remove(&key);
            if let Ok(st) = svc.state(&mid) {
                schedule(&forge_c, &st);
            }
        });
    }
}

async fn run_planner(forge: Arc<Forge>, mission_id: String, stage_id: String, is_delta: bool) -> Result<(), String> {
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
    let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
    let profile = resolve_execution(&settings, Some(&state.policy), None, None);
    let gateway = crate::services::gateway::scoped_gateway(
        &workspace,
        &forge.data_dir,
        WritePolicy::Deny,
        None,
        forge_tools::SandboxTier::parse(&profile.sandbox_tier),
        None,
    )?;
    tool_router()
        .register(&session_id, gateway.clone())
        .map_err(|e| e.to_string())?;
    let profile_for_spec = profile.clone();
    let result: Result<(), String> = async {
        let context = context_for(&workspace, &state);
        let system_prompt = format!(
            "You are the Forge Mission planner. Analyze the goal and workspace (read-only tools only) and produce a maximally parallel task DAG. Reply with ONLY a JSON object, no prose, no markdown fences:\n\
             {{\"tasks\":[{{\"id\":\"T1\",\"objective\":\"...\",\"dependsOn\":[],\"writeScope\":[\"src/**\"],\"readScope\":[],\"risk\":\"low\",\"verifyLevel\":2}}]}}\n\
             Rules:\n\
             - 1-5 tasks; unique ids T1..; dependsOn references ONLY genuine data/interface dependencies (NEVER chain independent files sequentially!).\n\
             - Small goals touching 1-2 tightly coupled files should be 1 single task, NOT split into serial tasks.\n\
             - Do NOT create separate verification-only or test-running LLM tasks — Forge runs deterministic VerificationEngine automatically.\n\
             - writeScope are concrete repo-relative globs (never '**' or .git/.agent); readScope lists key context files workers should receive immediately.\n\
             - risk is low|medium|high (high requires verifyLevel>=3); verifyLevel 1-5.\n\
             Use project rules and repository map below as context.{}",
            context
        );
        let convo = recent_messages(&state);
        let convo_block = if convo.is_empty() { String::new() } else { format!("\nUser follow-up instructions:\n{convo}\n") };
        let user_prompt = if is_delta {
            let done: Vec<String> = state
                .tasks
                .iter()
                .filter(|t| t.status == "merged")
                .map(|t| format!("- [{}] {} (files: {})", t.id, t.card.objective, t.card.write_scope.join(", ")))
                .collect();
            let latest_req = state.pending_followup.clone().unwrap_or_else(|| state.objective.clone());
            format!(
                "Existing goal context: {}\nAlready delivered and merged tasks (DO NOT redo or re-create these files from scratch; only touch them if strictly required for the new requirement):\n{}\n\nNEW user request (plan ONLY incremental tasks needed for this new request):\n{}\nProject root: {}\nProduce the JSON task plan for the NEW request only now.",
                state.objective,
                done.join("\n"),
                latest_req,
                workspace.display()
            )
        } else {
            format!(
                "Goal: {}\n{}\nProject root: {}\nProduce the JSON task plan now.",
                state.objective,
                convo_block,
                workspace.display()
            )
        };
        let tools: Vec<String> = review::readonly_tools();
        let spec = SessionSpec {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: workspace.to_string_lossy().into_owned(),
            system_prompt,
            model: profile_for_spec.model,
            thinking_level: Some(profile_for_spec.thinking_level),
            skills: vec![],
            tools,
            persistence: None,
        };
        let invocation_id = format!("mission-plan-{}-{}", mission_id, stage_id);
        let mut buf = String::new();
        let mut last_flush = Instant::now();
        let run = run_prompt_session(
            &forge.data_dir,
            spec,
            &invocation_id,
            &user_prompt,
            Vec::new(),
            Duration::from_secs(180),
            |method, params, _state| {
                match method {
                    "agent.textDelta" => {
                        buf.push_str(event_field(params, "text"));
                        if last_flush.elapsed() >= Duration::from_millis(700) || buf.chars().count() > 320 {
                            trace(&forge, &mission_id, &trace_id, "text", None, buf.trim());
                            buf.clear();
                            last_flush = Instant::now();
                        }
                    }
                    "agent.toolStarted" => {
                        let name = event_field(params, "name");
                        trace(&forge, &mission_id, &trace_id, "tool", Some(name), &tool_detail(params));
                    }
                    "agent.usage" => {
                        crate::record_usage_span(&forge.storage, &mission_id, Some(&trace_id), params);
                    }
                    _ => {}
                }
                LoopControl::Continue
            },
            |_| {
                let Ok(st) = svc.state(&mission_id) else {
                    return Some(LoopControl::Fail("mission deleted".into()));
                };
                if st.status != "running" {
                    return Some(LoopControl::Fail(format!("mission {}", st.status)));
                }
                None
            },
        )
        .await;
        if !buf.trim().is_empty() {
            trace(&forge, &mission_id, &trace_id, "text", None, buf.trim());
        }
        let run = match run {
            Ok(r) => r,
            Err(err) => {
                trace(&forge, &mission_id, &trace_id, "status", None, &format!("规划失败：{err}"));
                return Err(err);
            }
        };
        let text = run.text;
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
        let version = if is_delta {
            state.plan_version.max(1) + 1
        } else {
            state.plan_version.max(1)
        };
        svc.execute(
            &mission_id,
            Command::AddTasks {
                plan_version: version,
                tasks,
            },
            "planner",
            None,
        )?;
        let updated = svc.state(&mission_id).ok();
        if let Some(st) = updated {
            schedule(&forge, &st);
        }
        trace(&forge, &mission_id, &trace_id, "status", None, &format!("已生成 {count} 个任务：{}", ids.join(", ")));
        Ok(())
    }
    .await;
    tool_router().unregister_if(&session_id, &gateway);
    result
}
