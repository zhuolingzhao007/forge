use async_trait::async_trait;
use forge_application::{default_data_dir, Forge};
use forge_context::{assemble_context, ContextItem, SkillRegistry};
use forge_domain::*;
use forge_execution::SchedulerConfig;
use forge_knowledge::{ReadinessReport, RetroReport};
use forge_tools::{
    ApprovalGate, ApprovalRequest, SessionToolRouter, ToolGateway, WritePolicy, TOOL_NAMES,
};
use forge_verification::VerificationOutcome;
use forge_workspace::WorkspaceManager;
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult};
use forge_runtime::{model_ref, PiRuntime, RuntimeOptions, ToolHandler};
use forge_store::AgentSessionRecord;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const USAGE: &str = "usage:
  forge [run] [options] <prompt>      run the coding agent
  forge team --plan plan.json [options]
  forge verify [options]
  forge runs [--workspace DIR] [--limit N]
  forge snapshot [--workspace DIR] --json
  forge knowledge add|list ...
  forge experience list|approve|reject ...
  forge retro <run-id>
  forge evolve <run-id>       # complete self-evolution cycle: retro + feedback + promotion
  forge audit [--workspace DIR] [--deep]
  forge skills list
  forge recover [--data-dir DIR] [--mark-paused] [--workspace DIR]
  forge benchmark --fixture DIR [--variant ID] [--data-dir DIR]
  forge inspect <run-id> [--data-dir DIR]    # metrics/span report
  forge doctor [--data-dir DIR] [--runtime-dir DIR]
  forge mission create --workspace DIR objective | list | handoff <id> [--run ID --completed TEXT --remaining TEXT] | resume <id>
  forge storage inspect | gc [--data-dir DIR] [--dry-run]
  forge project index|inspect|symbols <query> [--workspace DIR] [--data-dir DIR]
  forge providers list [--workspace DIR]
  forge serve [--listen 127.0.0.1:7878] --token TOKEN [--data-dir DIR]
  forge --help

run options:
  --workspace DIR        project root (default: cwd)
  --provider P --model M model override (default: remembered UI model from ui-settings.json, else first available Pi model)
  --read-only            deny write/edit/command tools
  --ask                  ask for approval before every write/edit/command
  --worktree             run in a fresh detached git worktree (kept after run)
  --verify LEVEL         run verification after agent completion (L1..L5)
  --resume SESSION_ID    resume a persisted Pi session
  --mission MISSION_ID   inject mission handoff context and auto-record handoff
  --system-prompt TEXT   override system prompt

team options:
  --plan FILE            JSON plan: {tasks:[{id,objective,depends_on,write_scope,resources,kind,isolation:shared|worktree}]}
  --max-agents N         max concurrent task sessions (default 2)
  --mission MISSION_ID   auto-record handoff for failed/pending tasks
  --verify-nodes LEVEL   add per-task Verification DAG nodes (L1..L5)
  --resource KEY=CAP     resource capacity (repeatable; defaults: heavy_build=1, light_tests=4, llm_sessions=4, worktrees=3)
  plus --workspace/--data-dir/--runtime-dir/--provider/--model/--read-only/--ask/--verify

verify options:
  --workspace DIR | --level L1..L5 | --changed PATH (repeatable) | --no-cache";

struct RunArgs {
    workspace: PathBuf,
    workspace_explicit: bool,
    runtime_dir: PathBuf,
    data_dir: PathBuf,
    provider: Option<String>,
    model: Option<String>,
    system_prompt: String,
    read_only: bool,
    ask: bool,
    worktree: bool,
    verify: Option<VerificationLevel>,
    resume: Option<String>,
    mission: Option<String>,
    prompt: String,
}

fn default_runtime_dir() -> PathBuf {
    std::env::var_os("FORGE_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../runtime/pi")
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from("runtime/pi"))
        })
}

fn remembered_model(data_dir: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(data_dir.join("ui-settings.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let raw = value.get("model")?.as_str()?;
    if raw.is_empty() || raw == "auto" {
        return None;
    }
    let (provider, id) = raw.split_once("::")?;
    if provider.is_empty() || id.is_empty() {
        return None;
    }
    Some((provider.to_string(), id.to_string()))
}

async fn remove_task_worktree(project_root: &Path, worktree: &Option<PathBuf>, task_id: &str) {
    if let Some(wt) = worktree {
        if let Err(err) = WorkspaceManager::remove_worktree(project_root, wt, true).await {
            eprintln!("[team][{task_id}] worktree cleanup failed: {err}");
        }
    }
}

fn pick_worker_summary<'a>(last: &'a str, all: &'a str, fallback: &'a str) -> &'a str {
    if !last.trim().is_empty() {
        last.trim()
    } else if !all.trim().is_empty() {
        all.trim()
    } else {
        fallback
    }
}

fn resolve_run_model(
    provider: Option<&str>,
    model: Option<&str>,
    data_dir: &Path,
) -> Result<Option<forge_protocol::runtime::ModelRef>, String> {
    match (provider, model) {
        (Some(p), Some(m)) => Ok(model_ref(p, m)),
        (None, None) => Ok(remembered_model(data_dir).and_then(|(p, m)| model_ref(&p, &m))),
        _ => Err("--provider and --model must be given together".into()),
    }
}

fn parse_run_args(raw: Vec<String>) -> Result<RunArgs, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut workspace_explicit = false;
    let mut runtime_dir = default_runtime_dir();
    let mut data_dir = default_data_dir();
    let mut provider = None;
    let mut model = None;
    let mut read_only = false;
    let mut ask = false;
    let mut worktree = false;
    let mut verify = None;
    let mut resume = None;
    let mut mission = None;
    let mut system_prompt =
        "You are Forge's coding agent. Work on the user's project using only the provided tools. Read files before editing; read_file returns a `[metadata]` JSON line whose `sha256` field (BLAKE3, whole file) must be passed verbatim as expected_hash to edit_file/write_file. Never compute hashes externally. Never modify source files through run_command (no python/sed heredocs, redirection or tee): always use edit_file/write_file so write scope, conflict checks and the edit journal apply. Be efficient: search first and read only relevant line ranges with read_file offset/limit; implement the change and run tests instead of reading unrelated files. Do not stop until the requested task is complete. Keep answers concise."
            .to_string();
    let mut words = Vec::new();
    let mut iter = raw.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => {
                workspace = PathBuf::from(next("--workspace")?);
                workspace_explicit = true;
            }
            "--runtime-dir" => runtime_dir = PathBuf::from(next("--runtime-dir")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--provider" => provider = Some(next("--provider")?),
            "--model" => model = Some(next("--model")?),
            "--system-prompt" => system_prompt = next("--system-prompt")?,
            "--resume" => resume = Some(next("--resume")?),
            "--mission" => mission = Some(next("--mission")?),
            "--read-only" => read_only = true,
            "--ask" => ask = true,
            "--worktree" => worktree = true,
            "--verify" => {
                let value = next("--verify")?;
                verify = Some(VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?);
            }
            "-h" | "--help" => return Err(USAGE.into()),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => words.push(other.to_string()),
        }
    }
    if read_only && ask {
        return Err("--read-only and --ask are mutually exclusive".into());
    }
    if words.is_empty() {
        return Err("missing prompt".into());
    }
    Ok(RunArgs {
        workspace,
        workspace_explicit,
        runtime_dir,
        data_dir,
        provider,
        model,
        system_prompt,
        read_only,
        ask,
        worktree,
        verify,
        resume,
        mission,
        prompt: words.join(" "),
    })
}

struct CliApprovalGate;

#[async_trait]
impl ApprovalGate for CliApprovalGate {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        let summary = request.summary.clone();
        let tool = request.tool.clone();
        eprintln!("\n[approval] {tool}: {summary}\n[approval] allow? [y/N]");
        tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).map(|_| ()).unwrap_or(());
            matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
        })
        .await
        .unwrap_or(false)
    }
}

