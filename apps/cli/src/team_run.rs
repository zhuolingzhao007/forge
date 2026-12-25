use crate::cli_support::*;
use crate::run_cmd::*;
use async_trait::async_trait;
use forge_application::{default_data_dir, Forge};
use forge_domain::*;
use forge_mission::decide::Command;
use forge_mission::events::TaskCard;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, TaskState};
use forge_mission_runner::{ExecutionProfile, IsolationMode, MissionRunner, RunnerHooks};
use forge_protocol::runtime::ModelRef;
use forge_runtime::{model_ref, PiRuntime};
use forge_tools::*;
use forge_verification::VerificationOutcome;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod helpers;
pub(crate) use helpers::*;

struct CliTaskMeta {
    isolation: IsolationMode,
    extra_instructions: Option<String>,
    tools_override: Option<Vec<String>>,
    skills: Vec<String>,
    agent_model: Option<ModelRef>,
    kind: String,
}

struct CliRunnerHooks {
    runtime_dir: PathBuf,
    router: Arc<SessionToolRouter>,
    runtime: tokio::sync::OnceCell<Arc<PiRuntime>>,
    model_router: Mutex<forge_intelligence::ModelRouter>,
    explicit_model: Option<ModelRef>,
    default_model: Option<ModelRef>,
    thinking_level: String,
    read_only: bool,
    ask: bool,
    default_isolation: IsolationMode,
    workspace_context: String,
    task_meta: HashMap<String, CliTaskMeta>,
}

impl CliRunnerHooks {
    async fn shutdown_runtime(&self) {
        if let Some(rt) = self.runtime.get() {
            rt.stop().await;
        }
    }
}

#[async_trait]
impl RunnerHooks for CliRunnerHooks {
    async fn runtime(&self, data_dir: &Path) -> Result<Arc<PiRuntime>, String> {
        let rt = self
            .runtime
            .get_or_try_init(|| async {
                let (started, _sdk) = start_runtime(
                    self.runtime_dir.clone(),
                    data_dir.to_path_buf(),
                    self.router.clone(),
                )
                .await?;
                Ok::<Arc<PiRuntime>, String>(started)
            })
            .await?;
        Ok(rt.clone())
    }

    fn tool_router(&self) -> Arc<SessionToolRouter> {
        self.router.clone()
    }

    fn resolve_execution(
        &self,
        _forge: &Arc<Forge>,
        _state: &MissionState,
        task: Option<&TaskState>,
    ) -> ExecutionProfile {
        let meta = task.and_then(|t| self.task_meta.get(&t.id));
        let kind = meta
            .map(|m| m.kind.as_str())
            .or_else(|| task.map(|t| t.card.kind.as_str()))
            .unwrap_or("implement");
        let tier = model_tier_for_kind(kind);
        let routed = self
            .model_router
            .lock()
            .ok()
            .and_then(|r| r.choose(tier))
            .and_then(|c| model_ref(&c.provider, &c.id));
        let model = self
            .explicit_model
            .clone()
            .or_else(|| meta.and_then(|m| m.agent_model.clone()))
            .or(routed)
            .or_else(|| self.default_model.clone());
        let approval_policy = if self.read_only {
            "readonly".into()
        } else if self.ask {
            "ask".into()
        } else {
            "allow".into()
        };
        let fallback_models = forge_mission_runner::runtime::discover_fallback_models(
            &_forge.data_dir,
            model.as_ref(),
        );
        ExecutionProfile {
            model,
            fallback_models,
            thinking_level: self.thinking_level.clone(),
            approval_policy,
            sandbox_tier: SandboxTier::Workspace,
            isolation: meta.map(|m| m.isolation).unwrap_or(self.default_isolation),
            extra_instructions: meta.and_then(|m| m.extra_instructions.clone()),
            tools_override: meta.and_then(|m| m.tools_override.clone()),
            skills: meta.map(|m| m.skills.clone()).unwrap_or_default(),
        }
    }

