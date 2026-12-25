//! Unified Mission/Team DAG runner (`MissionRunner`).
//!
//! Drives planning, parallel worker execution, fixed-slot CoW isolation, warm session retry,
//! pre-merge VerificationEngine checks, and review/redteam gates for BOTH Desktop and CLI.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::events::TaskCard;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, STATUS_RUNNING};
use forge_tools::{ToolGateway, WritePolicy};
use serde_json::{json, Value};

use crate::context::{build_task_context_packet, build_worker_system_prompt};
use crate::isolation::TaskWorkspace;
use crate::review::{self, readonly_tools};
use crate::runtime::{
    record_usage_span, run_prompt_turn_with_failover, LoopControl, SessionSpec,
};
use crate::verification;
use crate::{event_field, summarize_tool_detail, RunnerHooks};

static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static PLANNERS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static REVIEWERS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static MISSION_WORKERS: LazyLock<Mutex<HashMap<String, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct WarmTaskSession {
    session_id: String,
    workspace: PathBuf,
    model_key: String,
    parked_at: Instant,
}

static WARM_TASK_SESSIONS: LazyLock<Mutex<HashMap<(String, String), WarmTaskSession>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct WorkerGuard(String);

impl WorkerGuard {
    fn enter(mission_id: &str) -> Self {
        *MISSION_WORKERS
            .lock()
            .unwrap()
            .entry(mission_id.to_string())
            .or_insert(0) += 1;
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
pub fn active_worker_count(mission_id: &str) -> usize {
    MISSION_WORKERS
        .lock()
        .ok()
        .and_then(|m| m.get(mission_id).copied())
        .unwrap_or(0)
}

fn pop_warm_session(
    mission_id: &str,
    task_id: &str,
    workspace: &Path,
    model_key: &str,
) -> Option<String> {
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

fn park_warm_session(
    mission_id: &str,
    task_id: &str,
    session_id: String,
    workspace: PathBuf,
    model_key: String,
) -> Option<String> {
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

pub fn evict_warm_sessions_for_mission(
    hooks: Arc<dyn RunnerHooks>,
    data_dir: PathBuf,
    mission_id: &str,
) {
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
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            let router = hooks.tool_router();
            let rt = hooks.runtime(&data_dir).await.ok();
            for sid in stale {
                router.unregister(&sid);
                if let Some(runtime) = &rt {
                    let _ = runtime.close_session(&sid).await;
                }
            }
        });
    }
}

#[derive(Clone)]
pub struct MissionRunner {
    hooks: Arc<dyn RunnerHooks>,
}

impl MissionRunner {
    pub fn new(hooks: Arc<dyn RunnerHooks>) -> Self {
        Self { hooks }
    }