struct SharedGateway(Arc<ToolGateway>);

#[async_trait]
impl ToolHandler for SharedGateway {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        self.0.execute(params).await
    }
}

fn event_field<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn policy_from_flags(read_only: bool, ask: bool) -> WritePolicy {
    if read_only {
        WritePolicy::Deny
    } else if ask {
        WritePolicy::Ask(Arc::new(CliApprovalGate))
    } else {
        WritePolicy::Allow
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(|s| s.as_str()) {
        Some("-h") | Some("--help") | None => {
            println!("{USAGE}");
            Ok(0)
        }
        Some("verify") => cmd_verify(args[1..].to_vec()).await,
        Some("runs") => cmd_runs(args[1..].to_vec()),
        Some("snapshot") => cmd_snapshot(args[1..].to_vec()),
        Some("knowledge") => cmd_knowledge(args[1..].to_vec()),
        Some("experience") => cmd_experience(args[1..].to_vec()),
        Some("retro") => cmd_retro(args[1..].to_vec()),
        Some("evolve") => cmd_evolve(args[1..].to_vec()),
        Some("audit") => cmd_audit(args[1..].to_vec()),
        Some("skills") => cmd_skills(args[1..].to_vec()),
        Some("recover") => cmd_recover(args[1..].to_vec()),
        Some("benchmark") => cmd_benchmark(args[1..].to_vec()).await,
        Some("inspect") => cmd_inspect(args[1..].to_vec()),
        Some("doctor") => cmd_doctor(args[1..].to_vec()).await,
        Some("mission") => cmd_mission(args[1..].to_vec()),
        Some("storage") => cmd_storage(args[1..].to_vec()),
        Some("project") => cmd_project(args[1..].to_vec()),
        Some("providers") => cmd_providers(args[1..].to_vec()),
        Some("serve") => cmd_serve(args[1..].to_vec()).await,
        Some("team") => cmd_team(args[1..].to_vec()).await,
        Some("run") => cmd_run(args[1..].to_vec()).await,
        _ => cmd_run(args).await,
    };
    let code = match code {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            1
        }
    };
    if code != 0 {
        std::process::exit(code);
    }
}

fn default_resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../resources")
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from("resources"))
        })
}

fn build_context(
    objective_phase: &str,
    base: &str,
    forge: &Forge,
    project_id: &str,
    project_root: &Path,
    run_id: Option<&str>,
) -> Result<String, String> {
    let registry = SkillRegistry::load_dir(&default_resources_dir().join("skills")).unwrap_or_default();
    let mut items = vec![ContextItem::new("base-instructions", "instruction", base, 100, 1.0, true).with_confidence(1.0)];
    for skill in registry.select_for_phase(objective_phase).into_iter().take(2) {
        let content: String = skill.content.chars().take(skill.max_context_tokens * 3).collect();
        items.push(ContextItem::new(
            &skill.id,
            "skill",
            format!("{}\n{}", skill.description, content),
            70,
            0.9,
            false,
        ));
    }
    let registry = forge_provider_sdk::ProviderRegistry::load_for_project(project_root);
    let request = forge_provider_sdk::ContextRequest {
        root: project_root.to_string_lossy().into_owned(),
        objective: String::new(),
        phase: objective_phase.to_string(),
    };
    for item in registry.context_items(&request) {
        items.push(ContextItem::new(&item.id, &item.kind, item.content, item.priority, item.relevance, item.required));
    }
    let knowledge = forge.knowledge();
    if let Ok(facts) = knowledge.list_knowledge(Some(project_id), 6) {
        for item in facts {
            items.push(ContextItem::new(
                &item.id,
                &item.kind,
                format!("{}: {}", item.title, item.content),
                55,
                0.75,
                false,
            ));
        }
    }
    if let Ok(active) = knowledge.list_experiences(Some(ExperienceStatus::Active), 5) {
        let mut applied_ids = Vec::new();
        for exp in active {
            applied_ids.push(exp.id.clone());
            items.push(ContextItem::new(
                &exp.id,
                "experience",
                format!("{} — {}", exp.title, exp.rule),
                55,
                0.7,
                false,
            ));
        }
        if let Some(run_id) = run_id {
            if let Err(err) = knowledge.record_applied_experiences(run_id, Some(project_id), &applied_ids) {
                eprintln!("[evolve] failed to record applied experiences: {err}");
            }
        }
    }
    let artifact = assemble_context(items, 6000)?;
    eprintln!(
        "[forge] context tokens≈{} items={:?}",
        artifact.used_tokens,
        artifact.manifest.iter().map(|(k, id, _)| format!("{k}:{id}")).collect::<Vec<_>>()
    );
    Ok(artifact.text)
}

fn cmd_skills(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    if sub != "list" {
        return Err(format!("unknown skills subcommand: {sub}"));
    }
    let registry = SkillRegistry::load_dir(&default_resources_dir().join("skills"))?;
    if registry.skills.is_empty() {
        println!("no skills found in {}", default_resources_dir().join("skills").display());
        return Ok(0);
    }
    for skill in &registry.skills {
        println!(
            "{}\t{}\tphases={}\ttools={}\t{}",
            skill.id,
            skill.version,
            skill.phases.join(","),
            skill.requires_tools.join(","),
            skill.description
        );
    }
    Ok(0)
}