    fn workspace_context(&self, _workspace: &Path, _state: &MissionState) -> String {
        self.workspace_context.clone()
    }

    fn write_policy(
        &self,
        _forge: &Arc<Forge>,
        _mission_id: &str,
        _attempt_id: &str,
        profile: &ExecutionProfile,
    ) -> WritePolicy {
        match profile.approval_policy.as_str() {
            "readonly" => WritePolicy::Deny,
            "ask" => WritePolicy::Ask(Arc::new(CliApprovalGate)),
            _ => WritePolicy::Allow,
        }
    }

    fn on_trace(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        attempt_id: &str,
        kind: &str,
        tool: Option<&str>,
        text: &str,
    ) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let body: String = trimmed.chars().take(4000).collect();
        let _ = forge.storage.mission_trace_append(
            mission_id,
            attempt_id,
            now_millis(),
            kind,
            tool,
            &body,
        );
        if kind == "tool" {
            let t = tool.unwrap_or("tool");
            eprintln!("[team][{attempt_id}] tool {t} {}", trimmed.chars().take(120).collect::<String>());
        } else if kind == "status" {
            eprintln!("[team][{attempt_id}] {trimmed}");
        }
    }
}

/// Converts a CLI `PlanFile` into unified `forge_mission::events::TaskCard`s, preserving
/// explicit dependencies, non-frozen contract dependencies, verify levels, and deterministic
/// `verify:L1..L5` markers.
pub(crate) fn plan_to_mission_cards(
    plan: &PlanFile,
    verify_nodes: Option<VerificationLevel>,
) -> Result<Vec<TaskCard>, String> {
    let mut contract_owners: HashMap<String, (String, bool)> = HashMap::new();
    for c in &plan.contracts {
        if let Some(owner) = &c.owner {
            contract_owners.insert(c.id.clone(), (owner.clone(), c.frozen));
        }
    }
    let default_verify_level = verify_nodes
        .map(verification_level_num)
        .unwrap_or(2);
    let mut cards = Vec::with_capacity(plan.tasks.len());
    for pt in &plan.tasks {
        let kind = task_kind(pt.kind.as_deref());
        let mut depends_on = pt.depends_on.clone();
        for consumed in &pt.consumes {
            if let Some((owner, frozen)) = contract_owners.get(consumed) {
                if !frozen && owner != &pt.id && !depends_on.contains(owner) {
                    depends_on.push(owner.clone());
                }
            }
        }
        let mut verify_level = default_verify_level;
        let mut deterministic_verify = false;
        if kind == TaskKind::Verify {
            for skill in &pt.skills {
                let lower = skill.trim().to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("verify:l") {
                    if let Ok(lvl) = rest.parse::<u8>() {
                        verify_level = lvl.clamp(1, 5);
                        deterministic_verify = true;
                        break;
                    }
                }
            }
        }
        let mut est = json!({});
        if deterministic_verify {
            est["deterministicVerify"] = json!(true);
        }
        let card: TaskCard = serde_json::from_value(json!({
            "id": pt.id,
            "objective": pt.objective,
            "kind": kind.as_str(),
            "dependsOn": depends_on,
            "writeScope": pt.write_scope,
            "readScope": [],
            "risk": "low",
            "verifyLevel": verify_level,
            "est": est,
        }))
        .map_err(|e| format!("invalid task {}: {e}", pt.id))?;
        cards.push(card);
    }
    Ok(cards)
}

fn verification_level_num(level: VerificationLevel) -> u8 {
    match level {
        VerificationLevel::L1 => 1,
        VerificationLevel::L2 => 2,
        VerificationLevel::L3 => 3,
        VerificationLevel::L4 => 4,
        VerificationLevel::L5 => 5,
    }
}