    /// Spawn workers/planners/reviewers for every ready item on `state`. Idempotent per id.
    /// Must be called inside a Tokio runtime context (or supply a `Handle` via `schedule_on`).
    pub fn schedule(&self, forge: &Arc<Forge>, state: &MissionState) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            self.schedule_on(&handle, forge, state);
        }
    }

    pub fn schedule_on(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            evict_warm_sessions_for_mission(
                self.hooks.clone(),
                forge.data_dir.clone(),
                &state.id,
            );
            return;
        }
        self.maybe_plan(rt, forge, state);
        self.maybe_review(rt, forge, state);

        for attempt in &state.attempts {
            if attempt.status != "queued" {
                continue;
            }
            if state.tournaments.iter().any(|t| {
                matches!(t.status.as_str(), "running" | "judging")
                    && t.variants.iter().any(|v| v.attempt_id == attempt.id)
            }) {
                continue;
            }
            let key = attempt.id.clone();
            if !RUNNING.lock().unwrap().insert(key.clone()) {
                continue;
            }
            let runner = self.clone();
            let forge_c = forge.clone();
            let mission_id = state.id.clone();
            let attempt_id = attempt.id.clone();
            let rt_clone = rt.clone();
            rt.spawn(async move {
                let _worker_guard = WorkerGuard::enter(&mission_id);
                let svc = MissionService::new(&forge_c);
                if let Err(err) = runner
                    .run_attempt(forge_c.clone(), mission_id.clone(), attempt_id.clone())
                    .await
                {
                    let still_active = svc
                        .state(&mission_id)
                        .ok()
                        .and_then(|st| {
                            st.attempts
                                .into_iter()
                                .find(|a| a.id == attempt_id)
                                .map(|a| {
                                    st.status == STATUS_RUNNING
                                        && matches!(a.status.as_str(), "queued" | "running")
                                })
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
                runner.hooks.on_release_attempt(&mission_id, &attempt_id);
                RUNNING.lock().unwrap().remove(&attempt_id);
                if let Ok(st) = svc.state(&mission_id) {
                    runner.schedule_on(&rt_clone, &forge_c, &st);
                }
                let hooks_bg = runner.hooks.clone();
                rt_clone.spawn(async move {
                    hooks_bg.on_attempt_finished(&forge_c, &mission_id, &attempt_id);
                });
            });
        }
    }

    /// Drives a started mission to terminal state (`completed` / `failed` / `paused` / `cancelled`)
    /// or returns an error on timeout. Used by CLI `forge team` and headless automation.
    pub async fn run_to_completion(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        timeout: Duration,
    ) -> Result<MissionState, String> {
        let svc = MissionService::new(forge);
        let handle = tokio::runtime::Handle::current();
        let started = Instant::now();
        loop {
            let st = svc.state(mission_id)?;
            if matches!(
                st.status.as_str(),
                "completed" | "failed" | "paused" | "cancelled"
            ) {
                evict_warm_sessions_for_mission(
                    self.hooks.clone(),
                    forge.data_dir.clone(),
                    mission_id,
                );
                return Ok(st);
            }
            self.schedule_on(&handle, forge, &st);
            if started.elapsed() > timeout {
                return Err(format!(
                    "mission {mission_id} timed out after {}s (status={})",
                    timeout.as_secs(),
                    st.status
                ));
            }
            // Wait if all workers are idle and mission has no queued/running work left (e.g. failed task waiting triage).
            let has_open_work = st.attempts.iter().any(|a| matches!(a.status.as_str(), "queued" | "running"))
                || st.gates.iter().any(|g| g.status == "waiting_review")
                || st.active_stage().map(|s| s.kind == "plan").unwrap_or(false)
                || active_worker_count(mission_id) > 0;
            if !has_open_work {
                // Give a brief grace tick for state transitions to settle before declaring stall.
                tokio::time::sleep(Duration::from_millis(120)).await;
                let st2 = svc.state(mission_id)?;
                if st2.last_seq == st.last_seq && active_worker_count(mission_id) == 0 {
                    return Ok(st2);
                }
            } else {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        }
    }

    async fn run_attempt(
        &self,
        forge: Arc<Forge>,
        mission_id: String,
        attempt_id: String,
    ) -> Result<(), String> {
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

        // Fast path: deterministic verify-only tasks (`kind == "verify"` + `verify:L1..L5` skill)
        // execute VerificationEngine directly with 0 LLM tokens!
        if let Some(det_level) = verification::deterministic_verify_level(&task.card) {
            self.hooks.on_trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                &format!("执行确定性 L{det_level} 验证任务（无需模型）：{}", task.card.objective),
            );
            let vout = verification::verify_changes(
                &forge,
                &project_root,
                project.id.as_str(),
                det_level,
                &[],
            )
            .await?;
            self.hooks.on_trace(&forge, &mission_id, &attempt_id, "status", None, &vout.summary);
            let _ = svc.execute(
                &mission_id,
                Command::RecordAttemptVerification {
                    attempt_id: attempt_id.clone(),
                    verification: vout.record.clone(),
                },
                "runner",
                None,
            );
            if vout.ran_checks && !vout.passed {
                let _ = svc.execute(
                    &mission_id,
                    Command::FailAttempt {
                        attempt_id: attempt_id.clone(),
                        reason: vout.failure_reason,
                    },
                    "runner",
                    None,
                );
                return Ok(());
            }
            svc.execute(
                &mission_id,
                Command::SubmitAttempt {
                    attempt_id: attempt_id.clone(),
                    changed_files: vec![],
                    summary: vout.summary,
                    tokens: 0,
                    cost_usd: 0.0,
                },
                "runner",
                None,
            )?;
            svc.execute(
                &mission_id,
                Command::AcceptAttempt {
                    attempt_id: attempt_id.clone(),
                },
                "runner",
                None,
            )?;
            return Ok(());
        }

        let profile = self.hooks.resolve_execution(&forge, &state, Some(&task));
        let verification_only = forge_mission::guard::is_verification_only(&task.card);
        let parallel_attempts = state
            .attempts
            .iter()
            .filter(|a| matches!(a.status.as_str(), "queued" | "running"))
            .count();
        let needs_isolation = !verification_only && parallel_attempts > 1;
        let task_ws = match TaskWorkspace::acquire_async(
            profile.isolation,
            &forge.data_dir,
            &project_root,
            needs_isolation,
        )
        .await
        {
            Ok(ws) => ws,
            Err(err) => {
                self.hooks.on_trace(
                    &forge,
                    &mission_id,
                    &attempt_id,
                    "status",
                    None,
                    &format!("工作区槽位不可用，回退共享目录：{err}"),
                );
                TaskWorkspace::Direct(project_root.clone())
            }
        };
        let workspace = task_ws.path().to_path_buf();

        self.hooks.on_trace(
            &forge,
            &mission_id,
            &attempt_id,
            "status",
            None,
            &format!("开始执行任务：{}", task.card.objective),
        );

        let model_key = profile
            .model
            .as_ref()
            .map(|m| format!("{}::{}", m.provider, m.id))
            .unwrap_or_else(|| "auto".into());
        let warm_session_id = if !task_ws.is_isolated() {
            pop_warm_session(&mission_id, &task.id, &workspace, &model_key)
        } else {
            None
        };
        let reusing_warm = warm_session_id.is_some();
        let session_id = warm_session_id
            .unwrap_or_else(|| format!("mission-{}-{}", mission_id, attempt_id));

        let write_policy = self
            .hooks
            .write_policy(&forge, &mission_id, &attempt_id, &profile);
        let write_guard = self.hooks.write_guard(&forge, &mission_id, &attempt_id);
        let mut gateway_builder = ToolGateway::new(&workspace, write_policy)
            .map_err(|e| e.to_string())?
            .with_sandbox_tier(profile.sandbox_tier)
            .with_mcp_dir(forge.data_dir.clone())
            .with_write_scope(task.card.write_scope.clone())
            .with_storage(forge.storage.clone(), None);
        if let Some(guard) = write_guard {
            gateway_builder = gateway_builder.with_write_guard(guard);
        }
        let evo = forge_application::EvolutionService::new(forge.storage.clone(), &forge.data_dir);
        let (max_chars, timeout_secs) = evo.tool_runtime_limits();
        let gateway = Arc::new(gateway_builder.with_runtime_tool_limits(max_chars, timeout_secs));

        let router = self.hooks.tool_router();
        if reusing_warm {
            router.rebind(&session_id, gateway.clone());
        } else {
            router
                .register(&session_id, gateway.clone())
                .map_err(|e| e.to_string())?;
        }

        let mut keep_session_parked = false;
        let mut session_still_open = false;

        let result: Result<(), String> = async {
            let card_json = serde_json::to_string(&task.card).unwrap_or_default();
            let scope = task.card.write_scope.join(", ");
            let auto_verify = verification::auto_verify_enabled(&state);
            let verify_lvl = verification::clamp_level(task.card.verify_level);
            let prior_failures =
                verification::prior_failure_prompt(&state, &task.id, &attempt_id);
            let convo = recent_messages(&state);
            let convo_block = if convo.is_empty() {
                String::new()
            } else {
                format!("\n\n[User conversation / follow-up instructions]\n{convo}")
            };
            let upstream = upstream_handoffs(&state, &task.card.depends_on);
            let extra_instr = profile
                .extra_instructions
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!("\n\n[Role instructions]\n{s}"))
                .unwrap_or_default();

            let (create_spec, user_prompt) = if reusing_warm {
                let retry_prompt = format!(
                    "Execute task {} (warm retry — keep your existing context, fix ONLY the failing verification errors):\nWrite scope: {}{}{}",
                    task.id, scope, prior_failures, convo_block
                );
                (None, retry_prompt)
            } else {
                let ws_context = self.hooks.workspace_context(&workspace, &state);
                let mcp_servers: Vec<String> =
                    forge_tools::configured_servers(&workspace, Some(&forge.data_dir))
                        .ok()
                        .map(|list| {
                            list.iter()
                                .filter_map(|s| {
                                    s.get("name").and_then(|n| n.as_str()).map(str::to_string)
                                })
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
                let system_prompt =
                    build_worker_system_prompt(auto_verify, &mcp_hint, &ws_context);
                let packet = build_task_context_packet(
                    &workspace,
                    &task.card.write_scope,
                    &task.card.read_scope,
                );
                let prompt = format!(
                    "Execute task {}: {}\nWrite scope: {}\nVerify level: L{}\nTask card: {}{}{}{}{}{}",
                    task.id,
                    task.card.objective,
                    scope,
                    verify_lvl,
                    card_json,
                    upstream,
                    extra_instr,
                    packet,
                    convo_block,
                    prior_failures
                );
                let tools = profile
                    .tools_override
                    .clone()
                    .unwrap_or_else(|| forge_tools::worker_tool_names(has_mcp, false));
                let spec = SessionSpec {
                    session_id: session_id.clone(),
                    workspace_id: "workspace-local".into(),
                    cwd: workspace.to_string_lossy().into_owned(),
                    system_prompt,
                    model: profile.model.clone(),
                    thinking_level: Some(profile.thinking_level.clone()),
                    skills: profile.skills.clone(),
                    tools,
                    persistence: None,
                };
                (Some(spec), prompt)
            };

            let keep_open_for_verify = auto_verify && !verification_only && !task_ws.is_isolated();
            let runtime = self.hooks.runtime(&forge.data_dir).await?;
            let invocation_id = format!("mission-{}-{}", mission_id, attempt_id);
            let mut changed: Vec<String> = Vec::new();
            let mut pending_writes: HashMap<String, String> = HashMap::new();
            let mut text_buf = String::new();
            let mut last_text_flush = Instant::now();
            let mut sent_steer_count = 0usize;

            let run = run_prompt_turn_with_failover(
                runtime,
                &session_id,
                create_spec,
                &profile.fallback_models,
                &invocation_id,
                &user_prompt,
                Vec::new(),
                Duration::from_secs(300),
                keep_open_for_verify,
                |method, params, _state| {
                    match method {
                        "agent.textDelta" => {
                            text_buf.push_str(event_field(params, "text"));
                            if last_text_flush.elapsed() >= Duration::from_millis(700)
                                || text_buf.chars().count() > 320
                            {
                                self.hooks.on_trace(
                                    &forge,
                                    &mission_id,
                                    &attempt_id,
                                    "text",
                                    None,
                                    text_buf.trim(),
                                );
                                text_buf.clear();
                                last_text_flush = Instant::now();
                            }
                        }
                        "agent.usage" => {
                            record_usage_span(
                                &forge.storage,
                                &mission_id,
                                Some(&attempt_id),
                                params,
                            );
                        }
                        "agent.compactionEnd" => {
                            gateway.clear_read_ledger(&session_id);
                        }
                        "agent.toolStarted" => {
                            let name = event_field(params, "name");
                            self.hooks.on_trace(
                                &forge,
                                &mission_id,
                                &attempt_id,
                                "tool",
                                Some(name),
                                &summarize_tool_detail(params),
                            );
                            if matches!(
                                name,
                                "write_file" | "edit_file" | "replace_symbol_body"
                            ) {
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
                                    pending_writes.insert(
                                        call_id,
                                        path.trim_start_matches("./").to_string(),
                                    );
                                }
                            }
                        }
                        "agent.toolFinished" => {
                            let name = event_field(params, "name");
                            let ok = !params
                                .get("isError")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            if ok
                                && matches!(
                                    name,
                                    "write_file" | "edit_file" | "replace_symbol_body"
                                )
                            {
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
                        self.hooks.on_release_mission(&mission_id);
                        return Some(LoopControl::Fail("mission deleted".into()));
                    };
                    if st.status != STATUS_RUNNING {
                        self.hooks.on_release_mission(&mission_id);
                        return Some(LoopControl::Fail(format!("mission {}", st.status)));
                    }
                    let active = st.attempts.iter().any(|a| {
                        a.id == attempt_id
                            && matches!(a.status.as_str(), "running" | "takeover")
                    });
                    if !active {
                        self.hooks.on_release_attempt(&mission_id, &attempt_id);
                        return Some(LoopControl::Fail("attempt no longer active".into()));
                    }
                    None
                },
                |_| {
                    let Ok(st) = svc.state(&mission_id) else {
                        return Vec::new();
                    };
                    let Some(att) = st.attempts.iter().find(|a| a.id == attempt_id) else {
                        return Vec::new();
                    };
                    if att.steered.len() <= sent_steer_count {
                        return Vec::new();
                    }
                    let fresh: Vec<String> = att.steered[sent_steer_count..].to_vec();
                    sent_steer_count = att.steered.len();
                    for msg in &fresh {
                        self.hooks.on_trace(
                            &forge,
                            &mission_id,
                            &attempt_id,
                            "steer",
                            None,
                            &format!("↳ 收到你的补充指令：{msg}"),
                        );
                    }
                    fresh
                },
                |alt, err| {
                    self.hooks.on_trace(
                        &forge,
                        &mission_id,
                        &attempt_id,
                        "status",
                        None,
                        &format!(
                            "模型触发限流/超时（{}），自动切换至 {}::{} 重试…",
                            err.chars().take(120).collect::<String>(),
                            alt.provider,
                            alt.id
                        ),
                    );
                },
            )
            .await;

            if !text_buf.trim().is_empty() {
                self.hooks
                    .on_trace(&forge, &mission_id, &attempt_id, "text", None, text_buf.trim());
            }
            let run = match run {
                Ok(r) => {
                    session_still_open = keep_open_for_verify;
                    r
                }
                Err(err) => {
                    self.hooks.on_trace(
                        &forge,
                        &mission_id,
                        &attempt_id,
                        "status",
                        None,
                        &format!("执行失败：{err}"),
                    );
                    return Err(err);
                }
            };
            if changed.is_empty() && !verification_only {
                return Err("worker produced no file changes".into());
            }

            if auto_verify && (!changed.is_empty() || verification_only) {
                let effective_level = forge
                    .evolution()
                    .workflow_policy_for_project(Some(state.project_id.as_str()))
                    .effective_verify_level(task.card.verify_level);
                let lvl = verification::clamp_level(effective_level);
                self.hooks.on_trace(
                    &forge,
                    &mission_id,
                    &attempt_id,
                    "status",
                    None,
                    &format!("Agent 已完成，正在运行 L{lvl} 合并前自动验证…"),
                );
                match verification::verify_changes(
                    &forge,
                    &workspace,
                    project.id.as_str(),
                    effective_level,
                    &changed,
                )
                .await
                {
                    Ok(vout) => {
                        self.hooks.on_trace(
                            &forge,
                            &mission_id,
                            &attempt_id,
                            "status",
                            None,
                            &vout.summary,
                        );
                        let _ = svc.execute(
                            &mission_id,
                            Command::RecordAttemptVerification {
                                attempt_id: attempt_id.clone(),
                                verification: vout.record.clone(),
                            },
                            "runner",
                            None,
                        );
                        let fresh = svc.state(&mission_id)?;
                        let attempt_running = fresh
                            .attempts
                            .iter()
                            .any(|a| a.id == attempt_id && a.status == "running");
                        if fresh.status != STATUS_RUNNING || !attempt_running {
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
                            if verification::task_stopped_retrying(&next, &task.id) {
                                self.hooks.on_trace(
                                    &forge,
                                    &mission_id,
                                    &attempt_id,
                                    "status",
                                    None,
                                    "多次自动验证未通过，已暂停任务等待人工处理",
                                );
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
                                if session_still_open && !task_ws.is_isolated() {
                                    if let Some(old_sid) = park_warm_session(
                                        &mission_id,
                                        &task.id,
                                        session_id.clone(),
                                        workspace.clone(),
                                        model_key.clone(),
                                    ) {
                                        if let Ok(rt) = self.hooks.runtime(&forge.data_dir).await {
                                            let _ = rt.close_session(&old_sid).await;
                                        }
                                    }
                                    keep_session_parked = true;
                                }
                                self.hooks.on_trace(
                                    &forge,
                                    &mission_id,
                                    &attempt_id,
                                    "status",
                                    None,
                                    "验证未通过，已退回任务并携带错误诊断自动重试（复用暖会话）",
                                );
                            }
                            return Ok(());
                        }
                    }
                    Err(verr) => {
                        self.hooks.on_trace(
                            &forge,
                            &mission_id,
                            &attempt_id,
                            "status",
                            None,
                            &format!("自动验证执行异常：{verr}"),
                        );
                        let fresh = svc.state(&mission_id)?;
                        let attempt_active = fresh.attempts.iter().any(|a| {
                            a.id == attempt_id
                                && matches!(a.status.as_str(), "running" | "queued")
                        });
                        if fresh.status == STATUS_RUNNING && attempt_active {
                            let _ = svc.execute(
                                &mission_id,
                                Command::FailAttempt {
                                    attempt_id: attempt_id.clone(),
                                    reason: format!(
                                        "verification failed to execute engine checks (infrastructure, retry after fix): {}",
                                        verr.chars().take(300).collect::<String>()
                                    ),
                                },
                                "runner",
                                None,
                            );
                            let after_fail = svc.state(&mission_id).unwrap_or(fresh);
                            if after_fail.status == STATUS_RUNNING {
                                let _ = svc.execute(
                                    &mission_id,
                                    Command::Pause {
                                        reason: Some(format!(
                                            "自动验证配置/执行异常（{verr}）。已暂停，请检查 .agent/project.toml 或验证环境后点击「继续」重试"
                                        )),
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

            task_ws.merge_back(&changed)?;
            self.hooks.on_trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                "验证检查完成，正在提交并合并结果",
            );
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
            let accepted_state = svc.execute(
                &mission_id,
                Command::AcceptAttempt {
                    attempt_id: attempt_id.clone(),
                },
                "runner",
                None,
            )?;
            let merged = accepted_state
                .tasks
                .iter()
                .find(|t| t.id == task.id)
                .map(|t| t.status.clone())
                .unwrap_or_default();
            self.hooks.on_trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                &format!("任务 {} 已提交并合并（状态：{merged}）", task.id),
            );
            Ok(())
        }
        .await;

        if !keep_session_parked {
            router.unregister_if(&session_id, &gateway);
            if session_still_open {
                if let Ok(rt) = self.hooks.runtime(&forge.data_dir).await {
                    let _ = rt.close_session(&session_id).await;
                }
            }
        }
        result
    }

    fn maybe_plan(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            return;
        }
        if state.pending_followup.is_some() {
            let has_drafting = state
                .tasks
                .iter()
                .any(|t| t.plan_version >= state.plan_version);
            if !has_drafting {
                let key = format!("{}:delta:{}", state.id, state.plan_version);
                if PLANNERS.lock().unwrap().insert(key.clone()) {
                    self.spawn_planner(
                        rt,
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
        let Some(stage) = state.active_stage() else {
            return;
        };
        if stage.kind != "plan" {
            return;
        }
        let has_active_tasks = state
            .tasks
            .iter()
            .any(|t| !matches!(t.status.as_str(), "stale" | "superseded" | "merged"));
        if has_active_tasks {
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
        self.spawn_planner(
            rt,
            forge.clone(),
            state.id.clone(),
            stage.id.clone(),
            key,
            false,
        );
    }

    fn spawn_planner(
        &self,
        rt: &tokio::runtime::Handle,
        forge: Arc<Forge>,
        mission_id: String,
        stage_id: String,
        key: String,
        is_delta: bool,
    ) {
        let runner = self.clone();
        let rt_clone = rt.clone();
        rt.spawn(async move {
            let _worker_guard = WorkerGuard::enter(&mission_id);
            let svc = MissionService::new(&forge);
            if let Err(err) = runner
                .run_planner(
                    &rt_clone,
                    forge.clone(),
                    mission_id.clone(),
                    stage_id.clone(),
                    is_delta,
                )
                .await
            {
                if is_delta {
                    runner.hooks.on_trace(
                        &forge,
                        &mission_id,
                        "planner",
                        "status",
                        None,
                        &format!("增量规划失败：{err}"),
                    );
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

    fn maybe_review(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            return;
        }
        for gate in state
            .gates
            .iter()
            .filter(|g| g.status == "waiting_review" && matches!(g.name.as_str(), "architect_review" | "redteam"))
        {
            let key = format!("{}:{}", state.id, gate.id);
            if !REVIEWERS.lock().unwrap().insert(key.clone()) {
                continue;
            }
            let runner = self.clone();
            let forge_c = forge.clone();
            let mission_id = state.id.clone();
            let gate_id = gate.id.clone();
            let gate_name = gate.name.clone();
            let rt_clone = rt.clone();
            rt.spawn(async move {
                let _worker_guard = WorkerGuard::enter(&mission_id);
                let svc = MissionService::new(&forge_c);
                if let Err(err) = review::run_review_gate(
                    &forge_c,
                    &runner.hooks,
                    &mission_id,
                    &gate_id,
                    &gate_name,
                )
                .await
                {
                    let reason = review::review_pause_reason(&gate_name, &err);
                    runner
                        .hooks
                        .on_trace(&forge_c, &mission_id, &gate_id, "status", None, &reason);
                    if let Ok(cur) = svc.state(&mission_id) {
                        if cur.status == STATUS_RUNNING {
                            let _ = svc.execute(
                                &mission_id,
                                Command::Pause {
                                    reason: Some(reason),
                                },
                                "reviewer",
                                None,
                            );
                        }
                    }
                }
                REVIEWERS.lock().unwrap().remove(&key);
                if let Ok(st) = svc.state(&mission_id) {
                    runner.schedule_on(&rt_clone, &forge_c, &st);
                }
            });
        }
    }

    async fn run_planner(
        &self,
        rt: &tokio::runtime::Handle,
        forge: Arc<Forge>,
        mission_id: String,
        stage_id: String,
        is_delta: bool,
    ) -> Result<(), String> {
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
        // Zero-Planner fast path: when an initial focused objective explicitly names 1..=2
        // existing repo files (no decomposition cues), synthesize T1 deterministically in <1ms.
        if !is_delta {
            if let Some(direct_card) = crate::context::try_synthesize_direct_task(
                &workspace,
                &state.objective,
                &state.pipeline,
                &state.policy,
            ) {
                let version = state.plan_version.max(1);
                let tid = direct_card.id.clone();
                let scope_str = direct_card.write_scope.join(", ");
                svc.execute(
                    &mission_id,
                    Command::AddTasks {
                        plan_version: version,
                        tasks: vec![direct_card],
                    },
                    "planner",
                    None,
                )?;
                if let Ok(st) = svc.state(&mission_id) {
                    self.schedule_on(rt, &forge, &st);
                }
                self.hooks.on_trace(
                    &forge,
                    &mission_id,
                    &trace_id,
                    "status",
                    None,
                    &format!("命中单任务快路径，跳过规划会话，直接生成 {tid}（范围：{scope_str}）"),
                );
                return Ok(());
            }
        }
        self.hooks.on_trace(
            &forge,
            &mission_id,
            &trace_id,
            "status",
            None,
            "规划 Agent 开始阅读项目并拆分任务",
        );
        let session_id = format!("mission-plan-{}-{}", mission_id, stage_id);
        let profile = self.hooks.resolve_execution(&forge, &state, None);
        let gateway = Arc::new(
            ToolGateway::new(&workspace, WritePolicy::Deny)
                .map_err(|e| e.to_string())?
                .with_sandbox_tier(profile.sandbox_tier)
                .with_mcp_dir(forge.data_dir.clone())
                .with_storage(forge.storage.clone(), None),
        );
        let router = self.hooks.tool_router();
        router
            .register(&session_id, gateway.clone())
            .map_err(|e| e.to_string())?;

        let result: Result<(), String> = async {
            let context = self.hooks.workspace_context(&workspace, &state);
            let system_prompt = format!(
                "You are the Forge Mission planner. Analyze the goal and workspace (read-only tools only) and produce a maximally parallel task DAG. Reply with ONLY a JSON object, no prose, no markdown fences:\n\
                 {{\"tasks\":[{{\"id\":\"T1\",\"objective\":\"...\",\"dependsOn\":[],\"writeScope\":[\"src/**\"],\"readScope\":[],\"risk\":\"low\",\"verifyLevel\":2}}]}}\n\
                 Rules:\n\
                 - 1-5 tasks; unique ids T1..; dependsOn references ONLY genuine data/interface dependencies (NEVER chain independent files sequentially!).\n\
                 - Small goals touching 1-2 tightly coupled files should be 1 single task, NOT split into serial tasks.\n\
                 - Do NOT create separate verification-only or test-running LLM tasks — Forge runs deterministic VerificationEngine automatically.\n\
                 - writeScope are concrete repo-relative globs (never '**' or .git/.agent); readScope lists key context files workers should receive immediately.\n\
                 - risk is low|medium|high (high requires verifyLevel>=3); verifyLevel 1-5.\n\
                 Use project rules and repository map below as context.{context}"
            );
            let convo = recent_messages(&state);
            let convo_block = if convo.is_empty() {
                String::new()
            } else {
                format!("\nUser follow-up instructions:\n{convo}\n")
            };
            let user_prompt = if is_delta {
                let done: Vec<String> = state
                    .tasks
                    .iter()
                    .filter(|t| t.status == "merged")
                    .map(|t| {
                        format!(
                            "- [{}] {} (files: {})",
                            t.id,
                            t.card.objective,
                            t.card.write_scope.join(", ")
                        )
                    })
                    .collect();
                let latest_req = state
                    .pending_followup
                    .clone()
                    .unwrap_or_else(|| state.objective.clone());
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

            let spec = SessionSpec {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt,
                model: profile.model,
                thinking_level: Some(profile.thinking_level),
                skills: vec![],
                tools: readonly_tools(),
                persistence: None,
            };
            let runtime = self.hooks.runtime(&forge.data_dir).await?;
            let invocation_id = format!("mission-plan-{}-{}", mission_id, stage_id);
            let mut buf = String::new();
            let mut last_flush = Instant::now();
            let run = run_prompt_turn_with_failover(
                runtime,
                &session_id,
                Some(spec),
                &profile.fallback_models,
                &invocation_id,
                &user_prompt,
                Vec::new(),
                Duration::from_secs(180),
                false,
                |method, params, _state| {
                    match method {
                        "agent.textDelta" => {
                            buf.push_str(event_field(params, "text"));
                            if last_flush.elapsed() >= Duration::from_millis(700)
                                || buf.chars().count() > 320
                            {
                                self.hooks.on_trace(
                                    &forge,
                                    &mission_id,
                                    &trace_id,
                                    "text",
                                    None,
                                    buf.trim(),
                                );
                                buf.clear();
                                last_flush = Instant::now();
                            }
                        }
                        "agent.toolStarted" => {
                            let name = event_field(params, "name");
                            self.hooks.on_trace(
                                &forge,
                                &mission_id,
                                &trace_id,
                                "tool",
                                Some(name),
                                &summarize_tool_detail(params),
                            );
                        }
                        "agent.usage" => {
                            record_usage_span(
                                &forge.storage,
                                &mission_id,
                                Some(&trace_id),
                                params,
                            );
                        }
                        _ => {}
                    }
                    LoopControl::Continue
                },
                |_| {
                    let Ok(st) = svc.state(&mission_id) else {
                        return Some(LoopControl::Fail("mission deleted".into()));
                    };
                    if st.status != STATUS_RUNNING {
                        return Some(LoopControl::Fail(format!("mission {}", st.status)));
                    }
                    None
                },
                |_| Vec::new(),
                |alt, err| {
                    self.hooks.on_trace(
                        &forge,
                        &mission_id,
                        &trace_id,
                        "status",
                        None,
                        &format!(
                            "规划模型触发限流/超时（{}），自动切换至 {}::{} 重试…",
                            err.chars().take(120).collect::<String>(),
                            alt.provider,
                            alt.id
                        ),
                    );
                },
            )
            .await;
            if !buf.trim().is_empty() {
                self.hooks
                    .on_trace(&forge, &mission_id, &trace_id, "text", None, buf.trim());
            }
            let run = match run {
                Ok(r) => r,
                Err(err) => {
                    self.hooks.on_trace(
                        &forge,
                        &mission_id,
                        &trace_id,
                        "status",
                        None,
                        &format!("规划失败：{err}"),
                    );
                    return Err(err);
                }
            };
            let text = run.text;
            let start = text.find('{').ok_or_else(|| {
                format!(
                    "planner returned no JSON: {}",
                    text.chars().take(120).collect::<String>()
                )
            })?;
            let end = text
                .rfind('}')
                .ok_or_else(|| "planner JSON incomplete".to_string())?;
            let parsed: Value = serde_json::from_str(&text[start..=end])
                .map_err(|e| format!("planner JSON invalid: {e}"))?;
            let arr = parsed
                .get("tasks")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "planner JSON missing tasks[]".to_string())?;
            let tasks: Vec<TaskCard> = arr
                .iter()
                .map(|v| {
                    serde_json::from_value::<TaskCard>(v.clone())
                        .map_err(|e| format!("invalid task card: {e}"))
                })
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
            if let Ok(st) = svc.state(&mission_id) {
                self.schedule_on(rt, &forge, &st);
            }
            self.hooks.on_trace(
                &forge,
                &mission_id,
                &trace_id,
                "status",
                None,
                &format!("已生成 {count} 个任务：{}", ids.join(", ")),
            );
            Ok(())
        }
        .await;
        router.unregister_if(&session_id, &gateway);
        result
    }
}

fn recent_messages(state: &MissionState) -> String {
    if state.messages.is_empty() {
        return String::new();
    }
    let start = state.messages.len().saturating_sub(6);
    state.messages[start..]
        .iter()
        .map(|m| format!("- {}", m.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn upstream_handoffs(state: &MissionState, depends_on: &[String]) -> String {
    if depends_on.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    for dep in depends_on {
        if let Some(att) = state
            .attempts
            .iter()
            .rev()
            .find(|a| a.task_id.as_deref() == Some(dep.as_str()) && a.status == "accepted")
        {
            let files = if att.changed_files.is_empty() {
                "none".to_string()
            } else {
                att.changed_files.join(", ")
            };
            let sum = att.summary.trim();
            lines.push(format!("- [{dep}] changed: {files} — {sum}"));
        }
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("\n\n[Completed upstream dependencies]\n{}", lines.join("\n"))
    }
}