fn cmd_recover(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut mark_paused = false;
    let mut workspace: Option<PathBuf> = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--workspace" | "--cwd" => workspace = Some(PathBuf::from(iter.next().ok_or("missing value for --workspace")?)),
            "--mark-paused" => mark_paused = true,
            other => return Err(format!("unknown recover option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    if let Some(root) = workspace {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let report = forge_application::reconcile_edits(&forge.storage, &root).map_err(|e| e.to_string())?;
        if report.checked > 0 {
            println!("reconcile: checked={} applied={} not_applied={} conflicts={}", report.checked, report.applied, report.not_applied, report.conflicts);
            for entry in report.entries {
                println!("  {entry}");
            }
        }
    }
    let mut stale = Vec::new();
    for project in forge.projects.list().map_err(|e| e.to_string())? {
        for run in forge.runs.list_runs(Some(project.id.as_str()), 200).map_err(|e| e.to_string())? {
            if matches!(run.status, RunStatus::Executing | RunStatus::Verifying | RunStatus::Recovering) {
                stale.push(run);
            }
        }
    }
    if stale.is_empty() {
        println!("no interrupted runs");
        return Ok(0);
    }
    for mut run in stale {
        if mark_paused {
            forge.runs.transition(&mut run, RunStatus::Paused).map_err(|e| e.to_string())?;
            println!("{}\tpaused\t{}", run.id, run.request);
        } else {
            println!("{}\t{}\t{}", run.id, run.status.as_str(), run.request);
        }
    }
    Ok(0)
}

async fn cmd_run(args: Vec<String>) -> Result<i32, String> {
    let mut args = parse_run_args(args)?;
    let forge = Forge::open(&args.data_dir).map_err(|e| e.to_string())?;

    if let Some(session_id) = &args.resume {
        if let Some(record) = forge.storage.get_agent_session(session_id).map_err(|e| e.to_string())? {
            if !args.workspace_explicit {
                args.workspace = PathBuf::from(&record.workspace_root);
            }
        } else {
            return Err(format!("session not found: {session_id}"));
        }
    }

    let project_root = args.workspace.canonicalize().map_err(|e| {
        format!("cannot open workspace {}: {e}", args.workspace.display())
    })?;
    let project = forge.projects.open_project(&project_root).map_err(|e| e.to_string())?;
    let base_revision = WorkspaceManager::head(&project_root).await.ok().flatten();

    let mut run = forge
        .runs
        .create_run(
            &project.id,
            &args.prompt,
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            base_revision.clone(),
        )
        .map_err(|e| e.to_string())?;
    eprintln!("[forge] project={} run={}", project.name, run.id);

    let mut workspace_root = project_root.clone();
    if args.worktree {
        if base_revision.is_none() {
            return Err("--worktree requires a git repository with at least one commit".into());
        }
        let dest = WorkspaceManager::worktree_path(&args.data_dir, project.id.as_str(), run.id.as_str());
        WorkspaceManager::create_worktree(&project_root, &dest).await.map_err(|e| e.to_string())?;
        eprintln!("[forge] worktree={} (kept after run)", dest.display());
        workspace_root = dest.canonicalize().map_err(|e| e.to_string())?;
    }

    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;

    let gateway = Arc::new(
        ToolGateway::new(&workspace_root, policy_from_flags(args.read_only, args.ask))
            .map_err(|e| e.to_string())?
            .with_storage(forge.storage.clone(), Some(run.id.clone())),
    );
    let runtime = start_runtime(args.runtime_dir.clone(), Arc::new(SharedGateway(gateway))).await?;

    let session_id = args
        .resume
        .clone()
        .unwrap_or_else(|| format!("session-{}", run.id));
    let invocation_id = format!("invocation-{}", run.id);
    let model = resolve_run_model(args.provider.as_deref(), args.model.as_deref(), &args.data_dir)?;
    let base_prompt = match &args.mission {
        Some(mission_id) => match forge_application::MissionService::new(forge.storage.clone()).resume_context(mission_id) {
            Ok(ctx) => format!("{ctx}\n\n{}", args.system_prompt),
            Err(err) => { eprintln!("[forge] mission context unavailable: {err}"); args.system_prompt.clone() }
        },
        None => args.system_prompt.clone(),
    };
    let assembled_system_prompt = build_context(
        "implement",
        &base_prompt,
        &forge,
        project.id.as_str(),
        &project_root,
        Some(run.id.as_str()),
    )
    .unwrap_or_else(|err| {
        eprintln!("[forge] context assembly failed, using base prompt: {err}");
        args.system_prompt.clone()
    });
    let session_dir = args.data_dir.join("sessions").join(&session_id);
    let created = runtime
        .create_session(SessionCreateParams {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: workspace_root.to_string_lossy().into_owned(),
            system_prompt: assembled_system_prompt,
            model,
            skills: vec![],
            tools: TOOL_NAMES.iter().map(|s| s.to_string()).collect(),
            persistence: Some(SessionPersistence {
                mode: "persistent".into(),
                directory: Some(session_dir.to_string_lossy().into_owned()),
                restore: args.resume.is_some(),
            }),
        })
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[forge] session={} model={} file={}",
        created.session_id,
        created.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_else(|| "default".into()),
        created.session_file.clone().unwrap_or_else(|| "memory".into())
    );
    let now = now_millis();
    let _ = forge.storage.upsert_agent_session(&AgentSessionRecord {
        id: session_id.clone(),
        project_id: Some(project.id.to_string()),
        run_id: Some(run.id.to_string()),
        workspace_root: workspace_root.to_string_lossy().into_owned(),
        session_file: created.session_file.clone(),
        model_provider: created.model.as_ref().map(|m| m.provider.clone()),
        model_id: created.model.as_ref().map(|m| m.id.clone()),
        created_at: now,
        updated_at: now,
    });

    install_ctrl_c(&runtime, &session_id);

    let mut events = runtime.subscribe();
    let accepted = runtime.prompt(&session_id, &invocation_id, &args.prompt).await.map_err(|e| e.to_string())?;
    if !accepted.accepted {
        return Err("runtime rejected prompt".into());
    }

    let mut agent_failed = false;
    let mut cancelled = false;
    loop {
        let event = match events.recv().await {
            Ok(e) => e,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                eprintln!("[forge] dropped {n} events");
                continue;
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                return Err("runtime event stream closed".into())
            }
        };
        let params = &event.params;
        if event_field(params, "sessionId") != session_id || event_field(params, "invocationId") != invocation_id {
            continue;
        }
        match event.method.as_str() {
            "agent.textDelta" => {
                print!("{}", event_field(params, "text"));
                let _ = std::io::stdout().flush();
            }
            "agent.toolStarted" => {
                eprintln!("\n[forge] → {}({})", event_field(params, "name"), params.get("arguments").cloned().unwrap_or(Value::Null));
            }
            "agent.toolFinished" => {
                let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                eprintln!("[forge] ← {} {}", event_field(params, "name"), if ok { "ok" } else { "error" });
            }
            "agent.usage" => {
                if let Some(usage) = params.get("usage") {
                    eprintln!(
                        "[forge] usage in={} out={}",
                        usage.get("input").and_then(|v| v.as_u64()).unwrap_or(0),
                        usage.get("output").and_then(|v| v.as_u64()).unwrap_or(0)
                    );
                }
            }
            "agent.completed" => {
                println!("\n[forge] completed");
                break;
            }
            "agent.aborted" => {
                println!("\n[forge] aborted");
                cancelled = true;
                break;
            }
            "agent.failed" => {
                eprintln!("\n[forge] failed: {}", event_field(params, "error"));
                agent_failed = true;
                break;
            }
            _ => {}
        }
    }

    let _ = runtime.close_session(&session_id).await;
    runtime.stop().await;

    let mut exit_code = if agent_failed { 1 } else if cancelled { 130 } else { 0 };
    if agent_failed {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
    } else if cancelled {
        let _ = forge.runs.transition(&mut run, RunStatus::Cancelled);
    } else if let Some(level) = args.verify {
        let _ = forge.runs.transition(&mut run, RunStatus::Verifying);
        match run_verification(&forge, &project_root, level, &[], project.id.as_str(), run.id.as_str(), true).await {
            Ok(passed) => {
                let _ = forge.runs.transition(&mut run, if passed { RunStatus::Completed } else { RunStatus::Failed });
                if !passed {
                    exit_code = 1;
                }
            }
            Err(err) => {
                eprintln!("[forge] verification error: {err}");
                let _ = forge.runs.transition(&mut run, RunStatus::Failed);
                exit_code = 1;
            }
        }
    } else {
        let _ = forge.runs.transition(&mut run, RunStatus::Completed);
    }
    if let Some(mission_id) = &args.mission {
        let remaining = if run.status == RunStatus::Completed { String::new() } else { run.status.as_str().to_string() };
        let service = forge_application::MissionService::new(forge.storage.clone());
        if let Err(err) = service.add_handoff(
            mission_id,
            Some(run.id.as_str()),
            &args.prompt,
            &remaining,
            run.base_revision.as_deref().unwrap_or(""),
        ) {
            eprintln!("[forge] mission handoff failed: {err}");
        }
    }
    run_evolution(&forge, run.id.as_str());
    eprintln!("[forge] run {} finished with status {}", run.id, run.status.as_str());
    Ok(exit_code)
}

async fn start_runtime(runtime_dir: PathBuf, handler: Arc<dyn ToolHandler>) -> Result<Arc<PiRuntime>, String> {
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir,
            tool_handler: handler,
            stderr_prefix: "pi".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    let info = runtime.initialize(env!("CARGO_PKG_VERSION")).await.map_err(|e| e.to_string())?;
    eprintln!("[forge] runtime={} sdk={} protocol={}", info.runtime, info.sdk_version, info.protocol_version);
    Ok(runtime)
}

fn install_ctrl_c(runtime: &Arc<PiRuntime>, session_id: &str) {
    let runtime = runtime.clone();
    let session_id = session_id.to_string();
    let cancel_count = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        while tokio::signal::ctrl_c().await.is_ok() {
            let count = cancel_count.fetch_add(1, Ordering::SeqCst);
            if count == 0 {
                eprintln!("\n[forge] aborting invocation…");
                let _ = runtime.abort(&session_id).await;
            } else {
                eprintln!("[forge] forced exit");
                std::process::exit(130);
            }
        }
    });
}