pub(crate) async fn cmd_team(args: Vec<String>) -> Result<i32, String> {
    let started = Instant::now();
    let args = parse_team_args(args)?;
    let forge = Arc::new(Forge::open(&args.data_dir).map_err(|e| e.to_string())?);
    let runtime_dir = resolve_active_runtime_dir(&forge, &args.runtime_dir);
    let root = args
        .workspace
        .canonicalize()
        .map_err(|e| format!("cannot open workspace: {e}"))?;
    let environment = prepare_execution_environment(&root, &args.data_dir)?;
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;

    let thinking_level =
        remembered_thinking_level(&args.data_dir).unwrap_or_else(|| "medium".into());
    let explicit_model = match (&args.provider, &args.model) {
        (Some(p), Some(m)) => model_ref(p, m),
        _ => None,
    };
    let default_model =
        resolve_run_model(args.provider.as_deref(), args.model.as_deref(), &args.data_dir)?;
    let default_isolation = args
        .isolation
        .as_deref()
        .map(IsolationMode::parse)
        .transpose()?
        .unwrap_or(IsolationMode::Slot);

    // Compute shared static workspace context ONCE per run (knowledge + project instructions).
    let knowledge = forge_knowledge::KnowledgeService::new(forge.storage.clone());
    let knowledge_fragment = knowledge
        .context_fragment_with_refs(Some(project.id.as_str()), 4)
        .map(|(frag, _, _)| frag)
        .unwrap_or_default();
    let workspace_context = if knowledge_fragment.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n[Project knowledge]\n{knowledge_fragment}")
    };

    let svc = MissionService::new(&forge);
    let mut task_meta: HashMap<String, CliTaskMeta> = HashMap::new();
    let mission_id = if let Some(resume_id) = &args.resume_run {
        let _ = svc.recover_running();
        let st = svc.state(resume_id)?;
        if st.status == "paused" {
            svc.execute(resume_id, Command::Resume, "cli", None)?;
        }
        eprintln!("[team] resuming unified mission {resume_id}");
        resume_id.clone()
    } else if let Some(goal) = &args.goal {
        let policy = json!({
            "confirmMode": "auto",
            "maxAgents": args.max_agents,
            "autoVerify": args.verify_nodes.is_some(),
            "architectReview": false,
            "redteam": false,
            "isolation": default_isolation.as_str(),
        });
        let created = svc.create(
            project.id.as_str().to_string(),
            String::new(),
            goal.clone(),
            Some("quick".into()),
            Some(3),
            policy,
            json!({}),
            "cli",
            None,
        )?;
        svc.execute(&created.id, Command::Start, "cli", None)?;
        eprintln!(
            "[team] mission={} mode=goal max_agents={} isolation={}",
            created.id,
            args.max_agents,
            default_isolation.as_str()
        );
        created.id
    } else {
        let plan_text = std::fs::read_to_string(&args.plan_path)
            .map_err(|e| format!("cannot read plan: {e}"))?;
        let plan: PlanFile =
            serde_json::from_str(&plan_text).map_err(|e| format!("invalid plan json: {e}"))?;
        if plan.tasks.is_empty() {
            return Err("plan has no tasks".into());
        }
        let cards = plan_to_mission_cards(&plan, args.verify_nodes)?;

        // Resolve optional team members & per-task agent presets.
        let mut member_contexts: HashMap<String, AgentRunContext> = HashMap::new();
        let mut member_order: Vec<String> = Vec::new();
        if let Some(instance_id) = args.team_instance.as_deref() {
            load_team_member_contexts(
                &forge.teams(),
                instance_id,
                &mut member_contexts,
                &mut member_order,
            )?;
        } else if let Some(team_id) = args.team.as_deref() {
            let inst = forge
                .teams()
                .instantiate(team_id, None, Some(project.id.clone()))
                .map_err(|e| e.to_string())?;
            load_team_member_contexts(
                &forge.teams(),
                inst.id.as_str(),
                &mut member_contexts,
                &mut member_order,
            )?;
        }
        let mut load: HashMap<String, usize> = HashMap::new();
        for pt in &plan.tasks {
            let iso_str = normalize_isolation(&pt.isolation)?;
            let task_iso = args
                .isolation
                .as_deref()
                .map(IsolationMode::parse)
                .transpose()?
                .unwrap_or_else(|| IsolationMode::parse(&iso_str).unwrap_or(default_isolation));
            let agent_ctx = if let Some(agent_ref) = pt.agent.as_deref() {
                let rev = forge
                    .agents()
                    .active_revision(agent_ref)
                    .map_err(|e| e.to_string())?;
                Some(agent_run_context(&rev, None))
            } else {
                choose_member_for_task(pt, &member_order, &member_contexts, &load).map(|m| {
                    *load.entry(m.agent_id.clone()).or_insert(0) += 1;
                    m
                })
            };
            let mut extra_parts = Vec::new();
            if let Some(ctx) = &agent_ctx {
                if !ctx.instructions.trim().is_empty() {
                    let excerpt: String = ctx.instructions.trim().chars().take(4000).collect();
                    extra_parts.push(format!("Agent ({}):\n{excerpt}", ctx.display_name));
                }
            }
            if !pt.acceptance.is_empty() {
                extra_parts.push(format!(
                    "Acceptance criteria:\n{}",
                    pt.acceptance
                        .iter()
                        .map(|a| format!("- {a}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
            let agent_model = agent_ctx.as_ref().and_then(|ctx| {
                match (&ctx.model_provider, &ctx.model_model) {
                    (Some(p), Some(m)) => model_ref(p, m),
                    _ => None,
                }
            });
            let tools_override = agent_ctx
                .as_ref()
                .filter(|ctx| !ctx.tools.is_empty())
                .map(|ctx| ctx.tools.clone());
            task_meta.insert(
                pt.id.clone(),
                CliTaskMeta {
                    isolation: task_iso,
                    extra_instructions: if extra_parts.is_empty() {
                        None
                    } else {
                        Some(extra_parts.join("\n\n"))
                    },
                    tools_override,
                    skills: pt.skills.clone(),
                    agent_model,
                    kind: task_kind(pt.kind.as_deref()).as_str().to_string(),
                },
            );
        }

        let policy = json!({
            "confirmMode": "auto",
            "maxAgents": args.max_agents,
            "autoVerify": args.verify_nodes.is_some(),
            "architectReview": false,
            "redteam": false,
            "isolation": default_isolation.as_str(),
        });
        let title = format!(
            "CLI Team: {}",
            args.plan_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("plan")
        );
        let objective = format!("Execute team plan {}", args.plan_path.display());
        let created = svc.create(
            project.id.as_str().to_string(),
            title,
            objective,
            Some("quick".into()),
            Some(3),
            policy,
            json!({}),
            "cli",
            None,
        )?;
        svc.execute(
            &created.id,
            Command::AddTasks {
                plan_version: 1,
                tasks: cards,
            },
            "cli",
            None,
        )?;
        svc.execute(&created.id, Command::Start, "cli", None)?;
        eprintln!(
            "[team] mission={} tasks={} max_agents={} isolation={}",
            created.id,
            plan.tasks.len(),
            args.max_agents,
            default_isolation.as_str()
        );
        created.id
    };

    let model_router = build_model_router(&environment.config, default_model.as_ref(), &args.data_dir);
    let hooks = Arc::new(CliRunnerHooks {
        runtime_dir,
        router: Arc::new(SessionToolRouter::new()),
        runtime: tokio::sync::OnceCell::new(),
        model_router: Mutex::new(model_router),
        explicit_model,
        default_model,
        thinking_level,
        read_only: args.read_only,
        ask: args.ask,
        default_isolation,
        workspace_context,
        task_meta,
    });
    let runner = MissionRunner::new(hooks.clone());
    let final_state = runner
        .run_to_completion(&forge, &mission_id, Duration::from_secs(1800))
        .await;
    hooks.shutdown_runtime().await;
    let final_state = final_state?;

    let mut failures = final_state
        .tasks
        .iter()
        .filter(|t| t.status != "merged" && t.status != "stale" && t.status != "superseded")
        .count();

    let mut final_verify_passed = true;
    if let Some(level) = args.verify {
        if failures == 0 {
            let changed: Vec<String> = final_state
                .attempts
                .iter()
                .filter(|a| a.status == "accepted")
                .flat_map(|a| a.changed_files.clone())
                .collect();
            let vout = forge_mission_runner::verification::verify_changes(
                &forge,
                &root,
                project.id.as_str(),
                verification_level_num(level),
                &changed,
            )
            .await?;
            eprintln!("[team] final verify {}: {}", level.as_str(), vout.summary);
            if vout.ran_checks && !vout.passed {
                final_verify_passed = false;
                failures += 1;
            }
        }
    }

    let total_tokens: i64 = final_state.attempts.iter().map(|a| a.tokens).sum();
    let total_cost: f64 = final_state.attempts.iter().map(|a| a.cost).sum();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "missionId": final_state.id,
                "status": final_state.status,
                "elapsedMs": elapsed_ms,
                "tokens": total_tokens,
                "costUsd": total_cost,
                "failures": failures,
                "verified": final_verify_passed,
                "tasks": final_state.tasks.iter().map(|t| json!({
                    "id": t.id,
                    "status": t.status,
                    "attempts": t.attempts,
                })).collect::<Vec<_>>(),
            }))
            .unwrap_or_default()
        );
    } else {
        eprintln!(
            "[team] mission {} finished status={} failures={} tokens={} elapsed_ms={}",
            final_state.id, final_state.status, failures, total_tokens, elapsed_ms
        );
    }
    Ok(if failures == 0 && final_state.status == "completed" {
        0
    } else {
        1
    })
}

