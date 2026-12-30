use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, STATUS_RUNNING};
use forge_tools::{ToolGateway, WriteGuard};

use super::warm::{park_warm_session, pop_warm_session};
use super::Execution;
use crate::context::{build_worker_system_prompt, mission_context, task_context_items};
use crate::isolation::TaskWorkspace;
use crate::runtime::{record_usage_span, run_prompt_turn_with_failover, LoopControl, SessionSpec};
use crate::verification;
use crate::{event_field, summarize_tool_detail};

struct MissionWriteGuard {
    service: Weak<MissionService>,
    projects: Arc<forge_application::ProjectService>,
    project_id: String,
    mission_id: String,
    attempt_id: String,
}

impl WriteGuard for MissionWriteGuard {
    fn check_write(&self, _tool: &str, _path: &str) -> Result<(), String> {
        self.projects
            .project_for_workspace(&self.project_id)
            .map_err(|e| e.to_string())?;
        self.service
            .upgrade()
            .ok_or("mission execution ended")?
            .check_attempt(&self.mission_id, &self.attempt_id)
    }
}

impl Execution {
    pub(crate) async fn run_attempt(
        &self,
        forge: Arc<Forge>,
        mission_id: String,
        attempt_id: String,
    ) -> Result<(), String> {
        let svc = &self.svc;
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

        let project = forge
            .projects
            .project_for_workspace(&state.project_id)
            .map_err(|e| e.to_string())?;
        let project_root = PathBuf::from(&project.root);

        // Fast path: deterministic verify-only tasks (`kind == "verify"` + `verify:L1..L5` skill)
        // execute VerificationEngine directly with 0 LLM tokens!
        if let Some(det_level) = verification::deterministic_verify_level(&task.card) {
            self.hooks.on_trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                &format!(
                    "执行确定性 L{det_level} 验证任务（无需模型）：{}",
                    task.card.objective
                ),
            );
            svc.check_attempt(&mission_id, &attempt_id)?;
            let vout = verification::verify_changes(
                &forge,
                &project_root,
                project.id.as_str(),
                det_level,
                &[],
            )
            .await?;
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
            if vout.ran_checks && !vout.passed {
                let _ = svc.execute(
                    &mission_id,
                    Command::FailAttempt {
                        attempt_id: attempt_id.clone(),
                        reason: vout.failure_reason,
                        infra: false,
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
        // With LayerFS every write is isolated: chat, other missions and later tasks share the tree.
        let acquire = TaskWorkspace::acquire_async(
            profile.isolation,
            &forge.data_dir,
            &project_root,
            !verification_only,
        );
        tokio::pin!(acquire);
        let task_ws = loop {
            tokio::select! {
                result = &mut acquire => break result?,
                _ = tokio::time::sleep(Duration::from_secs(1)) => {
                    svc.check_attempt(&mission_id, &attempt_id)?;
                }
            }
        };
        svc.check_attempt(&mission_id, &attempt_id)?;
        let workspace = task_ws.path().to_path_buf();
        let workspace_id = match &task_ws {
            TaskWorkspace::Direct(_) => state.project_id.clone(),
            TaskWorkspace::LayerFs(work) => format!(
                "{}:layer-{}:{mission_id}:{attempt_id}:{}",
                project.id,
                work.slot(),
                forge_domain::LeaseId::new()
            ),
        };
        let graph = if task_ws.is_isolated() {
            forge.slot_graph(&project, &workspace, &workspace_id)
        } else {
            forge.workspace_graph(&project)
        }
        .map_err(|e| e.to_string())?;

        self.hooks.on_trace(
            &forge,
            &mission_id,
            &attempt_id,
            "status",
            None,
            &format!("开始执行任务：{}", task.card.objective),
        );
        if !verification_only && !task_ws.is_isolated() {
            self.hooks.on_trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                "本次直接在项目目录执行，没有隔离（未安装 layerfs，或任务指定了 shared）",
            );
        }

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
        let session_id =
            warm_session_id.unwrap_or_else(|| format!("mission-{}-{}", mission_id, attempt_id));

        let write_policy = self
            .hooks
            .write_policy(svc, &mission_id, &attempt_id, &profile);
        let write_guard = MissionWriteGuard {
            service: Arc::downgrade(svc),
            projects: forge.projects.clone(),
            project_id: state.project_id.clone(),
            mission_id: mission_id.clone(),
            attempt_id: attempt_id.clone(),
        };
        let gateway_builder = ToolGateway::new(&workspace, write_policy)
            .map_err(|e| e.to_string())?
            .with_codegraph(graph.clone())
            .with_sandbox_tier(profile.sandbox_tier)
            .with_mcp_dir(forge.data_dir.clone())
            .with_write_scope(task.card.write_scope.clone())
            .with_storage(forge.storage.clone(), None)
            .with_write_guard(Arc::new(write_guard));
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
                let files = task_context_items(&workspace, &task.card.write_scope, &task.card.read_scope, graph.as_ref());
                let ws_context = mission_context(&forge, &state.project_id, &session_id, &task.card.objective,
                    self.hooks.workspace_context(&workspace, &state), files, &workspace, graph.as_ref());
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
                let prompt = format!(
                    "Execute task {}: {}\nWrite scope: {}\nVerify level: L{}\nTask card: {}{}{}{}{}",
                    task.id,
                    task.card.objective,
                    scope,
                    verify_lvl,
                    card_json,
                    upstream,
                    extra_instr,
                    convo_block,
                    prior_failures
                );
                let tools = profile
                    .tools_override
                    .clone()
                    .unwrap_or_else(|| forge_tools::worker_tool_names(has_mcp, false));
                let spec = SessionSpec {
                    session_id: session_id.clone(),
                    workspace_id,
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
            let mut final_turn_text = String::new();
            let mut last_text_flush = Instant::now();
            let mut sent_steer_count = 0usize;

            svc.check_attempt(&mission_id, &attempt_id)?;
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
                            final_turn_text.push_str(event_field(params, "text"));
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
                            // Keep only text produced after the last tool call so handoff
                            // summaries show the final result, not the opening "I'll inspect...".
                            final_turn_text.clear();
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
                                    pending_writes.insert(call_id, path.to_string());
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
                                if let Some(path) = pending_writes.remove(&call_id) {
                                    record_changed_path(&mut changed, &path);
                                }
                            }
                        }
                        _ => {}
                    }
                    LoopControl::Continue
                },
                |_| {
                    let Ok(st) = svc.state(&mission_id) else {
                        self.hooks.on_release_attempt(&mission_id, &attempt_id);
                        return Some(LoopControl::Fail("mission execution ended".into()));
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
            // LayerFS knows every changed file; write-tool events miss what commands did.
            let task_ws = match task_ws {
                TaskWorkspace::LayerFs(mut work) => {
                    let written = std::mem::take(&mut changed);
                    let (work, files) = tokio::task::spawn_blocking(move || {
                        let files = work.changes(&written);
                        (work, files)
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                    changed = files.map_err(|e| e.to_string())?;
                    TaskWorkspace::LayerFs(work)
                }
                other => other,
            };
            if changed.is_empty() && !verification_only {
                return Err("worker produced no file changes".into());
            }

            let effective_level = forge
                .evolution()
                .workflow_policy_for_project(Some(state.project_id.as_str()))
                .effective_verify_level(task.card.verify_level);
            if auto_verify && (!changed.is_empty() || verification_only) {
                let lvl = verification::clamp_level(effective_level);
                self.hooks.on_trace(
                    &forge,
                    &mission_id,
                    &attempt_id,
                    "status",
                    None,
                    &format!("Agent 已完成，正在运行 L{lvl} 合并前自动验证…"),
                );
                svc.check_attempt(&mission_id, &attempt_id)?;
                match verification::verify_with_graph(
                    &forge,
                    &workspace,
                    project.id.as_str(),
                    effective_level,
                    &changed,
                    graph.clone(),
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
                                    infra: false,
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
                                    if keep_session_parked {
                                        "验证未通过，已退回任务并携带错误诊断自动重试（复用暖会话）"
                                    } else {
                                        "验证未通过，已退回任务并携带错误诊断自动重试"
                                    },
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
                                    infra: true,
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

            self.hooks.on_trace(
                &forge,
                &mission_id,
                &attempt_id,
                "status",
                None,
                "验证检查完成，正在提交并合并结果",
            );
            let summary_src = if final_turn_text.trim().is_empty() {
                run.text.trim()
            } else {
                final_turn_text.trim()
            };
            let summary: String = summary_src.chars().take(400).collect();
            let submit = Command::SubmitAttempt {
                attempt_id: attempt_id.clone(),
                changed_files: changed,
                summary,
                tokens: run.usage.total as i64,
                cost_usd: run.usage.cost_usd,
            };
            let accepted_state = match task_ws {
                TaskWorkspace::LayerFs(work) => {
                    let integration = tokio::task::spawn_blocking(move || work.integrate())
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    // Work landed since this attempt forked, so the combined tree is unverified.
                    if integration.rebased && auto_verify {
                        svc.check_attempt(&mission_id, &attempt_id)?;
                        self.hooks.on_trace(
                            &forge,
                            &mission_id,
                            &attempt_id,
                            "status",
                            None,
                            "其他改动已先落盘，正在验证合并后的结果…",
                        );
                        let combined = forge
                            .slot_graph(&project, &integration.path, &format!("{}:merged:{}", project.id, forge_domain::LeaseId::new()))
                            .map_err(|e| e.to_string())?;
                        let files: Vec<String> =
                            integration.files.iter().map(|(path, _)| path.clone()).collect();
                        let vout = verification::verify_with_graph(
                            &forge,
                            &integration.path,
                            project.id.as_str(),
                            effective_level,
                            &files,
                            combined,
                        )
                        .await?;
                        self.hooks.on_trace(&forge, &mission_id, &attempt_id, "status", None, &vout.summary);
                        svc.execute(
                            &mission_id,
                            Command::RecordAttemptVerification {
                                attempt_id: attempt_id.clone(),
                                verification: vout.record,
                            },
                            "runner",
                            None,
                        )?;
                        if vout.ran_checks && !vout.passed {
                            // Code integration failure, not an environment error: send the task back like pre-merge checks do.
                            svc.execute(
                                &mission_id,
                                Command::FailAttempt {
                                    attempt_id: attempt_id.clone(),
                                    reason: vout.failure_reason,
                                    infra: false,
                                },
                                "runner",
                                None,
                            )?;
                            return Ok(());
                        }
                    }
                    let forge = forge.clone();
                    let service = svc.clone();
                    tokio::task::spawn_blocking(move || {
                        super::merge::submit_integration(&forge, &service, integration, submit)
                    })
                    .await
                    .map_err(|e| e.to_string())??
                }
                TaskWorkspace::Direct(_) => {
                    svc.execute(&mission_id, submit, "runner", None)?;
                    svc.execute(
                        &mission_id,
                        Command::AcceptAttempt {
                            attempt_id: attempt_id.clone(),
                        },
                        "runner",
                        None,
                    )?
                }
            };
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
}

fn record_changed_path(changed: &mut Vec<String>, raw: &str) {
    // Fold repeated separators and /./ without resolving .. or following symlinks.
    let path = Path::new(raw);
    let path = path.strip_prefix(".").unwrap_or(path);
    if !changed.iter().any(|seen| Path::new(seen) == path) {
        changed.push(path.to_string_lossy().into_owned());
    }
}

#[test]
fn writes_to_the_same_path_have_one_merge_entry() {
    let mut changed = Vec::new();
    for raw in ["./src/a", "src//a", "src/./a", "src/b", "src/../a"] {
        record_changed_path(&mut changed, raw);
    }
    assert_eq!(changed, ["src/a", "src/b", "src/../a"]);
}

pub(super) fn recent_messages(state: &MissionState) -> String {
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

pub(super) fn upstream_handoffs(state: &MissionState, depends_on: &[String]) -> String {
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
        format!(
            "\n\n[Completed upstream dependencies]\n{}",
            lines.join("\n")
        )
    }
}