async fn run_verification(
    forge: &Forge,
    project_root: &Path,
    level: VerificationLevel,
    changed: &[String],
    project_id: &str,
    run_id: &str,
    use_cache: bool,
) -> Result<bool, String> {
    let plan = forge.verification.plan(project_root, level, changed).map_err(|e| e.to_string())?;
    println!("[verify] level={} revision={}", plan.level.as_str(), plan.revision);
    for rationale in &plan.rationale {
        println!("[verify] rationale: {rationale}");
    }
    for check in &plan.checks {
        println!("[verify] check {} ({}): {} {}", check.id, check.kind, check.program, check.args.join(" "));
    }
    let engine = if use_cache {
        (*forge.verification).clone()
    } else {
        (*forge.verification).clone().with_cache(false)
    };
    let result = engine
        .execute(project_root, &plan, Some(project_id), Some(run_id))
        .await
        .map_err(|e| e.to_string())?;
    for check in &result.checks {
        println!("[verify] {} {} ({} ms)", check.outcome.as_str(), check.check_id, check.duration_ms);
        if check.outcome != VerificationOutcome::Passed {
            if let Some(err) = &check.error {
                println!("         error: {err}");
            }
            if !check.stderr_tail.trim().is_empty() {
                println!("         stderr tail:\n{}", check.stderr_tail);
            }
            if !check.stdout_tail.trim().is_empty() {
                println!("         stdout tail:\n{}", check.stdout_tail);
            }
        }
    }
    println!(
        "[verify] outcome={} executed={} cached={} duration={}ms",
        result.outcome.as_str(),
        result.executed_level.as_str(),
        result.cached,
        result.duration_ms
    );
    Ok(result.outcome == VerificationOutcome::Passed)
}

async fn cmd_verify(args: Vec<String>) -> Result<i32, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut level = VerificationLevel::L2;
    let mut changed = Vec::new();
    let mut data_dir = default_data_dir();
    let mut use_cache = true;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--level" => {
                let value = next("--level")?;
                level = VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?;
            }
            "--changed" => changed.push(next("--changed")?),
            "--no-cache" => use_cache = false,
            other => return Err(format!("unknown verify option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let passed = run_verification(&forge, &root, level, &changed, project.id.as_str(), "", use_cache).await?;
    Ok(if passed { 0 } else { 1 })
}

fn cmd_runs(args: Vec<String>) -> Result<i32, String> {
    let mut workspace: Option<PathBuf> = None;
    let mut data_dir = default_data_dir();
    let mut limit = 10usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = Some(PathBuf::from(next("--workspace")?)),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--limit" => limit = next("--limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown runs option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project_id = match workspace {
        Some(root) => {
            let root = root.canonicalize().map_err(|e| e.to_string())?;
            let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
            Some(project.id.to_string())
        }
        None => None,
    };
    let runs = forge.runs.list_runs(project_id.as_deref(), limit).map_err(|e| e.to_string())?;
    if runs.is_empty() {
        println!("no runs");
        return Ok(0);
    }
    for run in runs {
        let request: String = run.request.chars().take(80).collect();
        println!("{}\t{}\t{}\t{}\t{}", run.id, run.status.as_str(), run.strategy.as_str(), run.created_at, request.replace('\n', " "));
    }
    Ok(0)
}

fn cmd_snapshot(args: Vec<String>) -> Result<i32, String> {
    let mut workspace: Option<PathBuf> = None;
    let mut data_dir = default_data_dir();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = Some(PathBuf::from(next("--workspace")?)),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--json" => {}
            other => return Err(format!("unknown snapshot option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let projects = if let Some(root) = workspace {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        vec![forge.projects.open_project(&root).map_err(|e| e.to_string())?]
    } else {
        forge.projects.list().map_err(|e| e.to_string())?
    };
    let mut runs = Vec::new();
    for project in &projects {
        for run in forge.runs.list_runs(Some(project.id.as_str()), 20).map_err(|e| e.to_string())? {
            runs.push(serde_json::json!({
                "id": run.id, "projectId": run.project_id, "request": run.request,
                "strategy": run.strategy.as_str(), "status": run.status.as_str(),
                "risk": run.risk.as_str(), "baseRevision": run.base_revision,
                "createdAt": run.created_at, "updatedAt": run.updated_at,
            }));
        }
    }
    runs.sort_by_key(|r| -r["createdAt"].as_i64().unwrap_or(0));
    runs.truncate(50);
    let snapshot = serde_json::json!({
        "sequence": forge.storage.latest_event_seq().map_err(|e| e.to_string())?,
        "projects": projects.iter().map(|p| serde_json::json!({
            "id": p.id, "name": p.name, "root": p.root, "updatedAt": p.updated_at
        })).collect::<Vec<_>>(),
        "runs": runs,
    });
    println!("{}", serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?);
    Ok(0)
}

fn cmd_knowledge(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut kind = "fact".to_string();
    let mut title = None;
    let mut content = None;
    let mut source = None;
    let mut limit = 20usize;
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().cloned().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--kind" => kind = next("--kind")?,
            "--title" => title = Some(next("--title")?),
            "--content" => content = Some(next("--content")?),
            "--source" => source = Some(next("--source")?),
            "--limit" => limit = next("--limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown knowledge option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let service = forge.knowledge();
    match sub {
        "add" => {
            let title = title.ok_or("knowledge add requires --title")?;
            let content = content.ok_or("knowledge add requires --content")?;
            let item = service
                .add_knowledge(Some(project.id.as_str()), &kind, &title, &content, source.as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&item).map_err(|e| e.to_string())?);
            Ok(0)
        }
        "list" => {
            let items = service.list_knowledge(Some(project.id.as_str()), limit).map_err(|e| e.to_string())?;
            for item in items {
                println!("{}\t[{}]\t{}\t{}", item.id, item.kind, item.title, item.content);
            }
            Ok(0)
        }
        other => Err(format!("unknown knowledge subcommand: {other}")),
    }
}

fn cmd_experience(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "list".into());
    let mut data_dir = default_data_dir();
    let mut status_filter = None;
    let mut limit = 20usize;
    let mut id = None;
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().cloned().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--status" => {
                if let Some(value) = iter.next() {
                    status_filter = Some(ExperienceStatus::parse(value).ok_or(format!("invalid status: {value}"))?);
                }
            }
            "--limit" => limit = next("--limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other if !other.starts_with('-') && id.is_none() => id = Some(other.to_string()),
            other => return Err(format!("unknown experience option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.knowledge();
    match sub.as_str() {
        "list" => {
            for exp in service.list_experiences(status_filter, limit).map_err(|e| e.to_string())? {
                println!("{}\t{}\tocc={}\tconf={:.2}\t{}\t{}", exp.id, exp.status.as_str(), exp.occurrences, exp.confidence, exp.title, exp.rule);
            }
            Ok(0)
        }
        "approve" => {
            let id = id.ok_or("experience approve requires an id")?;
            let changed = service.set_experience_status(&id, ExperienceStatus::Active).map_err(|e| e.to_string())?;
            println!("{}", if changed { "active" } else { "not found" });
            Ok(if changed { 0 } else { 1 })
        }
        "reject" => {
            let id = id.ok_or("experience reject requires an id")?;
            let changed = service.set_experience_status(&id, ExperienceStatus::Deprecated).map_err(|e| e.to_string())?;
            println!("{}", if changed { "deprecated" } else { "not found" });
            Ok(if changed { 0 } else { 1 })
        }
        other => Err(format!("unknown experience subcommand: {other}")),
    }
}

fn cmd_retro(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if run_id.is_none() && !other.starts_with('-') => run_id = Some(other.to_string()),
            other => return Err(format!("unknown retro option: {other}")),
        }
    }
    let run_id = run_id.ok_or("retro requires a run id")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let report: RetroReport = forge.knowledge().retro(&run_id).map_err(|e| e.to_string())?;
    if !report.candidates.is_empty() {
        eprintln!("[retro] recorded {} candidate experience(s); review with `forge experience list` then `forge experience approve <id>`", report.candidates.len());
    }
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    Ok(0)
}

fn run_evolution(forge: &Forge, run_id: &str) {
    match forge.knowledge().complete_evolution(run_id) {
        Ok(report) => eprintln!(
            "[evolve] applied={} promoted={} deprecated={} retro_candidates={}",
            report.applied.len(),
            report.promoted.len(),
            report.deprecated.len(),
            report.retro.candidates.len()
        ),
        Err(err) => eprintln!("[evolve] failed: {err}"),
    }
}

fn cmd_evolve(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if run_id.is_none() && !other.starts_with('-') => run_id = Some(other.to_string()),
            other => return Err(format!("unknown evolve option: {other}")),
        }
    }
    let run_id = run_id.ok_or("evolve requires a run id")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let report = forge.knowledge().complete_evolution(&run_id).map_err(|e| e.to_string())?;
    eprintln!(
        "[evolve] applied={} promoted={} deprecated={} retro_candidates={}",
        report.applied.len(),
        report.promoted.len(),
        report.deprecated.len(),
        report.retro.candidates.len()
    );
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    Ok(0)
}