pub(crate) async fn cmd_benchmark(args: Vec<String>) -> Result<i32, String> {
    let mut fixture_dir = None;
    let mut data_dir = default_data_dir();
    let mut only_variants: Vec<String> = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--fixture" => fixture_dir = Some(PathBuf::from(next("--fixture")?)),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--variant" => only_variants.push(next("--variant")?),
            other => return Err(format!("unknown benchmark option: {other}")),
        }
    }
    let dir = fixture_dir.ok_or("benchmark requires --fixture DIR")?;
    let fixture = forge_evaluation::load_fixture(&dir)?;
    let mut variants = forge_evaluation::load_variants(&fixture)?;
    if !only_variants.is_empty() {
        variants.retain(|v| only_variants.contains(&v.id));
    }
    if variants.is_empty() {
        return Err("no variants selected".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let mut failures = 0;
    let repetitions = fixture.meta.repetitions.max(1);
    for variant in &variants {
        let mut passed = 0u32;
        let mut total_ms = 0u64;
        for _ in 0..repetitions {
            let outcome =
                forge_evaluation::run_variant(Some(forge.storage.clone()), &fixture, variant)
                    .await?;
            total_ms += outcome.duration_ms;
            if outcome.success {
                passed += 1;
            } else {
                eprintln!(
                    "[benchmark][{}] attempt failed: {}",
                    outcome.variant_id, outcome.output_tail
                );
                for check in &outcome.checks {
                    if !check.success {
                        eprintln!(
                            "[benchmark][{}] check {} failed: {}",
                            outcome.variant_id, check.id, check.output_tail
                        );
                    }
                }
            }
        }
        println!(
            "{}\t{}/{}\tpass_rate={:.0}%\tavg={}ms",
            variant.id,
            passed,
            repetitions,
            100.0 * passed as f64 / repetitions as f64,
            total_ms / repetitions as u64
        );
        if passed < repetitions {
            failures += 1;
        }
    }
    Ok(if failures == 0 { 0 } else { 1 })
}
