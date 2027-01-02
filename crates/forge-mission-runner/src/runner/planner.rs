use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::events::TaskCard;
use forge_mission::state::{MissionState, STATUS_RUNNING};
use forge_tools::{ToolGateway, WritePolicy};
use serde_json::{json, Value};

use super::{Execution, WorkerGuard};
use crate::context::recent_messages;
use crate::review::readonly_tools;
use crate::runtime::{record_usage_span, run_prompt_turn_with_failover, LoopControl, SessionSpec};
use crate::{event_field, summarize_tool_detail};

impl Execution {
    pub(super) fn maybe_plan(
        self: &Arc<Self>,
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
                let key = format!("planner:delta:{}", state.plan_version);
                if let Some(guard) = self.reserve(&state.id, key) {
                    self.spawn_planner(
                        rt,
                        forge.clone(),
                        state.id.clone(),
                        "delta".into(),
                        guard,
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
        let key = format!("planner:{}:i{}", stage.id, stage.iteration);
        let Some(guard) = self.reserve(&state.id, key) else {
            return;
        };
        self.spawn_planner(
            rt,
            forge.clone(),
            state.id.clone(),
            stage.id.clone(),
            guard,
            false,
        );
    }

    fn spawn_planner(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        forge: Arc<Forge>,
        mission_id: String,
        stage_id: String,
        guard: WorkerGuard,
        is_delta: bool,
    ) {
        let runner = self.clone();
        let rt_clone = rt.clone();
        rt.spawn(async move {
            let _worker_guard = guard;
            let svc = &runner.svc;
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
        });
    }

    async fn run_planner(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        forge: Arc<Forge>,
        mission_id: String,
        stage_id: String,
        is_delta: bool,
    ) -> Result<(), String> {
        let svc = &self.svc;
        let state = svc.state(&mission_id)?;
        let project = forge
            .projects
            .project_for_workspace(&state.project_id)
            .map_err(|e| e.to_string())?;
        let workspace = PathBuf::from(&project.root);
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
        let graph = forge.workspace_graph(&project).map_err(|e| e.to_string())?;
        let gateway = Arc::new(
            ToolGateway::new(&workspace, WritePolicy::Deny)
                .map_err(|e| e.to_string())?
                .with_codegraph(graph.clone())
                .with_sandbox_tier(profile.sandbox_tier)
                .with_mcp_dir(forge.data_dir.clone())
                .with_storage(forge.storage.clone(), None),
        );
        let router = self.hooks.tool_router();
        router
            .register(&session_id, gateway.clone())
            .map_err(|e| e.to_string())?;

        let result: Result<(), String> = async {
            let context = crate::context::mission_context(&forge, &state.project_id, &session_id,
                state.pending_followup.as_deref().unwrap_or(&state.objective),
                self.hooks.workspace_context(&workspace, &state), vec![], &workspace, graph.as_ref());
            let mut system_prompt = format!(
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
            system_prompt.push_str(&super::org_planner::roster_prompt_section(&state.policy));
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

            let mut tools = readonly_tools();
            profile.plugins.extend_tools(&mut tools, false);
            let spec = SessionSpec {
                session_id: session_id.clone(),
                workspace_id: state.project_id.clone(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt,
                model: profile.model,
                thinking_level: Some(profile.thinking_level),
                skills: vec![],
                tools,
                custom_tools: profile.plugins.custom_tool_schemas(),
                persistence: None,
            };
            let runtime = self.hooks.runtime(&forge.data_dir).await?;
            let invocation_id = format!("mission-plan-{}-{}", mission_id, stage_id);
            let mut buf = String::new();
            let mut last_flush = Instant::now();
            svc.check_execution(&mission_id)?;
            let run = run_prompt_turn_with_failover(
                runtime,
                &session_id,
                Some(spec),
                &profile.fallback_models,
                &invocation_id,
                &user_prompt,
                self.hooks.prompt_images(&forge, &state)?,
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