fn cmd_audit(args: Vec<String>) -> Result<i32, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut deep = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--deep" => deep = true,
            other => return Err(format!("unknown audit option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let report: ReadinessReport = forge
        .knowledge()
        .readiness_audit(&root, Some(project.id.as_str()), deep)
        .map_err(|e| e.to_string())?;
    println!("readiness total: {}/100", report.total);
    for (key, score) in &report.scores {
        println!("  {key}: {score}");
    }
    println!("report: {}", report.report_path);
    Ok(0)
}

#[derive(Debug, Deserialize)]
struct PlanFile {
    tasks: Vec<PlanTask>,
}

fn default_isolation() -> String {
    "shared".into()
}

#[derive(Debug, Deserialize)]
struct PlanTask {
    id: String,
    objective: String,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    write_scope: Vec<String>,
    #[serde(default)]
    resources: Vec<String>,
    #[serde(default = "default_isolation")]
    isolation: String,
}

struct TeamArgs {
    workspace: PathBuf,
    runtime_dir: PathBuf,
    data_dir: PathBuf,
    plan_path: PathBuf,
    max_agents: usize,
    resources: HashMap<String, usize>,
    provider: Option<String>,
    model: Option<String>,
    read_only: bool,
    ask: bool,
    verify: Option<VerificationLevel>,
    verify_nodes: Option<VerificationLevel>,
    mission: Option<String>,
}

fn parse_team_args(raw: Vec<String>) -> Result<TeamArgs, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut runtime_dir = default_runtime_dir();
    let mut data_dir = default_data_dir();
    let mut plan_path = None;
    let mut max_agents = 2usize;
    let mut resources: HashMap<String, usize> = HashMap::from([
        ("heavy_build".into(), 1),
        ("light_tests".into(), 4),
        ("llm_sessions".into(), 4),
        ("worktrees".into(), 3),
        ("integration_tests".into(), 1),
    ]);
    let mut provider = None;
    let mut model = None;
    let mut read_only = false;
    let mut ask = false;
    let mut verify = None;
    let mut verify_nodes = None;
    let mut mission = None;
    let mut iter = raw.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--runtime-dir" => runtime_dir = PathBuf::from(next("--runtime-dir")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--plan" => plan_path = Some(PathBuf::from(next("--plan")?)),
            "--max-agents" => max_agents = next("--max-agents")?.parse().map_err(|_| "invalid --max-agents".to_string())?,
            "--resource" => {
                let value = next("--resource")?;
                let (key, cap) = value.split_once('=').ok_or("--resource expects KEY=CAP")?;
                resources.insert(key.to_string(), cap.parse().map_err(|_| "invalid resource capacity")?);
            }
            "--provider" => provider = Some(next("--provider")?),
            "--model" => model = Some(next("--model")?),
            "--read-only" => read_only = true,
            "--ask" => ask = true,
            "--mission" => mission = Some(next("--mission")?),
            "--verify-nodes" => {
                let value = next("--verify-nodes")?;
                verify_nodes = Some(VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?);
            }
            "--verify" => {
                let value = next("--verify")?;
                verify = Some(VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?);
            }
            other => return Err(format!("unknown team option: {other}")),
        }
    }
    if read_only && ask {
        return Err("--read-only and --ask are mutually exclusive".into());
    }
    Ok(TeamArgs {
        workspace,
        runtime_dir,
        data_dir,
        plan_path: plan_path.ok_or("team requires --plan FILE")?,
        max_agents: max_agents.max(1),
        resources,
        provider,
        model,
        read_only,
        ask,
        verify,
        verify_nodes,
        mission,
    })
}

fn task_kind(raw: Option<&str>) -> TaskKind {
    match raw.unwrap_or("implement").to_ascii_lowercase().as_str() {
        "explore" => TaskKind::Explore,
        "analyze" => TaskKind::Analyze,
        "specify" => TaskKind::Specify,
        "design" => TaskKind::Design,
        "implement" => TaskKind::Implement,
        "test" => TaskKind::Test,
        "verify" => TaskKind::Verify,
        "review" => TaskKind::Review,
        "integrate" => TaskKind::Integrate,
        "audit" => TaskKind::Audit,
        _ => TaskKind::Custom,
    }
}

async fn cmd_team(args: Vec<String>) -> Result<i32, String> {
    let args = parse_team_args(args)?;
    let root = args.workspace.canonicalize().map_err(|e| format!("cannot open workspace: {e}"))?;
    let plan_text = std::fs::read_to_string(&args.plan_path).map_err(|e| format!("cannot read plan: {e}"))?;
    let plan: PlanFile = serde_json::from_str(&plan_text).map_err(|e| format!("invalid plan json: {e}"))?;
    if plan.tasks.is_empty() {
        return Err("plan has no tasks".into());
    }

    let forge = Forge::open(&args.data_dir).map_err(|e| e.to_string())?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let base_revision = WorkspaceManager::head(&root).await.ok().flatten();
    let strategy = if plan.tasks.len() > 1 { ExecutionStrategy::Parallel } else { ExecutionStrategy::Planned };
    let mut run = forge
        .runs
        .create_run(&project.id, &format!("team plan: {}", args.plan_path.display()), strategy, RiskLevel::Low, base_revision)
        .map_err(|e| e.to_string())?;
    eprintln!("[team] run={} tasks={} max_agents={}", run.id, plan.tasks.len(), args.max_agents);
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;

    let mut graph = TaskGraph::new();
    for pt in &plan.tasks {
        let isolation = pt.isolation.trim().to_ascii_lowercase();
        if isolation != "shared" && isolation != "worktree" {
            return Err(format!("task {} has invalid isolation '{}' (expected shared or worktree)", pt.id, pt.isolation));
        }
        let resources = pt
            .resources
            .iter()
            .map(|key| ResourceRequirement { key: key.clone(), units: 1, access: ResourceAccess::Exclusive })
            .collect();
        let task = Task {
            id: TaskId::from(pt.id.as_str()),
            run_id: run.id.clone(),
            objective: pt.objective.clone(),
            kind: task_kind(pt.kind.as_deref()),
            status: TaskStatus::Pending,
            dependencies: pt.depends_on.iter().map(|d| TaskId::from(d.as_str())).collect(),
            profile: "worker".into(),
            skills: pt.skills.clone(),
            scope: FileScope { read: vec!["**".into()], write: pt.write_scope.clone(), exclude: vec![], protected: vec![".agent/**".into()] },
            isolation,
            risk: RiskLevel::Low,
            acceptance: vec![],
            resources,
            revision: 0,
        };
        graph.add_task(task).map_err(|e| format!("plan lint: {e}"))?;
        forge.storage.save_task(&graph.tasks[&TaskId::from(pt.id.as_str())]).map_err(|e| e.to_string())?;
    }
    let lint = graph.lint();
    for warning in &lint.warnings {
        eprintln!("[team] plan warning: {warning}");
    }
    if !lint.errors.is_empty() {
        return Err(format!("plan lint errors: {}", lint.errors.join("; ")));
    }
    if let Some(level) = args.verify_nodes {
        graph = forge_execution::expand_with_verification(graph, level);
    }

    let router = Arc::new(SessionToolRouter::new());
    let runtime = start_runtime(args.runtime_dir.clone(), router.clone()).await?;
    let policy = policy_from_flags(args.read_only, args.ask);
    let model = resolve_run_model(args.provider.as_deref(), args.model.as_deref(), &args.data_dir)?;

    let rt = runtime.clone();
    let router_c = router.clone();
    let storage = forge.storage.clone();
    let run_id = run.id.clone();
    let root_c = root.clone();
    let data_dir = args.data_dir.clone();
    let engine = forge.verification.clone();
    let project_id_c = project.id.clone();
    let summaries = Arc::new(std::sync::Mutex::new(std::collections::HashMap::<String, (String, String)>::new()));
    let skills_registry = SkillRegistry::load_dir(&default_resources_dir().join("skills")).unwrap_or_default();
    let executor: Arc<dyn forge_execution::TaskExecutor> = Arc::new(forge_execution::AsyncFnExecutor(move |task: Task| {
            let rt = rt.clone();
            let router = router_c.clone();
            let storage = storage.clone();
            let run_id = run_id.clone();
            let root = root_c.clone();
            let data_dir = data_dir.clone();
            let policy = policy.clone();
            let model = model.clone();
            let engine = engine.clone();
            let project_id_c = project_id_c.clone();
            let summaries = summaries.clone();
            let skills_registry = skills_registry.clone();
            async move {
                let task_id = task.id.to_string();
                let knowledge_storage = storage.clone();
                let started_at = std::time::Instant::now();
                let mut requests: u64 = 0;
                let mut max_input: u64 = 0;
                let mut total_input: u64 = 0;
                let mut total_output: u64 = 0;
                eprintln!(
                    "[team][{task_id}] started deps={:?} scope={:?} resources={:?}",
                    task.dependencies, task.scope.write, task.resources
                );
                if task.kind == TaskKind::Verify && task.profile == "verification" {
                    let level = task
                        .skills
                        .iter()
                        .find_map(|s| s.strip_prefix("verify:").and_then(VerificationLevel::parse))
                        .unwrap_or(VerificationLevel::L2);
                    let plan = match engine.plan(&root, level, &[]) {
                        Ok(p) => p,
                        Err(err) => { eprintln!("[team][{task_id}] verification plan error: {err}"); return TaskStatus::Failed; }
                    };
                    match engine.execute(&root, &plan, Some(project_id_c.as_str()), Some(run_id.as_str())).await {
                        Ok(res) if res.outcome == VerificationOutcome::Passed => {
                            eprintln!("[team][{task_id}] verification {} passed", level.as_str());
                            return TaskStatus::Succeeded;
                        }
                        Ok(res) => {
                            eprintln!("[team][{task_id}] verification {} {}", level.as_str(), res.outcome.as_str());
                            return TaskStatus::Failed;
                        }
                        Err(err) => { eprintln!("[team][{task_id}] verification error: {err}"); return TaskStatus::Failed; }
                    }
                }
                let worktree = if task.isolation == "worktree" {
                    if !WorkspaceManager::is_git_repo(&root).await {
                        eprintln!(
                            "[team][{task_id}] worktree isolation requested but workspace is not a git repository; using shared workspace"
                        );
                        None
                    } else {
                        let wt = WorkspaceManager::worktree_path(
                            &data_dir,
                            project_id_c.as_str(),
                            &format!("{}-{}", run_id, task_id),
                        );
                        match WorkspaceManager::prepare_worktree(&root, &wt).await {
                            Ok(()) => {
                                eprintln!("[team][{task_id}] worktree={}", wt.display());
                                Some(wt)
                            }
                            Err(err) => {
                                eprintln!("[team][{task_id}] prepare worktree failed: {err}");
                                return TaskStatus::Failed;
                            }
                        }
                    }
                } else {
                    None
                };
                let task_root = worktree.clone().unwrap_or_else(|| root.clone());
                let session_id = format!("task-{}", task_id);
                let invocation_id = format!("inv-{}", task_id);
                let gateway = match ToolGateway::new(&task_root, policy)
                    .map(|g| g.with_storage(storage, Some(run_id.clone())).with_write_scope(task.scope.write.clone()))
                {
                    Ok(g) => Arc::new(g),
                    Err(err) => {
                        eprintln!("[team][{task_id}] gateway error: {err}");
                        remove_task_worktree(&root, &worktree, &task_id).await;
                        return TaskStatus::Failed;
                    }
                };
                router.register(&session_id, gateway);
                let dependency_handoffs = {
                    let items: Vec<(String, String, String)> = summaries
                        .lock()
                        .ok()
                        .map(|map| {
                            task.dependencies
                                .iter()
                                .filter_map(|dep| {
                                    let id = dep.to_string();
                                    map.get(&id).map(|(objective, summary)| (id.clone(), objective.clone(), summary.clone()))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    forge_context::format_dependency_handoffs(&items)
                };
                let workspace_kind = if worktree.is_some() { "an isolated git worktree" } else { "the shared workspace" };
                let mut system_prompt = format!(
                    "You are Forge worker '{}'. Execute only this task in {}. Write only within: {}. Read other files freely. Report a concise summary.",
                    task_id,
                    workspace_kind,
                    if task.scope.write.is_empty() { "(no writes allowed)".into() } else { task.scope.write.join(", ") }
                );
                if let Some(handoffs) = dependency_handoffs {
                    system_prompt.push_str(&format!(
                        "\n\nUpstream task results (reference data; verify in the workspace before relying on them):\n{handoffs}"
                    ));
                }
                let mut selected_skills: Vec<_> = task
                    .skills
                    .iter()
                    .filter_map(|id| skills_registry.get(id))
                    .collect();
                if selected_skills.is_empty() {
                    selected_skills = skills_registry.select_for_phase("implement").into_iter().take(1).collect();
                }
                for skill in selected_skills {
                    let content: String = skill
                        .content
                        .chars()
                        .take(skill.max_context_tokens.saturating_mul(3))
                        .collect();
                    system_prompt.push_str(&format!(
                        "\n\nSkill {}: {}\n{}",
                        skill.id, skill.description, content
                    ));
                }
                let knowledge = forge_knowledge::KnowledgeService::new(knowledge_storage);
                if let Ok((fragment, ids)) = knowledge.context_fragment_with_ids(Some(project_id_c.as_str()), 4) {
                    if !fragment.trim().is_empty() {
                        system_prompt.push_str(&fragment);
                    }
                    if let Err(err) = knowledge.record_applied_experiences(run_id.as_str(), Some(project_id_c.as_str()), &ids) {
                        eprintln!("[team][{task_id}] failed to record applied experiences: {err}");
                    }
                }
                let session_dir = data_dir.join("sessions").join(&session_id);
                let created = rt
                    .create_session(SessionCreateParams {
                        session_id: session_id.clone(),
                        workspace_id: "workspace-local".into(),
                        cwd: task_root.to_string_lossy().into_owned(),
                        system_prompt,
                        model,
                        skills: vec![],
                        tools: TOOL_NAMES.iter().map(|s| s.to_string()).collect(),
                        persistence: Some(SessionPersistence {
                            mode: "persistent".into(),
                            directory: Some(session_dir.to_string_lossy().into_owned()),
                            restore: false,
                        }),
                    })
                    .await;
                if let Err(err) = created {
                    eprintln!("[team][{task_id}] create session failed: {err}");
                    router.unregister(&session_id);
                    remove_task_worktree(&root, &worktree, &task_id).await;
                    return TaskStatus::Failed;
                }
                let mut events = rt.subscribe();
                let prompt = format!("Task {}: {}", task.id, task.objective);
                if let Err(err) = rt.prompt(&session_id, &invocation_id, &prompt).await {
                    eprintln!("[team][{task_id}] prompt failed: {err}");
                    let _ = rt.close_session(&session_id).await;
                    router.unregister(&session_id);
                    remove_task_worktree(&root, &worktree, &task_id).await;
                    return TaskStatus::Failed;
                }
                let mut status = TaskStatus::Succeeded;
                let mut summary_all = String::new();
                let mut summary_last = String::new();
                loop {
                    let event = match events.recv().await {
                        Ok(e) => e,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            status = TaskStatus::Failed;
                            break;
                        }
                    };
                    let p = &event.params;
                    if event_field(p, "sessionId") != session_id || event_field(p, "invocationId") != invocation_id {
                        continue;
                    }
                    match event.method.as_str() {
                        "agent.textDelta" => {
                            let text = event_field(p, "text");
                            summary_all.push_str(&text);
                            summary_last.push_str(&text);
                        }
                        "agent.toolStarted" => {
                            // 只保留最后一次工具调用后的模型文字，避免把中间说明混进交接摘要
                            summary_last.clear();
                            let name = event_field(p, "name");
                            let args = p.get("arguments").cloned().unwrap_or(Value::Null).to_string();
                            let truncated: String = args.chars().take(160).collect();
                            let ellipsis = if args.chars().count() > 160 { "…" } else { "" };
                            eprintln!("[team][{task_id}] → {} {}{}", name, truncated, ellipsis);
                        }
                        "agent.usage" => {
                            if let Some(usage) = p.get("usage") {
                                let input = usage.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
                                let output = usage.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
                                requests += 1;
                                max_input = max_input.max(input);
                                total_input += input;
                                total_output += output;
                                eprintln!("[team][{task_id}] usage in={input} out={output}");
                            }
                        }
                        "agent.completed" => break,
                        "agent.failed" => {
                            eprintln!("[team][{task_id}] failed: {}", event_field(p, "error"));
                            status = TaskStatus::Failed;
                            break;
                        }
                        "agent.aborted" => {
                            status = TaskStatus::Cancelled;
                            break;
                        }
                        _ => {}
                    }
                }
                let _ = rt.close_session(&session_id).await;
                router.unregister(&session_id);
                if let Some(wt) = &worktree {
                    if status == TaskStatus::Succeeded {
                        match WorkspaceManager::merge_worktree_changes(wt, &root).await {
                            Ok(files) => eprintln!(
                                "[team][{task_id}] merged {} file(s) from worktree",
                                files.len()
                            ),
                            Err(err) => {
                                eprintln!("[team][{task_id}] merge worktree failed: {err}");
                                status = TaskStatus::Failed;
                            }
                        }
                    }
                    remove_task_worktree(&root, &worktree, &task_id).await;
                }
                let final_text = pick_worker_summary(&summary_last, &summary_all, status.as_str());
                let trimmed: String = final_text.chars().take(1200).collect();
                if let Ok(mut map) = summaries.lock() {
                    map.insert(task_id.clone(), (task.objective.clone(), trimmed.clone()));
                }
                eprintln!(
                    "[team][{task_id}] metrics elapsed_ms={} requests={} max_in={} total_in={} total_out={}",
                    started_at.elapsed().as_millis(),
                    requests,
                    max_input,
                    total_input,
                    total_output
                );
                eprintln!("[team][{task_id}] {} {}", status.as_str(), trimmed.chars().take(400).collect::<String>().replace('\n', " "));
                status
            }
    }));
    let (scheduler, actor) = forge_execution::SchedulerHandle::spawn();
    let actor_task = tokio::spawn(actor.run());
    let final_graph = scheduler
        .submit(graph, SchedulerConfig { max_concurrent: args.max_agents, resources: args.resources.clone() }, executor)
        .await
        .map_err(|e| e.to_string())?;
    scheduler.shutdown().await;
    let _ = actor_task.await;

    runtime.stop().await;
    let mut failures = 0;
    let mut remaining_tasks = Vec::new();
    for task in final_graph.tasks.values() {
        println!("{}\t{}\t{}", task.id, task.status.as_str(), task.objective);
        if task.status != TaskStatus::Succeeded {
            failures += 1;
            remaining_tasks.push(format!("{}: {} ({})", task.id, task.objective, task.status.as_str()));
        }
    }
    let mut exit_code = if failures == 0 { 0 } else { 1 };
    if failures == 0 {
        if let Some(level) = args.verify {
            let _ = forge.runs.transition(&mut run, RunStatus::Verifying);
            let passed = run_verification(&forge, &root, level, &[], project.id.as_str(), run.id.as_str(), true).await?;
            let _ = forge.runs.transition(&mut run, if passed { RunStatus::Completed } else { RunStatus::Failed });
            if !passed {
                exit_code = 1;
            }
        } else {
            let _ = forge.runs.transition(&mut run, RunStatus::Completed);
        }
    } else {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
    }
    run_evolution(&forge, run.id.as_str());
    if let Some(mission_id) = &args.mission {
        let service = forge_application::MissionService::new(forge.storage.clone());
        if let Err(err) = service.add_handoff(
            mission_id,
            Some(run.id.as_str()),
            &format!("team plan {}", args.plan_path.display()),
            &remaining_tasks.join("\n"),
            run.base_revision.as_deref().unwrap_or(""),
        ) {
            eprintln!("[team] mission handoff failed: {err}");
        }
    }
    eprintln!("[team] run {} finished with {} failure(s)", run.id, failures);
    Ok(exit_code)
}


async fn cmd_benchmark(args: Vec<String>) -> Result<i32, String> {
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
            let outcome = forge_evaluation::run_variant(Some(forge.storage.clone()), &fixture, variant).await?;
            total_ms += outcome.duration_ms;
            if outcome.success {
                passed += 1;
            } else {
                eprintln!("[benchmark][{}] attempt failed: {}", outcome.variant_id, outcome.output_tail);
                for check in &outcome.checks {
                    if !check.success {
                        eprintln!("[benchmark][{}] check {} failed: {}", outcome.variant_id, check.id, check.output_tail);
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


fn cmd_inspect(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if run_id.is_none() && !other.starts_with('-') => run_id = Some(other.to_string()),
            other => return Err(format!("unknown inspect option: {other}")),
        }
    }
    let run_id = run_id.ok_or("inspect requires a run id")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let report = forge_observability::build_run_report(&forge.storage, &run_id)?;
    println!("Run                 {}", report.run_id);
    println!("Wall Time           {} ms", report.wall_time_ms);
    println!("Span Wall           {:?}", report.by_kind_wall_ms);
    println!("Cumulative Spans    {} ms ({} spans)", report.cumulative_span_ms, report.span_count);
    println!("Tool Calls          {} ({} failed)", report.tool_calls, report.failed_tool_calls);
    println!("Files Read          {} ({} unique, {} duplicate)", report.files_read, report.unique_files_read, report.duplicate_file_reads);
    println!("Files Changed       {}", report.files_changed);
    println!("Commands            {} ({} duplicate)", report.commands_executed, report.duplicate_commands);
    println!("Edit Conflicts      {}", report.edit_conflicts);
    println!("Verification        {:?}", report.verification_outcomes);
    Ok(0)
}

async fn cmd_doctor(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut runtime_dir = default_runtime_dir();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--runtime-dir" => runtime_dir = PathBuf::from(iter.next().ok_or("missing value for --runtime-dir")?),
            other => return Err(format!("unknown doctor option: {other}")),
        }
    }
    let mut ok = true;
    match Forge::open(&data_dir) {
        Ok(forge) => match forge.storage.applied_migrations() {
            Ok(versions) => println!("ok   database: {} migrations applied", versions.len()),
            Err(err) => { ok = false; println!("fail database migrations: {err}"); }
        },
        Err(err) => { ok = false; println!("fail database: {err}"); }
    }
    match tokio::process::Command::new("node").arg("--version").output().await {
        Ok(out) if out.status.success() => println!("ok   node: {}", String::from_utf8_lossy(&out.stdout).trim()),
        _ => { ok = false; println!("fail node not available"); }
    }
    let entry = runtime_dir.join("dist/main.js");
    if entry.exists() {
        println!("ok   pi runtime: {}", entry.display());
    } else {
        ok = false;
        println!("fail pi runtime entry missing: {} (run pnpm build:runtime)", entry.display());
    }
    Ok(if ok { 0 } else { 1 })
}


fn cmd_mission(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "list".into());
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut completed = String::new();
    let mut remaining = String::new();
    let mut revision = String::new();
    let mut positional: Vec<String> = Vec::new();
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().cloned().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--run" => run_id = Some(next("--run")?),
            "--completed" => completed = next("--completed")?,
            "--remaining" => remaining = next("--remaining")?,
            "--revision" => revision = next("--revision")?,
            other if other.starts_with('-') => return Err(format!("unknown mission option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let service = forge_application::MissionService::new(forge.storage.clone());
    match sub.as_str() {
        "create" => {
            let objective = positional.join(" ");
            let mission = service.create(project.id.as_str(), &objective).map_err(|e| e.to_string())?;
            println!("{}\t{}", mission.id, mission.objective);
        }
        "list" => {
            for m in service.list(Some(project.id.as_str()), 20).map_err(|e| e.to_string())? {
                println!("{}\t{}\t{}", m.id, m.status, m.objective);
            }
        }
        "handoff" => {
            let id = positional.first().ok_or("mission handoff requires mission id")?;
            let h = service
                .add_handoff(id, run_id.as_deref(), &completed, &remaining, &revision)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&h).map_err(|e| e.to_string())?);
        }
        "resume" => {
            let id = positional.first().ok_or("mission resume requires mission id")?;
            println!("{}", service.resume_context(id).map_err(|e| e.to_string())?);
        }
        other => return Err(format!("unknown mission subcommand: {other}")),
    }
    Ok(0)
}

fn cmd_storage(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "inspect".into());
    let mut data_dir = default_data_dir();
    let mut dry_run = false;
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--dry-run" => dry_run = true,
            other => return Err(format!("unknown storage option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    match sub.as_str() {
        "inspect" => {
            let inv = forge_application::inspect_storage(&forge.storage, &data_dir).map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&inv).map_err(|e| e.to_string())?);
        }
        "gc" => {
            let report = forge_application::gc_storage(&forge.storage, &data_dir, dry_run).map_err(|e| e.to_string())?;
            println!(
                "{} orphan session dir(s) {}, {} expired evaluation run(s) {}",
                report.orphans.len(),
                if dry_run { "would be removed" } else { "removed" },
                report.expired_evaluation_runs,
                if dry_run { "would be removed" } else { "removed" }
            );
            for item in report.orphans {
                println!("  {item}");
            }
        }
        other => return Err(format!("unknown storage subcommand: {other}")),
    }
    Ok(0)
}


fn cmd_project(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "inspect".into());
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut positional: Vec<String> = Vec::new();
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(iter.next().ok_or("missing value for --workspace")?),
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown project option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    match sub.as_str() {
        "index" => {
            let report = forge_project::index_project(&root, project.id.as_str(), &forge.storage)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        }
        "inspect" => {
            let files = forge.storage.list_indexed_files(project.id.as_str()).map_err(|e| e.to_string())?;
            let components = forge.storage.list_components(project.id.as_str()).map_err(|e| e.to_string())?;
            let generation = forge.storage.index_generation(project.id.as_str()).map_err(|e| e.to_string())?;
            println!("indexed files: {}", files.len());
            println!("generation: {generation}");
            for c in components {
                println!("component {} root={} language={:?} manifest={:?}", c.name, c.root, c.language, c.manifest);
            }
        }
        "symbols" => {
            let query = positional.join(" ");
            if query.is_empty() {
                return Err("project symbols requires a query".into());
            }
            let symbols = forge.storage.search_symbols(project.id.as_str(), &query, 50).map_err(|e| e.to_string())?;
            for sym in symbols {
                println!("{}\t{}:{}\t{}", sym.kind, sym.path, sym.line, sym.name);
            }
        }
        other => return Err(format!("unknown project subcommand: {other}")),
    }
    Ok(0)
}


fn cmd_providers(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    if sub != "list" {
        return Err(format!("unknown providers subcommand: {sub}"));
    }
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(iter.next().ok_or("missing value for --workspace")?),
            other => return Err(format!("unknown providers option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let registry = forge_provider_sdk::ProviderRegistry::load_for_project(&root);
    for (kind, id) in registry.list() {
        let disabled = if registry.disabled.iter().any(|d| d == id) { " (disabled)" } else { "" };
        println!("{kind}\t{id}{disabled}");
    }
    let discovery = registry.discover(&root);
    for target in discovery.iter().flat_map(|d| d.test_targets.iter()) {
        println!("target\t{}\t{}\t{}\t{}", target.id, target.program, target.args.join(" "), target.cwd);
    }
    Ok(0)
}

async fn cmd_serve(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut listen = "127.0.0.1:7878".to_string();
    let mut token = std::env::var("FORGE_HOST_TOKEN").ok();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--listen" => listen = next("--listen")?,
            "--token" => token = Some(next("--token")?),
            other => return Err(format!("unknown serve option: {other}")),
        }
    }
    let token = token.ok_or("forge serve requires --token or FORGE_HOST_TOKEN")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::bind(&listen).await.map_err(|e| format!("bind {listen}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    eprintln!("[forge-host] listening on http://{addr} (bearer token required)");
    let server = forge_host::HostServer::new(&forge, token);
    server.serve(listener).await;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_data_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("forge-cli-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolves_remembered_model_and_honors_explicit_override() {
        let dir = temp_data_dir("model");
        std::fs::write(
            dir.join("ui-settings.json"),
            r#"{"model":"magpie::mistral/deepseek-v4-1-flash-1017"}"#,
        )
        .unwrap();
        assert_eq!(
            remembered_model(&dir),
            Some(("magpie".into(), "mistral/deepseek-v4-1-flash-1017".into()))
        );
        let remembered = resolve_run_model(None, None, &dir).unwrap().unwrap();
        assert_eq!(remembered.provider, "magpie");
        assert_eq!(remembered.id, "mistral/deepseek-v4-1-flash-1017");

        let explicit = resolve_run_model(Some("magpie"), Some("mistral/mistral-5-flash"), &dir)
            .unwrap()
            .unwrap();
        assert_eq!(explicit.id, "mistral/mistral-5-flash");
        assert!(resolve_run_model(Some("magpie"), None, &dir).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ignores_missing_auto_or_malformed_remembered_model() {
        let dir = temp_data_dir("model-none");
        assert_eq!(remembered_model(&dir), None);
        std::fs::write(dir.join("ui-settings.json"), r#"{"model":"auto"}"#).unwrap();
        assert_eq!(remembered_model(&dir), None);
        std::fs::write(dir.join("ui-settings.json"), r#"{"model":"magpie-without-separator"}"#).unwrap();
        assert_eq!(remembered_model(&dir), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prefers_final_worker_turn_for_handoff_summary() {
        assert_eq!(pick_worker_summary(" final summary \n", "draft\nfinal summary", "completed"), "final summary");
        assert_eq!(pick_worker_summary("   ", "all text", "completed"), "all text");
        assert_eq!(pick_worker_summary("", "  ", "failed"), "failed");
    }
}
