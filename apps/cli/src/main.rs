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
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

mod actions_cli;
mod agent_cli;
mod codegraph_cli;
mod conversation_cli;
mod evolution_cli;
mod fabric_cli;
mod foundation_cli;
mod lab_cli;
mod team_cli;

const USAGE: &str = "usage:
  forge [run] [options] <prompt>      run the coding agent
  forge agent list|create|inspect|update|duplicate|activate|archive|revisions|run ...
  forge conversation create|list|show|send ...
  forge attachment import <path>
  forge team list|create|inspect|instantiate|temporary|instances|add-member|remove-member|replace-member|save-template|recommend ...
  forge codegraph context|impact|search|index ...
  forge fabric capture|snapshots|show|diff|read|verify|staging-clean|gc ...
  forge manifest show <run-id>|list
  forge observations collect <run-id>|analyze <run-id>|list
  forge evaluate fixture <fixture-dir> --workspace DIR | prepare <fixture-dir> <dir> | compare <samples.json> ...
  forge evolution scan|opportunities|proposal|propose-agent|propose-team|proposals|experiment|experiments|promote|rollback|active|promotions ...
  forge actions plan --workspace DIR | impact --workspace DIR --changed a,b
  forge lab candidate create|write|materialize|build|show | bundle create | promote | rollback | active | harness ...
  forge team --plan plan.json [options]
  forge verify [options]
  forge runs [--workspace DIR] [--limit N]
  forge snapshot [--workspace DIR] --json
  forge knowledge add|list ...
  forge experience list|approve|reject ...
  forge retro <run-id>
  forge evolve <run-id>       # complete self-evolution cycle: retro + feedback + promotion
  forge audit [--workspace DIR] [--deep]
  forge skills list | forge skills evaluate <observations.json>
  forge recover [--data-dir DIR] [--mark-paused] [--workspace DIR]
  forge benchmark --fixture DIR [--variant ID] [--data-dir DIR]
  forge inspect <run-id> [--data-dir DIR]    # metrics/span report
  forge run profile|critical-path|waste|tools|timeline <run-id> [--data-dir DIR] [--json]
  forge run compare <baseline-run> <candidate-run> [--data-dir DIR] [--json]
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
  --agent ID             use a registered agent's instructions, model policy, skills and tools
  --conversation ID      attach the run to a persisted conversation (history, images, new messages)
  --system-prompt TEXT   override system prompt

team options:
  --plan FILE            JSON plan: {tasks:[{id,objective,depends_on,write_scope,resources,kind,isolation:shared|worktree,agent:<id>}]}
  --team TEAM_ID         instantiate this team template and assign tasks to its member agents
  --team-instance ID     reuse an existing team instance (mutually exclusive with --team)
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
    agent: Option<String>,
    conversation: Option<String>,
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

fn completed_without_edits(task: &Task, edit_calls: u32) -> bool {
    task.kind == TaskKind::Implement && !task.scope.write.is_empty() && edit_calls == 0
}

fn apply_submitted_status(status: TaskStatus, submitted: Option<&str>) -> TaskStatus {
    if status != TaskStatus::Succeeded {
        return status;
    }
    match submitted {
        Some("blocked") => TaskStatus::Blocked,
        Some("failed") => TaskStatus::Failed,
        _ => status,
    }
}

struct ExecutionEnvironment {
    config: forge_environment::ProjectConfig,
    references: Option<forge_environment::ReferenceRegistry>,
    supervisor: forge_environment::ProcessSupervisor,
    resources: Arc<forge_environment::ResourceCoordinator>,
}

/// Preflight the workspace and assemble deterministic execution services. Any
/// required reference or invalid declared command fails before a run is created.
fn prepare_execution_environment(root: &Path, data_dir: &Path) -> Result<ExecutionEnvironment, String> {
    let report = forge_environment::preflight(root);
    for warning in &report.warnings {
        eprintln!("[forge] preflight warning: {warning}");
    }
    if !report.ok {
        return Err(format!("preflight failed: {}", report.errors.join("; ")));
    }
    let config = forge_environment::load_config(root)?;
    let references = if config.references.is_empty() {
        None
    } else {
        Some(forge_environment::ReferenceRegistry::from_config(root, &config)?)
    };
    let supervisor = forge_environment::ProcessSupervisor::new(Some(data_dir.to_path_buf()));
    let reconciled = supervisor.reconcile();
    if reconciled.checked > 0 {
        eprintln!(
            "[forge] process reconcile: checked={} terminated={} exited={} unknown={}",
            reconciled.checked, reconciled.terminated, reconciled.exited, reconciled.unknown
        );
        for entry in &reconciled.entries {
            eprintln!("[forge]   {} pid={} {} ({})", entry.action, entry.pid, entry.id, entry.detail);
        }
    }
    let resources = Arc::new(forge_environment::ResourceCoordinator::from_config(root.to_path_buf(), &config));
    Ok(ExecutionEnvironment { config, references, supervisor, resources })
}

fn resolve_run_model(
    provider: Option<&str>,
    model: Option<&str>,
    data_dir: &Path,
) -> Result<Option<forge_protocol::runtime::ModelRef>, String> {
    resolve_run_model_with_agent(provider, model, data_dir, None)
}

/// Explicit CLI `--provider/--model` wins; otherwise an agent revision's explicit
/// model binding (when present) wins over the remembered UI model.
fn resolve_run_model_with_agent(
    provider: Option<&str>,
    model: Option<&str>,
    data_dir: &Path,
    agent_model: Option<(&str, &str)>,
) -> Result<Option<forge_protocol::runtime::ModelRef>, String> {
    match (provider, model) {
        (Some(p), Some(m)) => Ok(model_ref(p, m)),
        (Some(_), None) | (None, Some(_)) => Err("--provider and --model must be given together".into()),
        (None, None) => {
            if let Some((p, m)) = agent_model {
                if let Some(resolved) = model_ref(p, m) {
                    return Ok(Some(resolved));
                }
            }
            Ok(remembered_model(data_dir).and_then(|(p, m)| model_ref(&p, &m)))
        }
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
    let mut agent = None;
    let mut conversation = None;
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
            "--agent" => agent = Some(next("--agent")?),
            "--conversation" => conversation = Some(next("--conversation")?),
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
        agent,
        conversation,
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
        Some("agent") => agent_cli::cmd_agent(args[1..].to_vec()).await,
        Some("conversation") | Some("conv") => conversation_cli::cmd_conversation(args[1..].to_vec()),
        Some("attachment") | Some("attachments") => conversation_cli::cmd_attachment(args[1..].to_vec()),
        Some("codegraph") => codegraph_cli::cmd_codegraph(args[1..].to_vec()),
        Some("fabric") => fabric_cli::cmd_fabric(args[1..].to_vec()),
        Some("manifest") => foundation_cli::cmd_manifest(args[1..].to_vec()),
        Some("observations") => foundation_cli::cmd_observations(args[1..].to_vec()),
        Some("evaluate") => foundation_cli::cmd_evaluate(args[1..].to_vec()).await,
        Some("evolution") => evolution_cli::cmd_evolution(args[1..].to_vec()),
        Some("actions") => actions_cli::cmd_actions(args[1..].to_vec()),
        Some("lab") => lab_cli::cmd_lab(args[1..].to_vec()).await,
        Some("team") => {
            let rest = args[1..].to_vec();
            if team_cli::is_builder_invocation(&rest) {
                team_cli::cmd_team_builder(rest)
            } else {
                cmd_team(rest).await
            }
        }
        Some("run") => {
            let rest = args[1..].to_vec();
            if is_run_analytics_invocation(&rest) {
                cmd_run_analytics(rest)
            } else {
                cmd_run(rest).await
            }
        }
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
    skill_filter: Option<&[String]>,
) -> Result<String, String> {
    let registry = SkillRegistry::load_dir(&default_resources_dir().join("skills")).unwrap_or_default();
    let mut items = vec![ContextItem::new("base-instructions", "instruction", base, 100, 1.0, true).with_confidence(1.0)];
    let (selected_skills, skill_limit): (Vec<&forge_context::Skill>, usize) = match skill_filter {
        Some(ids) if !ids.is_empty() => (
            ids.iter().filter_map(|id| registry.get(id)).collect(),
            4,
        ),
        _ => (registry.select_for_phase(objective_phase), 2),
    };
    for skill in selected_skills.into_iter().take(skill_limit) {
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
    if sub == "evaluate" {
        let path = args.get(1).ok_or("skills evaluate requires a JSON file of variant observations")?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let observations: Vec<forge_intelligence::VariantObservation> =
            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        let scores = forge_intelligence::evaluate_variants(&observations);
        println!("{}", serde_json::to_string_pretty(&scores).map_err(|e| e.to_string())?);
        return Ok(0);
    }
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
    let process_report = forge_environment::ProcessSupervisor::new(Some(data_dir.clone())).reconcile();
    if process_report.checked > 0 {
        println!(
            "processes: checked={} terminated={} exited={} unknown={}",
            process_report.checked, process_report.terminated, process_report.exited, process_report.unknown
        );
        for entry in &process_report.entries {
            println!("  {} pid={} {} ({})", entry.action, entry.pid, entry.id, entry.detail);
        }
    }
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
    let agent_registry = forge.agents();
    let agent_revision = match &args.agent {
        Some(id) => {
            let def = agent_registry.get(id).map_err(|e| e.to_string())?;
            if def.status == AgentDefinitionStatus::Archived {
                return Err(format!("agent is archived: {}", def.id));
            }
            let rev = agent_registry
                .revision(def.id.as_str(), def.active_revision)
                .map_err(|e| e.to_string())?;
            eprintln!("[forge] agent={} rev={} ({})", def.id, rev.revision, rev.identity.name);
            Some(rev)
        }
        None => None,
    };
    let conversation_service = forge.conversations();
    let conversation_id = match &args.conversation {
        Some(id) => {
            let conv = conversation_service
                .get_conversation(id)
                .map_err(|e| e.to_string())?;
            eprintln!("[forge] conversation={} title={:?}", conv.id, conv.title);
            Some(conv.id.to_string())
        }
        None => None,
    };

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
    let environment = prepare_execution_environment(&project_root, &args.data_dir)?;
    let base_revision = WorkspaceManager::head(&project_root).await.ok().flatten();
    let object_store = forge_artifacts::ObjectStore::new(&args.data_dir, forge.storage.clone());
    let start_snapshot = match object_store.capture_snapshot(
        &project.id,
        &project_root,
        &forge_artifacts::CaptureOptions::default(),
    ) {
        Ok(snapshot) => {
            eprintln!(
                "[forge] snapshot start={} files={} source={}",
                snapshot.id,
                snapshot.metadata.get("file_count").and_then(|v| v.as_u64()).unwrap_or(0),
                snapshot.source.as_str()
            );
            Some(snapshot)
        }
        Err(err) => {
            eprintln!("[forge] snapshot capture unavailable: {err}");
            None
        }
    };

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
    if let Some(cid) = &conversation_id {
        if let Err(err) = conversation_service.link_run(cid, &run.id) {
            eprintln!("[forge] failed to link run to conversation: {err}");
        }
    }

    let mut workspace_root = project_root.clone();
    if args.worktree {
        if base_revision.is_none() {
            return Err("--worktree requires a git repository with at least one commit".into());
        }
        let dest = WorkspaceManager::worktree_path(&args.data_dir, project.id.as_str(), run.id.as_str());
        WorkspaceManager::create_worktree(&project_root, &dest).await.map_err(|e| e.to_string())?;
        let linked = forge_environment::link_references(&project_root, &dest, &environment.config)?;
        if !linked.is_empty() {
            eprintln!("[forge] linked references into worktree: {}", linked.join(", "));
        }
        eprintln!("[forge] worktree={} (kept after run)", dest.display());
        workspace_root = dest.canonicalize().map_err(|e| e.to_string())?;
    }

    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;

    let gateway = Arc::new(
        ToolGateway::new(&workspace_root, policy_from_flags(args.read_only, args.ask))
            .map_err(|e| e.to_string())?
            .with_storage(forge.storage.clone(), Some(run.id.clone()))
            .with_environment(
                environment.config,
                environment.references,
                environment.supervisor,
                Some(environment.resources),
            ),
    );
    let (runtime, pi_sdk_version) = start_runtime(args.runtime_dir.clone(), Arc::new(SharedGateway(gateway))).await?;

    let session_id = args
        .resume
        .clone()
        .unwrap_or_else(|| format!("session-{}", run.id));
    let invocation_id = format!("invocation-{}", run.id);
    let agent_model = agent_revision.as_ref().and_then(|rev| match (&rev.model_policy.provider, &rev.model_policy.model) {
        (Some(p), Some(m)) => Some((p.as_str(), m.as_str())),
        _ => None,
    });
    let model = resolve_run_model_with_agent(
        args.provider.as_deref(),
        args.model.as_deref(),
        &args.data_dir,
        agent_model,
    )?;
    let conversation_context = match &conversation_id {
        Some(cid) => conversation_service.context_text(cid, 6000).unwrap_or_else(|err| {
            eprintln!("[forge] conversation context unavailable: {err}");
            String::new()
        }),
        None => String::new(),
    };
    let mut base_prompt = match &args.mission {
        Some(mission_id) => match forge_application::MissionService::new(forge.storage.clone()).resume_context(mission_id) {
            Ok(ctx) => format!("{ctx}\n\n{}", args.system_prompt),
            Err(err) => { eprintln!("[forge] mission context unavailable: {err}"); args.system_prompt.clone() }
        },
        None => args.system_prompt.clone(),
    };
    if let Some(rev) = &agent_revision {
        if !rev.instructions.trim().is_empty() {
            base_prompt = format!("{}\n\n{}", rev.instructions.trim(), base_prompt);
        }
    }
    if !conversation_context.is_empty() {
        base_prompt = format!("Conversation history (oldest to newest):\n{conversation_context}\n\n{base_prompt}");
    }
    let agent_skills = agent_revision
        .as_ref()
        .map(|r| r.skills.all())
        .filter(|v| !v.is_empty());
    let session_tools: Vec<String> = match &agent_revision {
        Some(rev) => {
            let resolution = forge_application::resolve_agent_tools(rev, TOOL_NAMES);
            for warning in &resolution.warnings {
                eprintln!("[forge] agent tool warning: {warning}");
            }
            resolution.tools
        }
        None => TOOL_NAMES.iter().map(|s| s.to_string()).collect(),
    };
    let session_skills = agent_skills.clone().unwrap_or_default();
    let assembled_system_prompt = build_context(
        "implement",
        &base_prompt,
        &forge,
        project.id.as_str(),
        &project_root,
        Some(run.id.as_str()),
        agent_skills.as_deref(),
    )
    .unwrap_or_else(|err| {
        eprintln!("[forge] context assembly failed, using base prompt: {err}");
        base_prompt.clone()
    });
    let session_dir = args.data_dir.join("sessions").join(&session_id);
    let manifest_skills = session_skills.clone();
    let manifest_tools = session_tools.clone();
    let created = runtime
        .create_session(SessionCreateParams {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: workspace_root.to_string_lossy().into_owned(),
            system_prompt: assembled_system_prompt,
            model: model.clone(),
            skills: session_skills,
            tools: session_tools,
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
    let agent_refs: Vec<AgentRevisionRef> = agent_revision
        .iter()
        .map(|rev| AgentRevisionRef {
            agent_id: rev.agent_id.clone(),
            revision: rev.revision,
            content_hash: rev.content_hash.clone(),
        })
        .collect();
    let manifest_policy = json!({
        "read_only": args.read_only,
        "ask": args.ask,
        "worktree": args.worktree,
        "verify": args.verify.map(|v| v.as_str()),
        "resume": args.resume.is_some(),
    });
    if let Err(err) = record_execution_manifest(
        &forge,
        &run.id,
        agent_refs,
        created.model.as_ref().or(model.as_ref()),
        &manifest_skills,
        &manifest_tools,
        &project.id,
        &project_root,
        &workspace_root,
        &args.runtime_dir,
        start_snapshot.as_ref(),
        manifest_policy,
        Some(pi_sdk_version.as_str()),
        None,
        Vec::new(),
    ) {
        eprintln!("[forge] execution manifest unavailable: {err}");
    }

    install_ctrl_c(&runtime, &session_id);

    let mut prompt_images: Vec<forge_protocol::runtime::PromptImage> = Vec::new();
    if let Some(cid) = &conversation_id {
        if let Err(err) = conversation_service.send_message(cid, SenderKind::User, None, &args.prompt, &[], None) {
            eprintln!("[forge] failed to record user message: {err}");
        }
        match conversation_service.recent_image_attachments(cid, 4) {
            Ok(images) => {
                for att in images {
                    match conversation_service.attachment_bytes(&att) {
                        Ok(bytes) => prompt_images.push(forge_protocol::runtime::PromptImage {
                            data: forge_application::base64_encode(&bytes),
                            mime_type: att.media_type.clone(),
                        }),
                        Err(err) => eprintln!("[forge] image {} unavailable: {err}", att.display_name),
                    }
                }
            }
            Err(err) => eprintln!("[forge] failed to load conversation images: {err}"),
        }
        if !prompt_images.is_empty() {
            eprintln!("[forge] attached {} image(s) from conversation", prompt_images.len());
        }
    }

    let mut events = runtime.subscribe();
    let accepted = runtime
        .prompt_with_images(&session_id, &invocation_id, &args.prompt, prompt_images)
        .await
        .map_err(|e| e.to_string())?;
    if !accepted.accepted {
        return Err("runtime rejected prompt".into());
    }

    let mut agent_failed = false;
    let mut cancelled = false;
    let mut assistant_text = String::new();
    let mut failure_message: Option<String> = None;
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
                let text = event_field(params, "text");
                print!("{text}");
                assistant_text.push_str(text);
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
                    let cache_read = usage.get("cacheRead").and_then(|v| v.as_u64()).unwrap_or(0);
                    let latency = params.pointer("/timing/totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
                    eprintln!(
                        "[forge] usage in={} out={} cache_read={} latency_ms={}",
                        usage.get("input").and_then(|v| v.as_u64()).unwrap_or(0),
                        usage.get("output").and_then(|v| v.as_u64()).unwrap_or(0),
                        cache_read,
                        latency
                    );
                }
                record_model_usage(&forge.storage, run.id.as_str(), None, params);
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
                let err = event_field(params, "error").to_string();
                eprintln!("\n[forge] failed: {err}");
                failure_message = Some(err);
                agent_failed = true;
                break;
            }
            _ => {}
        }
    }

    let _ = runtime.close_session(&session_id).await;
    runtime.stop().await;

    if let Some(cid) = &conversation_id {
        let (status, text) = if agent_failed {
            (
                "failed",
                if assistant_text.trim().is_empty() {
                    failure_message.unwrap_or_else(|| "agent failed".into())
                } else {
                    assistant_text.clone()
                },
            )
        } else if cancelled {
            (
                "cancelled",
                if assistant_text.trim().is_empty() {
                    "[cancelled]".into()
                } else {
                    assistant_text.clone()
                },
            )
        } else {
            (
                "complete",
                if assistant_text.trim().is_empty() {
                    "(no output)".into()
                } else {
                    assistant_text.clone()
                },
            )
        };
        let sender_id = agent_revision.as_ref().map(|rev| rev.agent_id.to_string());
        if let Err(err) = conversation_service.append_message(
            cid,
            SenderKind::Agent,
            sender_id.as_deref(),
            vec![ContentPart::Text { text }],
            None,
            status,
        ) {
            eprintln!("[forge] failed to record assistant message: {err}");
        }
    }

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
    let _ = capture_run_change_set(
        &forge.storage,
        &object_store,
        &project,
        run.id.as_str(),
        start_snapshot.as_ref(),
        &workspace_root,
    )
    .await;
    run_evolution(&forge, run.id.as_str());
    collect_run_observations(&forge, run.id.as_str());
    eprintln!("[forge] run {} finished with status {}", run.id, run.status.as_str());
    Ok(exit_code)
}

#[allow(clippy::too_many_arguments)]
fn record_execution_manifest(
    forge: &Forge,
    run_id: &RunId,
    agent_refs: Vec<AgentRevisionRef>,
    model: Option<&forge_protocol::runtime::ModelRef>,
    skill_ids: &[String],
    tools: &[String],
    project_id: &ProjectId,
    project_root: &Path,
    workspace_root: &Path,
    runtime_dir: &Path,
    snapshot: Option<&ProjectSnapshot>,
    policy: Value,
    pi_sdk_version: Option<&str>,
    context_manifest: Option<String>,
    mut unavailable: Vec<String>,
) -> Result<ExecutionManifest, String> {
    let mut manifest = ExecutionManifest::new(run_id.clone(), env!("CARGO_PKG_VERSION"));
    manifest.agent = agent_refs.first().cloned();
    manifest.agents = agent_refs;
    manifest.model = model.map(|m| ModelIdentity {
        provider: m.provider.clone(),
        id: m.id.clone(),
    });
    let skill_registry = SkillRegistry::load_dir(&default_resources_dir().join("skills")).unwrap_or_default();
    for id in skill_ids {
        match skill_registry.get(id) {
            Some(skill) => manifest.skills.push(SkillRevisionRef {
                skill_id: skill.id.clone(),
                version: skill.version.clone(),
            }),
            None => unavailable.push(format!("skill '{id}' not found in resources; version unavailable")),
        }
    }
    if let Ok(items) = forge.knowledge().list_knowledge(Some(project_id.as_str()), 8) {
        for item in items {
            manifest.knowledge.push(KnowledgeRevisionRef { knowledge_id: item.id, revision: 0 });
        }
        if !manifest.knowledge.is_empty() {
            unavailable.push("knowledge revisions are not versioned yet; ids recorded with revision 0".into());
        }
    } else {
        unavailable.push("knowledge context unavailable".into());
    }
    for tool in tools {
        manifest.tools.push(ToolRevisionRef {
            name: tool.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        });
    }
    let providers = forge_provider_sdk::ProviderRegistry::load_for_project(project_root);
    for (kind, id) in providers.list() {
        manifest.providers.push(ProviderRevision {
            provider_id: id.to_string(),
            kind: kind.to_string(),
            version: "builtin".into(),
        });
    }
    manifest.project_snapshot = snapshot.map(|s| s.id.clone());
    if snapshot.is_none() {
        unavailable.push("project snapshot could not be captured".into());
    }
    manifest.policy_fingerprint = forge_application::policy_fingerprint(&policy);
    manifest.pi_sdk_version = pi_sdk_version.map(|s| s.to_string());
    if manifest.pi_sdk_version.is_none() {
        unavailable.push("pi sdk version unavailable".into());
    }
    manifest.context_manifest = context_manifest;
    if manifest.context_manifest.is_none() {
        unavailable.push("context manifest artifact is not persisted per invocation".into());
    }
    manifest.environment = json!({
        "project_root": project_root.to_string_lossy(),
        "workspace_root": workspace_root.to_string_lossy(),
        "runtime_dir": runtime_dir.to_string_lossy(),
        "policy": policy,
    });
    manifest.unavailable = unavailable;
    let stored = forge.manifests().record(manifest).map_err(|e| e.to_string())?;
    eprintln!(
        "[forge] manifest run={} fingerprint={} snapshot={}",
        stored.run_id,
        stored.fingerprint,
        stored.project_snapshot.as_ref().map(|s| s.as_str()).unwrap_or("-")
    );
    Ok(stored)
}

async fn capture_run_change_set(
    storage: &Arc<forge_store::Storage>,
    object_store: &forge_artifacts::ObjectStore,
    project: &Project,
    run_id: &str,
    start_snapshot: Option<&ProjectSnapshot>,
    end_root: &Path,
) -> Option<SnapshotDiff> {
    let start = start_snapshot?;
    let end = match object_store.capture_snapshot(
        &project.id,
        end_root,
        &forge_artifacts::CaptureOptions {
            mode: SnapshotCaptureMode::Incremental,
            include_ignored: false,
            parent: Some(start.id.clone()),
        },
    ) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            eprintln!("[forge] final snapshot unavailable: {err}");
            return None;
        }
    };
    let diff = match object_store.diff_snapshots(start.id.as_str(), end.id.as_str()) {
        Ok(diff) => diff,
        Err(err) => {
            eprintln!("[forge] snapshot diff unavailable: {err}");
            return None;
        }
    };
    let payload = json!({
        "start_snapshot": start.id,
        "end_snapshot": end.id,
        "fingerprint": diff.fingerprint,
        "changes": diff.changes,
    });
    if let Err(err) = storage.append_event(forge_store::NewEvent {
        project_id: Some(project.id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "run.change_set".into(),
        payload_json: payload.to_string(),
    }) {
        eprintln!("[forge] failed to record change set event: {err}");
    }
    let created = diff.changes.iter().filter(|c| c.kind == SnapshotChangeKind::Created).count();
    let modified = diff.changes.iter().filter(|c| c.kind == SnapshotChangeKind::Modified).count();
    let deleted = diff.changes.iter().filter(|c| c.kind == SnapshotChangeKind::Deleted).count();
    eprintln!(
        "[forge] change_set start={} end={} files={} created={} modified={} deleted={} fingerprint={}",
        start.id,
        end.id,
        diff.changes.len(),
        created,
        modified,
        deleted,
        diff.fingerprint
    );
    Some(diff)
}

fn collect_run_observations(forge: &Forge, run_id: &str) {
    match forge.observations().collect_run(run_id) {
        Ok(list) => {
            if !list.is_empty() {
                eprintln!("[forge] observations run={run_id} count={}", list.len());
            }
        }
        Err(err) => eprintln!("[forge] observation collection unavailable: {err}"),
    }
}

async fn start_runtime(runtime_dir: PathBuf, handler: Arc<dyn ToolHandler>) -> Result<(Arc<PiRuntime>, String), String> {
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
    Ok((runtime, info.sdk_version))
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
    if result.outcome != VerificationOutcome::Passed {
        if let Some(feedback) = &result.feedback {
            println!("{}", feedback.format_for_prompt());
        }
    }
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
        "effectiveness" => {
            let rows = service.knowledge_effectiveness(Some(project.id.as_str()), limit).map_err(|e| e.to_string())?;
            for row in rows {
                println!("{}\t{}\tapplied={}\tocc={}\tconf={:.2}\t{}", row.id, row.status, row.applied_count, row.occurrences, row.confidence, row.title);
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
    #[serde(default)]
    contracts: Vec<forge_intelligence::PlanContract>,
}

fn default_isolation() -> String {
    "shared".into()
}

#[derive(Debug, Clone, Deserialize)]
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
    #[serde(default)]
    consumes: Vec<String>,
    #[serde(default)]
    affinity: Option<String>,
    #[serde(default)]
    acceptance: Vec<String>,
    #[serde(default)]
    agent: Option<String>,
}

fn plan_performance_lint(graph: &TaskGraph, plan: &PlanFile) -> Vec<String> {
    let mut warnings = Vec::new();
    let depth = graph.critical_path_len();
    if depth > 5 {
        warnings.push(format!(
            "plan critical path depth is {depth} (>5); flatten dependencies or split independent work to shorten wall time"
        ));
    }
    if graph.tasks.len() > 12 {
        warnings.push(format!(
            "plan has {} tasks; consider merging small tasks to reduce model requests",
            graph.tasks.len()
        ));
    }
    for task in graph.tasks.values() {
        if task.kind == TaskKind::Implement && task.scope.write.is_empty() {
            warnings.push(format!("task {} is an implement task without a write scope", task.id));
        }
    }
    let _ = plan;
    warnings
}

fn record_model_usage(storage: &Arc<forge_store::Storage>, run_id: &str, task_id: Option<&str>, params: &Value) {
    let Some(timing) = params.get("timing") else { return };
    let total_ms = timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
    let started_at_ms = timing
        .get("startedAt")
        .and_then(|v| v.as_u64())
        .or_else(|| timing.get("startedAt").and_then(|v| v.as_i64()).map(|v| v.max(0) as u64))
        .unwrap_or_else(|| (now_millis() as u64).saturating_sub(total_ms));
    let mut attrs = timing.clone();
    attrs["sessionId"] = json!(event_field_value(params, "sessionId"));
    attrs["invocationId"] = json!(event_field_value(params, "invocationId"));
    if let Some(usage) = params.get("usage") {
        attrs["usage"] = usage.clone();
    }
    forge_observability::record_model_span(storage, run_id, task_id, started_at_ms, total_ms, attrs);
}

fn event_field_value<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn looks_like_uuid(value: &str) -> bool {
    if value.len() != 36 {
        return false;
    }
    value.chars().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => c == '-',
        _ => c.is_ascii_hexdigit(),
    })
}

/// `forge run profile ...` can also be a normal prompt ("profile the database
/// queries"). Only treat it as the analytics subcommand when the arguments after the
/// subcommand are the expected run-id UUID(s) plus known flags.
fn is_run_analytics_invocation(rest: &[String]) -> bool {
    let Some(sub) = rest.first().map(|s| s.as_str()) else { return false };
    let required = match sub {
        "profile" | "critical-path" | "waste" | "tools" | "timeline" => 1,
        "compare" => 2,
        _ => return false,
    };
    let mut iter = rest[1..].iter();
    let mut ids = 0usize;
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                if iter.next().is_none() {
                    return false;
                }
            }
            "--json" => {}
            other if looks_like_uuid(other) => ids += 1,
            _ => return false,
        }
    }
    ids == required
}

fn model_tier_for_kind(kind: &str) -> forge_intelligence::ModelTier {
    forge_intelligence::ModelRouter::tier_for_kind(kind)
}

fn build_model_router(
    config: &forge_environment::ProjectConfig,
    default_model: Option<&forge_protocol::runtime::ModelRef>,
    data_dir: &Path,
) -> forge_intelligence::ModelRouter {
    let mut router = forge_intelligence::ModelRouter::load(&data_dir.join("model-stats.json"));
    let mut candidates: Vec<forge_intelligence::ModelCandidate> = config
        .models
        .iter()
        .filter_map(|m| {
            Some(forge_intelligence::ModelCandidate {
                tier: forge_intelligence::ModelTier::parse(&m.tier)?,
                provider: m.provider.clone(),
                id: m.model.clone(),
            })
        })
        .collect();
    if candidates.is_empty() {
        if let Some(model) = default_model {
            candidates.push(forge_intelligence::ModelCandidate {
                tier: forge_intelligence::ModelTier::Standard,
                provider: model.provider.clone(),
                id: model.id.clone(),
            });
        }
    }
    router.candidates = candidates;
    router
}

fn record_model_observation(router: &Arc<std::sync::Mutex<forge_intelligence::ModelRouter>>, candidate: Option<&forge_intelligence::ModelCandidate>, params: &Value) {
    let Some(candidate) = candidate else { return };
    let Some(timing) = params.get("timing") else { return };
    let stop_reason = timing.get("stopReason").and_then(|v| v.as_str()).unwrap_or("");
    let observation = forge_intelligence::ModelObservation {
        success: !matches!(stop_reason, "error" | "aborted"),
        latency_ms: timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0),
        input_tokens: timing.get("inputTokens").and_then(|v| v.as_u64()).unwrap_or(0),
        output_tokens: timing.get("outputTokens").and_then(|v| v.as_u64()).unwrap_or(0),
        cache_read_tokens: timing.get("cacheReadTokens").and_then(|v| v.as_u64()).unwrap_or(0),
        cache_write_tokens: timing.get("cacheWriteTokens").and_then(|v| v.as_u64()).unwrap_or(0),
        retry: stop_reason == "error",
        error: timing.get("stopReason").and_then(|v| v.as_str()).map(|s| s.to_string()),
    };
    if let Ok(mut guard) = router.lock() {
        guard.record(candidate, &observation);
    }
}

fn progress_policy(config: &forge_environment::ProgressConfig) -> forge_intelligence::ProgressPolicy {
    forge_intelligence::ProgressPolicy {
        max_identical_probes: config.max_identical_probes,
        max_repeated_failures: config.max_repeated_failures,
        warn_requests_without_edit: config.warn_requests_without_edit,
        intervene_requests_without_edit: config.intervene_requests_without_edit,
    }
}

fn worker_pool_policy(config: &forge_environment::ExecutionConfig) -> forge_intelligence::ReusePolicy {
    let env_enabled = std::env::var("FORGE_REUSE_WORKERS")
        .map(|v| !matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "off"))
        .ok();
    let mut policy = forge_intelligence::ReusePolicy::default();
    policy.enabled = config.reuse_workers.unwrap_or(env_enabled.unwrap_or(true));
    if let Some(max_tasks) = config.max_tasks_per_worker {
        policy.max_tasks_per_worker = max_tasks.max(1);
    }
    if let Some(max_tokens) = config.max_context_tokens {
        policy.max_context_tokens = max_tokens.max(1000);
    }
    policy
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
    team: Option<String>,
    team_instance: Option<String>,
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
    let mut team = None;
    let mut team_instance = None;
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
            "--team" => team = Some(next("--team")?),
            "--team-instance" => team_instance = Some(next("--team-instance")?),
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
        team,
        team_instance,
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

#[derive(Clone)]
struct AgentRunContext {
    agent_id: String,
    agent_revision: u64,
    content_hash: String,
    instance_id: Option<String>,
    display_name: String,
    instructions: String,
    model_provider: Option<String>,
    model_model: Option<String>,
    tools: Vec<String>,
    capabilities: Vec<String>,
    skills: Vec<String>,
}

fn agent_run_context(revision: &AgentRevision, instance_id: Option<String>) -> AgentRunContext {
    let resolution = forge_application::resolve_agent_tools(revision, TOOL_NAMES);
    for warning in &resolution.warnings {
        eprintln!("[team] agent {} tool warning: {warning}", revision.agent_id);
    }
    let (model_provider, model_model) = match (&revision.model_policy.provider, &revision.model_policy.model) {
        (Some(provider), Some(model)) => (Some(provider.clone()), Some(model.clone())),
        _ => (None, None),
    };
    AgentRunContext {
        agent_id: revision.agent_id.to_string(),
        agent_revision: revision.revision,
        content_hash: revision.content_hash.clone(),
        instance_id,
        display_name: revision.identity.name.clone(),
        instructions: revision.instructions.clone(),
        model_provider,
        model_model,
        tools: resolution.tools,
        capabilities: revision.capabilities.iter().map(|c| c.capability.clone()).collect(),
        skills: revision.skills.all(),
    }
}

fn load_team_member_contexts(
    service: &forge_application::TeamService,
    instance_id: &str,
    contexts: &mut HashMap<String, AgentRunContext>,
    order: &mut Vec<String>,
) -> Result<(), String> {
    let pairs = service.member_revisions(instance_id).map_err(|e| e.to_string())?;
    for (member, revision) in pairs {
        let ctx = agent_run_context(&revision, Some(member.instance_id.to_string()));
        let key = member.agent_id.to_string();
        contexts.insert(key.clone(), ctx);
        if !order.contains(&key) {
            order.push(key);
        }
    }
    Ok(())
}

fn choose_member_for_task(
    task: &PlanTask,
    order: &[String],
    contexts: &HashMap<String, AgentRunContext>,
    loads: &HashMap<String, usize>,
) -> Option<AgentRunContext> {
    let tokens: Vec<String> = task
        .skills
        .iter()
        .chain(task.affinity.iter())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let kind = task
        .kind
        .clone()
        .unwrap_or_else(|| "implement".into())
        .to_ascii_lowercase();
    let kind_hint = match kind.as_str() {
        "implement" | "integrate" => "implementation",
        "review" | "audit" => "review",
        "test" | "verify" => "testing",
        "design" => "design",
        "analyze" | "explore" | "specify" => "analysis",
        _ => "",
    };
    let mut best: Option<(i64, AgentRunContext)> = None;
    for key in order {
        let Some(ctx) = contexts.get(key) else { continue };
        let mut score: i64 = 0;
        for token in &tokens {
            if ctx.capabilities.iter().any(|c| c.to_ascii_lowercase().contains(token.as_str())) {
                score += 3;
            }
            if ctx
                .skills
                .iter()
                .any(|s| s.to_ascii_lowercase() == *token || s.to_ascii_lowercase().contains(token.as_str()))
            {
                score += 2;
            }
        }
        if !kind_hint.is_empty()
            && ctx
                .capabilities
                .iter()
                .any(|c| c.to_ascii_lowercase().contains(kind_hint))
        {
            score += 2;
        }
        let load = loads.get(key).copied().unwrap_or(0) as i64;
        score -= load * 2;
        if best.as_ref().map(|(best_score, _)| score > *best_score).unwrap_or(true) {
            best = Some((score, ctx.clone()));
        }
    }
    best.map(|(_, ctx)| ctx)
}

async fn cmd_team(args: Vec<String>) -> Result<i32, String> {
    let mut args = parse_team_args(args)?;
    let root = args.workspace.canonicalize().map_err(|e| format!("cannot open workspace: {e}"))?;
    let plan_text = std::fs::read_to_string(&args.plan_path).map_err(|e| format!("cannot read plan: {e}"))?;
    let plan: PlanFile = serde_json::from_str(&plan_text).map_err(|e| format!("invalid plan json: {e}"))?;
    if plan.tasks.is_empty() {
        return Err("plan has no tasks".into());
    }

    let forge = Forge::open(&args.data_dir).map_err(|e| e.to_string())?;
    let environment = prepare_execution_environment(&root, &args.data_dir)?;
    for (key, capacity) in &environment.config.resources {
        args.resources.entry(key.clone()).or_insert(*capacity);
    }
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let base_revision = WorkspaceManager::head(&root).await.ok().flatten();
    let object_store = forge_artifacts::ObjectStore::new(&args.data_dir, forge.storage.clone());
    let start_snapshot = match object_store.capture_snapshot(
        &project.id,
        &root,
        &forge_artifacts::CaptureOptions::default(),
    ) {
        Ok(snapshot) => {
            eprintln!(
                "[team] snapshot start={} files={} source={}",
                snapshot.id,
                snapshot.metadata.get("file_count").and_then(|v| v.as_u64()).unwrap_or(0),
                snapshot.source.as_str()
            );
            Some(snapshot)
        }
        Err(err) => {
            eprintln!("[team] snapshot capture unavailable: {err}");
            None
        }
    };
    let registry = forge.agents();
    let team_service = forge.teams();
    if args.team.is_some() && args.team_instance.is_some() {
        return Err("use either --team or --team-instance, not both".into());
    }
    let mut team_instance_id: Option<String> = None;
    let mut member_contexts: HashMap<String, AgentRunContext> = HashMap::new();
    let mut member_order: Vec<String> = Vec::new();
    if let Some(instance_id) = &args.team_instance {
        let instance = team_service.get_instance(instance_id).map_err(|e| e.to_string())?;
        if matches!(
            instance.status,
            TeamStatus::Completed | TeamStatus::Failed | TeamStatus::Archived
        ) {
            return Err(format!(
                "team instance {} is not active (status={})",
                instance.id,
                instance.status.as_str()
            ));
        }
        load_team_member_contexts(&team_service, instance.id.as_str(), &mut member_contexts, &mut member_order)?;
        team_instance_id = Some(instance.id.to_string());
        eprintln!("[team] team_instance={} members={}", instance.id, member_order.len());
    } else if let Some(team_id) = &args.team {
        let instance = team_service
            .instantiate(team_id, None, Some(project.id.clone()))
            .map_err(|e| e.to_string())?;
        load_team_member_contexts(&team_service, instance.id.as_str(), &mut member_contexts, &mut member_order)?;
        team_instance_id = Some(instance.id.to_string());
        eprintln!("[team] team={} team_instance={} members={}", team_id, instance.id, member_order.len());
    }
    let team_mode = team_instance_id.is_some();
    let mut task_assignments: HashMap<String, AgentRunContext> = HashMap::new();
    let mut member_loads: HashMap<String, usize> = member_order.iter().map(|k| (k.clone(), 0)).collect();
    if team_mode {
        if member_order.is_empty() {
            return Err("team instance has no active members".into());
        }
        for task in &plan.tasks {
            let ctx = if let Some(raw_agent) = &task.agent {
                let def = registry.get(raw_agent).map_err(|e| e.to_string())?;
                member_contexts.get(def.id.as_str()).cloned().ok_or_else(|| {
                    format!(
                        "plan task {} assigns agent {} which is not a member of the team instance",
                        task.id, def.id
                    )
                })?
            } else {
                choose_member_for_task(task, &member_order, &member_contexts, &member_loads)
                    .ok_or_else(|| "could not assign a team member to a task".to_string())?
            };
            *member_loads.entry(ctx.agent_id.clone()).or_insert(0) += 1;
            eprintln!("[team] task {} -> agent {} ({})", task.id, ctx.agent_id, ctx.display_name);
            task_assignments.insert(task.id.clone(), ctx);
        }
    } else {
        for task in &plan.tasks {
            if let Some(raw_agent) = &task.agent {
                let def = registry.get(raw_agent).map_err(|e| e.to_string())?;
                if def.status == AgentDefinitionStatus::Archived {
                    return Err(format!("agent is archived: {}", def.id));
                }
                let revision = registry
                    .revision(def.id.as_str(), def.active_revision)
                    .map_err(|e| e.to_string())?;
                eprintln!("[team] task {} -> agent {} ({})", task.id, def.id, revision.identity.name);
                task_assignments.insert(task.id.clone(), agent_run_context(&revision, None));
            }
        }
    }
    let task_assignments = Arc::new(task_assignments);
    let cli_model_explicit = args.provider.is_some() && args.model.is_some();
    let strategy = if plan.tasks.len() > 1 { ExecutionStrategy::Parallel } else { ExecutionStrategy::Planned };
    let mut run = forge
        .runs
        .create_run(&project.id, &format!("team plan: {}", args.plan_path.display()), strategy, RiskLevel::Low, base_revision)
        .map_err(|e| e.to_string())?;
    eprintln!("[team] run={} tasks={} max_agents={}", run.id, plan.tasks.len(), args.max_agents);
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;

    let mut contracts = plan.contracts.clone();
    for task in &plan.tasks {
        for cid in &task.consumes {
            let Some(contract) = contracts.iter_mut().find(|c| &c.id == cid) else {
                return Err(format!("plan lint: task {} consumes unknown contract '{cid}'", task.id));
            };
            if !contract.consumers.contains(&task.id) {
                contract.consumers.push(task.id.clone());
            }
        }
    }
    for contract in &contracts {
        if let Some(owner) = &contract.owner {
            if !plan.tasks.iter().any(|t| &t.id == owner) {
                return Err(format!("contract lint: contract '{}' owner task '{}' does not exist", contract.id, owner));
            }
        }
    }
    let contract_registry = forge_intelligence::ContractRegistry::from_plan(&contracts)
        .map_err(|errs| format!("contract lint errors: {}", errs.join("; ")))?;
    let acceptance_map: HashMap<String, Vec<String>> = plan
        .tasks
        .iter()
        .map(|t| (t.id.clone(), t.acceptance.clone()))
        .collect();
    let affinity_map: HashMap<String, String> = plan
        .tasks
        .iter()
        .filter_map(|t| t.affinity.as_ref().map(|a| (t.id.clone(), a.clone())))
        .collect();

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
        let mut dependencies: Vec<String> = pt.depends_on.clone();
        for cid in &pt.consumes {
            if let Some(contract) = contract_registry.get(cid) {
                if !contract.contract.frozen {
                    if let Some(owner) = &contract.contract.owner {
                        if owner == &pt.id {
                            return Err(format!("task {} consumes its own non-frozen contract '{cid}'", pt.id));
                        }
                        if !dependencies.contains(owner) {
                            dependencies.push(owner.clone());
                            eprintln!("[team] contract {cid}: task {} waits for contract owner {owner}", pt.id);
                        }
                    } else {
                        return Err(format!("task {} consumes non-frozen contract '{cid}' which has no owner task", pt.id));
                    }
                }
            }
        }
        let task = Task {
            id: TaskId::from(pt.id.as_str()),
            run_id: run.id.clone(),
            objective: pt.objective.clone(),
            kind: task_kind(pt.kind.as_deref()),
            status: TaskStatus::Pending,
            dependencies: dependencies.iter().map(|d| TaskId::from(d.as_str())).collect(),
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
    for warning in plan_performance_lint(&graph, &plan) {
        eprintln!("[team] plan performance warning: {warning}");
    }
    let initial_critical = graph.critical_path_len();
    if initial_critical > 1 {
        eprintln!("[team] plan critical-path depth={initial_critical}");
    }
    if let Some(level) = args.verify_nodes {
        graph = forge_execution::expand_with_verification(graph, level);
    }

    let router = Arc::new(SessionToolRouter::new());
    let (runtime, pi_sdk_version) = start_runtime(args.runtime_dir.clone(), router.clone()).await?;
    let policy = policy_from_flags(args.read_only, args.ask);
    let model = resolve_run_model(args.provider.as_deref(), args.model.as_deref(), &args.data_dir)?;

    let rt = runtime.clone();
    let router_c = router.clone();
    let storage = forge.storage.clone();
    let run_id = run.id.clone();
    let root_c = root.clone();
    let data_dir = args.data_dir.clone();
    let env_config = environment.config;
    let env_references = environment.references;
    let env_supervisor = environment.supervisor;
    let env_resources = environment.resources;
    let engine = forge.verification.clone();
    let project_id_c = project.id.clone();
    let summaries = Arc::new(std::sync::Mutex::new(HashMap::<String, forge_intelligence::StructuredHandoff>::new()));
    let skills_registry = SkillRegistry::load_dir(&default_resources_dir().join("skills")).unwrap_or_default();
    let stable_skills: Vec<(String, String)> = skills_registry
        .select_for_phase("implement")
        .into_iter()
        .take(1)
        .map(|skill| {
            let content: String = skill.content.chars().take(skill.max_context_tokens.saturating_mul(3)).collect();
            (skill.id.clone(), format!("{}\n{}", skill.description, content))
        })
        .collect();
    let knowledge_fragment = forge_knowledge::KnowledgeService::new(forge.storage.clone())
        .context_fragment(Some(project.id.as_str()), 4)
        .unwrap_or_default();
    {
        let mut team_agents: std::collections::BTreeMap<String, AgentRevisionRef> = std::collections::BTreeMap::new();
        for ctx in task_assignments.values().chain(member_contexts.values()) {
            team_agents.entry(ctx.agent_id.clone()).or_insert_with(|| AgentRevisionRef {
                agent_id: AgentId::from(ctx.agent_id.as_str()),
                revision: ctx.agent_revision,
                content_hash: ctx.content_hash.clone(),
            });
        }
        let team_agent_refs: Vec<AgentRevisionRef> = team_agents.into_values().collect();
        let mut team_tools: Vec<String> = if task_assignments.is_empty() {
            TOOL_NAMES.iter().map(|s| s.to_string()).collect()
        } else {
            task_assignments
                .values()
                .flat_map(|ctx| ctx.tools.iter().cloned())
                .collect()
        };
        team_tools.sort();
        team_tools.dedup();
        let team_skill_ids: Vec<String> = stable_skills.iter().map(|(id, _)| id.clone()).collect();
        let team_policy = json!({
            "kind": "team",
            "max_agents": args.max_agents,
            "resources": args.resources,
            "read_only": args.read_only,
            "ask": args.ask,
            "verify": args.verify.map(|v| v.as_str()),
            "verify_nodes": args.verify_nodes.map(|v| v.as_str()),
            "team": args.team,
            "team_instance": args.team_instance,
        });
        if let Err(err) = record_execution_manifest(
            &forge,
            &run.id,
            team_agent_refs,
            model.as_ref(),
            &team_skill_ids,
            &team_tools,
            &project.id,
            &root,
            &root,
            &args.runtime_dir,
            start_snapshot.as_ref(),
            team_policy,
            Some(pi_sdk_version.as_str()),
            None,
            Vec::new(),
        ) {
            eprintln!("[team] execution manifest unavailable: {err}");
        }
    }
    let stable_rules = vec![
        "Use edit_file/write_file for all source changes; never modify source through run_command.".to_string(),
        "Read before editing; prefer inspect_file, query_json, read_files, read_ranges, get_file_outline and read_symbols over pulling large files into context.".to_string(),
        "Stay strictly inside the owned write scope; reference sources are read-only.".to_string(),
        "Finish by calling submit_result with status completed|blocked|failed and a concise summary.".to_string(),
    ];
    let stable_system_prompt = forge_context::stable_system_prefix(
        "You are a Forge worker. Execute only the task in the dynamic prompt; this role, rules and project knowledge stay stable across tasks.",
        &stable_rules,
        &stable_skills,
        &knowledge_fragment,
    );
    let progress_policy = progress_policy(&env_config.progress);
    let worker_policy = worker_pool_policy(&env_config.execution);
    let facts_path = data_dir.join("runs").join(run_id.as_str()).join("facts.json");
    let mut fact_store = forge_intelligence::FactStore::load(&facts_path)
        .unwrap_or_else(|_| forge_intelligence::FactStore::persisted(&facts_path));
    if fact_store.list().is_empty() {
        if let Ok(items) = forge_knowledge::KnowledgeService::new(forge.storage.clone()).list_knowledge(Some(project.id.as_str()), 20) {
            for item in items {
                let statement = format!("{}: {}", item.title, item.content.chars().take(280).collect::<String>());
                fact_store.add(&statement, &format!("knowledge:{}", item.id), true, vec![]);
            }
            let _ = fact_store.save();
        }
    }
    let facts = Arc::new(std::sync::Mutex::new(fact_store));
    let contracts_state = Arc::new(std::sync::Mutex::new(contract_registry));
    let worker_pool = Arc::new(std::sync::Mutex::new(forge_intelligence::WorkerPool::new(args.max_agents.max(1), worker_policy)));
    let model_router = Arc::new(std::sync::Mutex::new(build_model_router(&env_config, model.as_ref(), &data_dir)));
    let live_sessions = Arc::new(std::sync::Mutex::new(std::collections::HashSet::<String>::new()));
    let router_for_save = model_router.clone();
    let verification_commands: Vec<String> = env_config
        .commands
        .iter()
        .filter(|c| matches!(c.capability.as_str(), "type-check" | "lint" | "test" | "targeted-test" | "integration-test" | "verify"))
        .map(|c| format!("{} {}", c.program, c.args.join(" ")))
        .collect();
    let reference_lines: Vec<String> = env_config.references.iter().map(|r| format!("{}: {}", r.id, r.path)).collect();
    let executor: Arc<dyn forge_execution::TaskExecutor> = Arc::new(forge_execution::AsyncFnExecutor(move |task: Task| {
            let rt = rt.clone();
            let router = router_c.clone();
            let storage = storage.clone();
            let run_id = run_id.clone();
            let root = root_c.clone();
            let data_dir = data_dir.clone();
            let policy = policy.clone();
            let model = model.clone();
            let env_config = env_config.clone();
            let env_references = env_references.clone();
            let env_supervisor = env_supervisor.clone();
            let env_resources = env_resources.clone();
            let engine = engine.clone();
            let project_id_c = project_id_c.clone();
            let summaries = summaries.clone();
            let stable_system_prompt = stable_system_prompt.clone();
            let progress_policy = progress_policy.clone();
            let facts = facts.clone();
            let contracts_state = contracts_state.clone();
            let worker_pool = worker_pool.clone();
            let model_router = model_router.clone();
            let live_sessions = live_sessions.clone();
            let acceptance_map = acceptance_map.clone();
            let affinity_map = affinity_map.clone();
            let verification_commands = verification_commands.clone();
            let reference_lines = reference_lines.clone();
            let task_assignments = task_assignments.clone();
            let cli_model_explicit = cli_model_explicit;
            async move {
                let task_id = task.id.to_string();
                let knowledge_storage = storage.clone();
                let span_storage = storage.clone();
                let started_at = std::time::Instant::now();
                let mut requests: u64 = 0;
                let mut max_input: u64 = 64;
                let mut total_input: u64 = 0;
                let mut total_output: u64 = 0;
                let mut total_cache_read: u64 = 0;
                let mut total_cache_write: u64 = 0;
                let agent_ctx = task_assignments.get(&task_id).cloned();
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
                            if let Some(feedback) = &res.feedback {
                                eprintln!("[team][{task_id}] {}", feedback.format_for_prompt());
                            }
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
                if let Some(wt) = &worktree {
                    if let Err(err) = forge_environment::link_references(&root, wt, &env_config) {
                        eprintln!("[team][{task_id}] link references failed: {err}");
                        remove_task_worktree(&root, &worktree, &task_id).await;
                        return TaskStatus::Failed;
                    }
                }
                let affinity = if worktree.is_some() {
                    format!("worktree:{task_id}")
                } else if let Some(ctx) = &agent_ctx {
                    format!("agent:{}", ctx.agent_id)
                } else {
                    affinity_map.get(&task_id).cloned().unwrap_or_else(|| forge_execution::affinity_key(&task))
                };
                let handoffs_for_task: Vec<forge_intelligence::StructuredHandoff> = summaries
                    .lock()
                    .ok()
                    .map(|map| task.dependencies.iter().filter_map(|dep| map.get(dep.as_str()).cloned()).collect())
                    .unwrap_or_default();
                let contract_lines: Vec<String> = contracts_state
                    .lock()
                    .ok()
                    .map(|registry| {
                        registry
                            .contracts_for_task(&task_id)
                            .iter()
                            .map(|c| {
                                format!(
                                    "{} {} (owner={}, ready={}, paths={}){}",
                                    c.contract.id,
                                    c.contract.version.clone().unwrap_or_default(),
                                    c.contract.owner.clone().unwrap_or_else(|| "-".into()),
                                    c.ready,
                                    c.contract.paths.join(","),
                                    c.contract.description.as_ref().map(|d| format!(" — {d}")).unwrap_or_default()
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let contract_ids: Vec<String> = contracts_state
                    .lock()
                    .ok()
                    .map(|registry| {
                        registry
                            .contracts_for_task(&task_id)
                            .iter()
                            .filter(|c| c.contract.owner.as_deref() == Some(task_id.as_str()))
                            .map(|c| c.contract.id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let fact_lines: Vec<String> = facts
                    .lock()
                    .ok()
                    .map(|store| store.verified().iter().take(12).map(|f| f.statement.clone()).collect())
                    .unwrap_or_default();
                let mut pack = forge_context::ContextPack::new(format!("Task {task_id}: {}", task.objective));
                pack.acceptance = acceptance_map.get(&task_id).cloned().unwrap_or_default();
                pack.owned_files = task.scope.write.clone();
                pack.contracts = contract_lines;
                pack.facts = fact_lines;
                pack.references = reference_lines.clone();
                pack.handoffs = handoffs_for_task.iter().map(|h| h.render()).collect();
                pack.verification = verification_commands.clone();
                let mut notes = vec![format!(
                    "Workspace: {} ({})",
                    task_root.display(),
                    if worktree.is_some() { "isolated git worktree" } else { "shared workspace" }
                )];
                if let Some(ctx) = &agent_ctx {
                    notes.push(format!(
                        "Active agent: {} ({}@{})",
                        ctx.display_name, ctx.agent_id, ctx.agent_revision
                    ));
                    if !ctx.instructions.trim().is_empty() {
                        let excerpt: String = ctx.instructions.chars().take(1500).collect();
                        notes.push(format!("Agent instructions:\n{excerpt}"));
                    }
                }
                pack.notes = notes;
                let pack_text = pack.render_with_budget(2200);
                let estimated_tokens = forge_context::estimate_tokens(&pack_text) + 200;
                let assignment = match worker_pool.lock() {
                    Ok(mut pool) => pool.acquire(&affinity, &task_id, estimated_tokens),
                    Err(_) => forge_intelligence::WorkerAssignment {
                        worker_id: format!("worker-fallback-{task_id}"),
                        kind: forge_intelligence::AssignmentKind::New,
                        context_delta: None,
                    },
                };
                let worker_id = assignment.worker_id.clone();
                let session_id = worker_id.clone();
                let invocation_id = format!("inv-{}", task_id);
                let gateway = match ToolGateway::new(&task_root, policy.clone())
                    .map(|g| {
                        g.with_storage(storage.clone(), Some(run_id.clone()))
                            .with_write_scope(task.scope.write.clone())
                            .with_environment(
                                env_config.clone(),
                                env_references.clone(),
                                env_supervisor.clone(),
                                Some(env_resources.clone()),
                            )
                    })
                {
                    Ok(g) => Arc::new(g),
                    Err(err) => {
                        eprintln!("[team][{task_id}] gateway error: {err}");
                        if let Ok(mut pool) = worker_pool.lock() {
                            pool.complete(&worker_id, false, 0);
                        }
                        remove_task_worktree(&root, &worktree, &task_id).await;
                        return TaskStatus::Failed;
                    }
                };
                router.register(&session_id, gateway);
                let knowledge = forge_knowledge::KnowledgeService::new(knowledge_storage);
                if let Ok((_fragment, ids)) = knowledge.context_fragment_with_ids(Some(project_id_c.as_str()), 4) {
                    if let Err(err) = knowledge.record_applied_experiences(run_id.as_str(), Some(project_id_c.as_str()), &ids) {
                        eprintln!("[team][{task_id}] failed to record applied experiences: {err}");
                    }
                }
                let tier = model_tier_for_kind(task.kind.as_str());
                let chosen_candidate = model_router.lock().ok().and_then(|router| router.choose(tier));
                let mut chosen_model = chosen_candidate
                    .as_ref()
                    .and_then(|c| model_ref(&c.provider, &c.id))
                    .or(model.clone());
                if !cli_model_explicit {
                    if let Some(ctx) = &agent_ctx {
                        if let (Some(provider), Some(model_id)) = (&ctx.model_provider, &ctx.model_model) {
                            if let Some(bound) = model_ref(provider, model_id) {
                                chosen_model = Some(bound);
                            }
                        }
                    }
                }
                let session_alive = live_sessions.lock().map(|set| set.contains(&session_id)).unwrap_or(false);
                let reuse_existing = assignment.kind == forge_intelligence::AssignmentKind::Reused && session_alive;
                let agent_preamble = agent_ctx
                    .as_ref()
                    .map(|ctx| {
                        let excerpt: String = ctx.instructions.trim().chars().take(4000).collect();
                        format!(
                            "Agent: {} ({}@{})\n{}\n\n",
                            ctx.display_name, ctx.agent_id, ctx.agent_revision, excerpt
                        )
                    })
                    .unwrap_or_default();
                let prompt = if reuse_existing {
                    format!("Task {task_id} (continuing in the same worker session; this task supersedes the previous task objective unless it references it)\n\n{agent_preamble}{pack_text}")
                } else {
                    format!("Task {task_id}\n\n{agent_preamble}{pack_text}")
                };
                let session_tools: Vec<String> = agent_ctx
                    .as_ref()
                    .map(|ctx| ctx.tools.clone())
                    .unwrap_or_else(|| TOOL_NAMES.iter().map(|s| s.to_string()).collect());
                if !reuse_existing {
                    let _ = rt.close_session(&session_id).await;
                    if let Ok(mut set) = live_sessions.lock() {
                        set.remove(&session_id);
                    }
                    let session_dir = data_dir.join("sessions").join(&session_id);
                    let created = rt
                        .create_session(SessionCreateParams {
                            session_id: session_id.clone(),
                            workspace_id: "workspace-local".into(),
                            cwd: task_root.to_string_lossy().into_owned(),
                            system_prompt: stable_system_prompt.clone(),
                            model: chosen_model,
                            skills: vec![],
                            tools: session_tools,
                            persistence: Some(SessionPersistence {
                                mode: "persistent".into(),
                                directory: Some(session_dir.to_string_lossy().into_owned()),
                                restore: false,
                            }),
                        })
                        .await;
                    if let Err(err) = created {
                        eprintln!("[team][{task_id}] create session failed: {err}");
                        if let Some(instance_id) = agent_ctx.as_ref().and_then(|c| c.instance_id.as_deref()) {
                            let _ = storage.update_agent_instance_status(
                                instance_id,
                                AgentInstanceStatus::Failed,
                                Some(task_id.as_str()),
                                now_millis(),
                            );
                        }
                        router.unregister(&session_id);
                        if let Ok(mut pool) = worker_pool.lock() {
                            pool.complete(&worker_id, false, 0);
                        }
                        remove_task_worktree(&root, &worktree, &task_id).await;
                        return TaskStatus::Failed;
                    }
                    if let Ok(mut set) = live_sessions.lock() {
                        set.insert(session_id.clone());
                    }
                }
                if let Some(ctx) = &agent_ctx {
                    if let Some(instance_id) = &ctx.instance_id {
                        let _ = storage.update_agent_instance_status(
                            instance_id,
                            AgentInstanceStatus::Running,
                            Some(task_id.as_str()),
                            now_millis(),
                        );
                        let _ = storage.set_agent_instance_session(instance_id, Some(session_id.as_str()), now_millis());
                    }
                    eprintln!(
                        "[team][{task_id}] agent={}@{} instance={}",
                        ctx.agent_id,
                        ctx.agent_revision,
                        ctx.instance_id.as_deref().unwrap_or("-")
                    );
                }
                eprintln!(
                    "[team][{task_id}] worker={worker_id} {} affinity={affinity}",
                    if reuse_existing { "reused" } else { "new" }
                );
                let mut events = rt.subscribe();
                if let Err(err) = rt.prompt(&session_id, &invocation_id, &prompt).await {
                    eprintln!("[team][{task_id}] prompt failed: {err}");
                    if let Some(instance_id) = agent_ctx.as_ref().and_then(|c| c.instance_id.as_deref()) {
                        let _ = storage.update_agent_instance_status(
                            instance_id,
                            AgentInstanceStatus::Failed,
                            None,
                            now_millis(),
                        );
                    }
                    let _ = rt.close_session(&session_id).await;
                    if let Ok(mut set) = live_sessions.lock() {
                        set.remove(&session_id);
                    }
                    router.unregister(&session_id);
                    if let Ok(mut pool) = worker_pool.lock() {
                        pool.complete(&worker_id, false, estimated_tokens);
                    }
                    remove_task_worktree(&root, &worktree, &task_id).await;
                    return TaskStatus::Failed;
                }
                let mut status = TaskStatus::Succeeded;
                let mut summary_all = String::new();
                let mut summary_last = String::new();
                let mut edit_calls: u32 = 0;
                let mut submitted_status: Option<String> = None;
                let mut edit_files: Vec<String> = Vec::new();
                let mut tool_paths: HashMap<String, String> = HashMap::new();
                let mut progress = forge_intelligence::ProgressTracker::new(progress_policy.clone());
                let mut no_progress_message: Option<String> = None;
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
                            summary_last.clear();
                            let name = event_field(p, "name");
                            progress.record_tool_call();
                            if matches!(name, "write_file" | "edit_file") {
                                if let (Some(call_id), Some(path)) = (
                                    p.get("toolCallId").and_then(|v| v.as_str()),
                                    p.get("arguments").and_then(|a| a.get("path")).and_then(|v| v.as_str()),
                                ) {
                                    tool_paths.insert(call_id.to_string(), path.to_string());
                                }
                            }
                            if name == "submit_result" {
                                if let Some(status) = p
                                    .get("arguments")
                                    .and_then(|a| a.get("status"))
                                    .and_then(|v| v.as_str())
                                {
                                    submitted_status = Some(status.to_string());
                                }
                            }
                            let args = p.get("arguments").cloned().unwrap_or(Value::Null).to_string();
                            let truncated: String = args.chars().take(160).collect();
                            let ellipsis = if args.chars().count() > 160 { "…" } else { "" };
                            eprintln!("[team][{task_id}] → {} {}{}", name, truncated, ellipsis);
                        }
                        "agent.usage" => {
                            if let Some(usage) = p.get("usage") {
                                let input = usage.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
                                let output = usage.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
                                let cache_read = usage.get("cacheRead").and_then(|v| v.as_u64()).unwrap_or(0);
                                let cache_write = usage.get("cacheWrite").and_then(|v| v.as_u64()).unwrap_or(0);
                                requests += 1;
                                max_input = max_input.max(input);
                                total_input += input;
                                total_output += output;
                                total_cache_read += cache_read;
                                total_cache_write += cache_write;
                                let latency = p.pointer("/timing/totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
                                eprintln!("[team][{task_id}] usage in={input} out={output} cache_read={cache_read} cache_write={cache_write} latency_ms={latency}");
                            }
                            record_model_usage(&span_storage, run_id.as_str(), Some(task_id.as_str()), p);
                            record_model_observation(&model_router, chosen_candidate.as_ref(), p);
                            match progress.record_request() {
                                forge_intelligence::ProgressVerdict::Warn(msg) => {
                                    eprintln!("[team][{task_id}] progress warning: {msg}");
                                }
                                forge_intelligence::ProgressVerdict::Intervene(msg) => {
                                    eprintln!("[team][{task_id}] no-progress intervention: {msg}");
                                    no_progress_message = Some(msg);
                                    status = TaskStatus::Failed;
                                    let _ = rt.abort(&session_id).await;
                                    break;
                                }
                                forge_intelligence::ProgressVerdict::Healthy => {}
                            }
                        }
                        "agent.toolFinished" => {
                            let name = event_field(p, "name");
                            let is_error = p.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                            if !is_error && (name == "write_file" || name == "edit_file") {
                                edit_calls += 1;
                                progress.record_edit();
                                if let Some(call_id) = p.get("toolCallId").and_then(|v| v.as_str()) {
                                    if let Some(path) = tool_paths.remove(call_id) {
                                        if !edit_files.contains(&path) {
                                            edit_files.push(path);
                                        }
                                    }
                                }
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
                if status == TaskStatus::Succeeded {
                    status = apply_submitted_status(status, submitted_status.as_deref());
                    if status != TaskStatus::Succeeded {
                        eprintln!("[team][{task_id}] {}: worker reported {}", status.as_str(), submitted_status.as_deref().unwrap_or(""));
                    }
                }
                if status == TaskStatus::Succeeded && completed_without_edits(&task, edit_calls) {
                    eprintln!("[team][{task_id}] failed: worker completed without any successful write_file/edit_file call");
                    status = TaskStatus::Failed;
                }
                if let Some(msg) = &no_progress_message {
                    if status == TaskStatus::Succeeded {
                        status = TaskStatus::Failed;
                    }
                    summary_last = msg.clone();
                    summary_all = summary_last.clone();
                }
                if let Some(wt) = &worktree {
                    if status == TaskStatus::Succeeded {
                        match WorkspaceManager::merge_worktree_changes(wt, &root).await {
                            Ok(files) => {
                                eprintln!("[team][{task_id}] merged {file_count} file(s) from worktree", file_count = files.len());
                                if !files.is_empty() {
                                    edit_files = files;
                                }
                            }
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
                if let Ok(mut store) = facts.lock() {
                    for path in &edit_files {
                        store.invalidate_path(path);
                    }
                    if !trimmed.is_empty() {
                        store.add(
                            &format!("Task {task_id} {}: {}", status.as_str(), trimmed.chars().take(240).collect::<String>()),
                            &format!("task:{task_id}"),
                            status == TaskStatus::Succeeded,
                            edit_files.clone(),
                        );
                    }
                    let _ = store.save();
                }
                let run_dir = data_dir.join("runs").join(run_id.as_str());
                let _ = std::fs::create_dir_all(&run_dir);
                if let Ok(mut registry) = contracts_state.lock() {
                    if status == TaskStatus::Succeeded {
                        let ready = registry.mark_ready_for_task(&task_id);
                        if !ready.is_empty() {
                            let consumers: Vec<String> = ready.iter().flat_map(|id| registry.consumers_of(id)).collect();
                            eprintln!("[team][{task_id}] contracts ready: {} (consumers: {})", ready.join(","), consumers.join(","));
                        }
                    }
                    if let Ok(json) = serde_json::to_string_pretty(&*registry) {
                        let _ = std::fs::write(run_dir.join("contracts.json"), json);
                    }
                }
                let handoff = forge_intelligence::StructuredHandoff {
                    task_id: task_id.clone(),
                    status: status.as_str().to_string(),
                    summary: trimmed.clone(),
                    changed_files: edit_files.clone(),
                    contracts: contract_ids,
                    evidence: vec![],
                    open_issues: if status == TaskStatus::Succeeded { vec![] } else { vec![trimmed.chars().take(240).collect()] },
                    verification: None,
                };
                if let Ok(mut map) = summaries.lock() {
                    map.insert(task_id.clone(), handoff);
                }
                if let Some(ctx) = &agent_ctx {
                    if let Some(instance_id) = &ctx.instance_id {
                        let final_status = if status == TaskStatus::Succeeded {
                            AgentInstanceStatus::Idle
                        } else if status == TaskStatus::Cancelled {
                            AgentInstanceStatus::Interrupted
                        } else {
                            AgentInstanceStatus::Failed
                        };
                        let _ = storage.update_agent_instance_status(instance_id, final_status, None, now_millis());
                    }
                }
                if let Ok(mut pool) = worker_pool.lock() {
                    pool.complete(&worker_id, status == TaskStatus::Succeeded, max_input.max(estimated_tokens as u64) as usize);
                }
                let keep_session = status == TaskStatus::Succeeded && worktree.is_none();
                if !keep_session {
                    let _ = rt.close_session(&session_id).await;
                    if let Ok(mut set) = live_sessions.lock() {
                        set.remove(&session_id);
                    }
                    router.unregister(&session_id);
                }
                eprintln!(
                    "[team][{task_id}] metrics worker={worker_id} elapsed_ms={} requests={} max_in={} total_in={} total_out={} cache_read={} cache_write={}",
                    started_at.elapsed().as_millis(),
                    requests,
                    max_input,
                    total_input,
                    total_output,
                    total_cache_read,
                    total_cache_write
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

    if let Ok(router_state) = router_for_save.lock() {
        if let Err(err) = router_state.save(&args.data_dir.join("model-stats.json")) {
            eprintln!("[team] failed to save model stats: {err}");
        }
    }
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
    if let Some(instance_id) = &team_instance_id {
        let ok = matches!(run.status, RunStatus::Completed);
        if let Err(err) = forge.teams().finish_instance(instance_id, ok) {
            eprintln!("[team] failed to update team instance {instance_id}: {err}");
        }
    }
    let _ = capture_run_change_set(
        &forge.storage,
        &object_store,
        &project,
        run.id.as_str(),
        start_snapshot.as_ref(),
        &root,
    )
    .await;
    run_evolution(&forge, run.id.as_str());
    collect_run_observations(&forge, run.id.as_str());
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
    println!(
        "Model Requests      {} ({} ms inference, {} input / {} output tokens, cache read {} / write {})",
        report.model_requests,
        report.model_inference_wall_ms,
        report.total_input_tokens,
        report.total_output_tokens,
        report.cache_read_tokens,
        report.cache_write_tokens
    );
    println!("Resource Wait       {} ms", report.resource_wait_ms);
    println!(
        "Output Breakdown    tool_calls={} code={} explanation={} other={}",
        report.output_breakdown.tool_call_tokens,
        report.output_breakdown.code_tokens,
        report.output_breakdown.explanation_tokens,
        report.output_breakdown.other_tokens
    );
    if let Ok(waste) = forge_observability::analyze_waste(&forge.storage, &run_id) {
        println!("Estimated Waste     {} ms across {} finding(s)", waste.estimated_waste_ms, waste.findings.len());
        for finding in waste.findings.iter().take(5) {
            println!("  [{}] {} ({} ms)", finding.kind, finding.message, finding.estimated_ms);
        }
    }
    Ok(0)
}

fn cmd_run_analytics(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().ok_or("missing analytics subcommand")?;
    let mut data_dir = default_data_dir();
    let mut json_out = false;
    let mut positional = Vec::new();
    let mut iter = args[1..].iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => json_out = true,
            other if other.starts_with('-') => return Err(format!("unknown run {sub} option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    match sub.as_str() {
        "profile" => {
            let run_id = positional.first().ok_or("run profile requires a run id")?;
            let profile = forge_observability::build_run_profile(&forge.storage, run_id)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?);
            } else {
                let r = &profile.report;
                println!("Run                 {}", r.run_id);
                println!("Wall Time           {} ms", r.wall_time_ms);
                println!("Critical Path       depth={} dag_depth={} est {} ms: {}", profile.critical_path.depth, profile.critical_path.dag_depth, profile.critical_path.estimated_total_ms, profile.critical_path.critical_path.join(" -> "));
                println!("Model Requests      {} ({} ms, {} in / {} out, cache {} r / {} w)", r.model_requests, r.model_inference_wall_ms, r.total_input_tokens, r.total_output_tokens, r.cache_read_tokens, r.cache_write_tokens);
                println!("Tool Calls          {} ({} failed), resource wait {} ms", r.tool_calls, r.failed_tool_calls, r.resource_wait_ms);
                println!("Files               {} read ({} unique, {} dup), {} changed", r.files_read, r.unique_files_read, r.duplicate_file_reads, r.files_changed);
                println!("Estimated Waste     {} ms across {} finding(s)", profile.waste.estimated_waste_ms, profile.waste.findings.len());
                if !profile.tasks.is_empty() {
                    println!("Tasks:");
                    for t in &profile.tasks {
                        println!("  {}\t{}\tstatus={}\twall={}ms model={}ms requests={} edits={} dup_reads={}", t.task_id, "", t.status.clone().unwrap_or_default(), t.wall_ms, t.model_ms, t.requests, t.edits, t.duplicate_reads);
                    }
                }
                if !profile.tools.is_empty() {
                    println!("Tools:");
                    for tool in &profile.tools {
                        println!("  {}\tcalls={}\tfail={}\ttotal={}ms\tavg={}ms\tdedup={}", tool.name, tool.calls, tool.failures, tool.total_ms, tool.avg_ms, tool.deduplicated);
                    }
                }
                for finding in &profile.waste.findings {
                    println!("  waste[{}] {} — {} ({} ms)", finding.severity, finding.kind, finding.message, finding.estimated_ms);
                }
            }
        }
        "critical-path" => {
            let run_id = positional.first().ok_or("run critical-path requires a run id")?;
            let report = forge_observability::critical_path_report(&forge.storage, run_id)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            } else {
                println!("critical path depth={} dag_depth={} estimated={}ms", report.depth, report.dag_depth, report.estimated_total_ms);
                println!("{}", if report.critical_path.is_empty() { "(no tasks)".to_string() } else { report.critical_path.join(" -> ") });
            }
        }
        "waste" => {
            let run_id = positional.first().ok_or("run waste requires a run id")?;
            let report = forge_observability::analyze_waste(&forge.storage, run_id)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            } else {
                println!("estimated waste: {} ms ({} findings)", report.estimated_waste_ms, report.findings.len());
                for finding in &report.findings {
                    println!("  [{}] {}{}: {} (count={}, est={}ms)", finding.severity, finding.kind, finding.task_id.as_ref().map(|t| format!(" task={t}")).unwrap_or_default(), finding.message, finding.count, finding.estimated_ms);
                }
            }
        }
        "tools" => {
            let run_id = positional.first().ok_or("run tools requires a run id")?;
            let rows = forge_observability::tool_usage(&forge.storage, run_id)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?);
            } else {
                println!("tool\tcalls\tfail\ttotal_ms\tavg_ms\tmax_ms\tresult_chars\tdedup");
                for row in &rows {
                    println!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", row.name, row.calls, row.failures, row.total_ms, row.avg_ms, row.max_ms, row.total_result_chars, row.deduplicated);
                }
            }
        }
        "timeline" => {
            let run_id = positional.first().ok_or("run timeline requires a run id")?;
            let entries = forge_observability::build_timeline(&forge.storage, run_id)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?);
            } else {
                for entry in &entries {
                    println!("{}\t{}\t{}\t{}\t{}ms", entry.started_at_ms, entry.kind, entry.label, entry.task_id.clone().unwrap_or_default(), entry.duration_ms);
                }
            }
        }
        "compare" => {
            if positional.len() < 2 {
                return Err("run compare requires two run ids: <baseline> <candidate>".into());
            }
            let comparison = forge_observability::compare_runs(&forge.storage, &positional[0], &positional[1])?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&comparison).map_err(|e| e.to_string())?);
            } else {
                println!("baseline={} candidate={}", comparison.run_a, comparison.run_b);
                println!("wall_time_delta_ms      {:+}", comparison.wall_time_delta_ms);
                println!("model_requests_delta    {:+}", comparison.model_requests_delta);
                println!("input_tokens_delta      {:+}", comparison.input_tokens_delta);
                println!("output_tokens_delta     {:+}", comparison.output_tokens_delta);
                println!("tool_calls_delta        {:+}", comparison.tool_calls_delta);
                println!("duplicate_reads_delta   {:+}", comparison.duplicate_reads_delta);
                println!("estimated_waste_delta   {:+} ms", comparison.estimated_waste_delta_ms);
            }
        }
        other => return Err(format!("unknown run analytics subcommand: {other}")),
    }
    Ok(0)
}

async fn cmd_doctor(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut runtime_dir = default_runtime_dir();
    let mut workspace: Option<PathBuf> = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--runtime-dir" => runtime_dir = PathBuf::from(iter.next().ok_or("missing value for --runtime-dir")?),
            "--workspace" | "--cwd" => workspace = Some(PathBuf::from(iter.next().ok_or("missing value for --workspace")?)),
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
    if let Some(root) = workspace {
        let report = forge_environment::preflight(&root);
        if report.ok {
            println!(
                "ok   project preflight: {} command(s), {} reference(s), {} resource cap(s)",
                report.commands,
                report.references.len(),
                report.resources.len()
            );
            for warning in &report.warnings {
                println!("warn project preflight: {warning}");
            }
        } else {
            ok = false;
            for error in &report.errors {
                println!("fail project preflight: {error}");
            }
        }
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

    #[test]
    fn worker_reported_blocked_or_failed_overrides_completion() {
        assert_eq!(apply_submitted_status(TaskStatus::Succeeded, Some("completed")), TaskStatus::Succeeded);
        assert_eq!(apply_submitted_status(TaskStatus::Succeeded, Some("blocked")), TaskStatus::Blocked);
        assert_eq!(apply_submitted_status(TaskStatus::Succeeded, Some("failed")), TaskStatus::Failed);
        assert_eq!(apply_submitted_status(TaskStatus::Failed, Some("blocked")), TaskStatus::Failed);
    }

    #[test]
    fn implement_task_requires_a_successful_file_edit() {
        let mut task = Task {
            id: TaskId::from("t"),
            run_id: RunId::from("r"),
            objective: "edit".into(),
            kind: TaskKind::Implement,
            status: TaskStatus::Pending,
            dependencies: Vec::new(),
            profile: "worker".into(),
            skills: Vec::new(),
            scope: FileScope { read: vec!["**".into()], write: vec!["src/**".into()], exclude: vec![], protected: vec![] },
            isolation: "shared".into(),
            risk: RiskLevel::Low,
            acceptance: Vec::new(),
            resources: Vec::new(),
            revision: 0,
        };
        assert!(completed_without_edits(&task, 0));
        assert!(!completed_without_edits(&task, 1));
        task.kind = TaskKind::Verify;
        assert!(!completed_without_edits(&task, 0));
        task.kind = TaskKind::Implement;
        task.scope.write.clear();
        assert!(!completed_without_edits(&task, 0));
    }

    #[test]
    fn plan_file_parses_contracts_consumes_and_acceptance() {
        let plan: PlanFile = serde_json::from_str(
            r#"{
              "contracts": [{"id":"api","owner":"backend","version":"v1","paths":["src/api/**"],"frozen":true,"consumers":[]}],
              "tasks": [
                {"id":"backend","objective":"build api","write_scope":["src/api/**"]},
                {"id":"ui","objective":"build ui","consumes":["api"],"affinity":"frontend","acceptance":["panel renders"]}
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(plan.contracts.len(), 1);
        assert_eq!(plan.tasks[1].consumes, vec!["api"]);
        assert_eq!(plan.tasks[1].affinity.as_deref(), Some("frontend"));
        assert_eq!(plan.tasks[1].acceptance, vec!["panel renders"]);
        let registry = forge_intelligence::ContractRegistry::from_plan(&plan.contracts).unwrap();
        assert_eq!(registry.ready_ids(), vec!["api"]);
    }

    #[test]
    fn plan_performance_lint_flags_deep_chains_and_missing_write_scope() {
        let mut plan = PlanFile {
            contracts: vec![],
            tasks: (0..6)
                .map(|i| PlanTask {
                    id: format!("t{i}"),
                    objective: format!("task {i}"),
                    depends_on: if i == 0 { vec![] } else { vec![format!("t{}", i - 1)] },
                    kind: Some("implement".into()),
                    skills: vec![],
                    write_scope: if i == 5 { vec![] } else { vec![format!("src/t{i}.rs")] },
                    resources: vec![],
                    isolation: "shared".into(),
                    consumes: vec![],
                    affinity: None,
                    acceptance: vec![],
                    agent: None,
                })
                .collect(),
        };
        let mut graph = TaskGraph::new();
        for pt in &plan.tasks {
            graph
                .add_task(Task {
                    id: TaskId::from(pt.id.as_str()),
                    run_id: RunId::from("r"),
                    objective: pt.objective.clone(),
                    kind: TaskKind::Implement,
                    status: TaskStatus::Pending,
                    dependencies: pt.depends_on.iter().map(|d| TaskId::from(d.as_str())).collect(),
                    profile: "worker".into(),
                    skills: vec![],
                    scope: FileScope { read: vec!["**".into()], write: pt.write_scope.clone(), exclude: vec![], protected: vec![] },
                    isolation: "shared".into(),
                    risk: RiskLevel::Low,
                    acceptance: vec![],
                    resources: vec![],
                    revision: 0,
                })
                .unwrap();
        }
        let warnings = plan_performance_lint(&graph, &plan);
        assert!(warnings.iter().any(|w| w.contains("critical path depth is 6")), "{warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("without a write scope")), "{warnings:?}");
        plan.tasks.clear();
        assert!(plan_performance_lint(&graph, &plan).iter().any(|w| w.contains("critical path depth is 6")));
    }

    #[test]
    fn analytics_dispatch_requires_uuid_run_ids_and_does_not_swallow_prompts() {
        let id = RunId::new().as_str().to_string();
        assert!(is_run_analytics_invocation(&["profile".into(), id.clone()]));
        assert!(is_run_analytics_invocation(&["timeline".into(), id.clone(), "--json".into()]));
        assert!(is_run_analytics_invocation(&["compare".into(), id.clone(), id.clone()]));
        assert!(!is_run_analytics_invocation(&["profile".into(), "the".into(), "database".into(), "queries".into()]));
        assert!(!is_run_analytics_invocation(&["compare".into(), id.clone()]));
        assert!(!is_run_analytics_invocation(&["fix".into(), "the".into(), "build".into()]));
    }

    #[test]
    fn profile_analytics_handles_a_run_without_any_spans() {
        let dir = temp_data_dir("analytics-empty");
        let workspace = dir.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let forge = Forge::open(&dir).unwrap();
        let project = forge.projects.open_project(&workspace).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "empty", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        let code = cmd_run_analytics(vec![
            "profile".into(),
            run.id.as_str().to_string(),
            "--data-dir".into(),
            dir.to_string_lossy().into_owned(),
            "--json".into(),
        ])
        .unwrap();
        assert_eq!(code, 0);
        let waste = cmd_run_analytics(vec![
            "waste".into(),
            run.id.as_str().to_string(),
            "--data-dir".into(),
            dir.to_string_lossy().into_owned(),
        ]);
        assert!(waste.is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn agent_model_policy_sits_between_cli_override_and_remembered_model() {
        let dir = temp_data_dir("agent-model");
        std::fs::write(dir.join("ui-settings.json"), r#"{"model":"magpie::remembered/model"}"#).unwrap();
        let from_agent = resolve_run_model_with_agent(
            None,
            None,
            &dir,
            Some(("magpie", "mistral/agent-model")),
        )
        .unwrap()
        .unwrap();
        assert_eq!(from_agent.id, "mistral/agent-model");
        let explicit = resolve_run_model_with_agent(
            Some("magpie"),
            Some("mistral/cli-model"),
            &dir,
            Some(("magpie", "mistral/agent-model")),
        )
        .unwrap()
        .unwrap();
        assert_eq!(explicit.id, "mistral/cli-model");
        let remembered = resolve_run_model_with_agent(None, None, &dir, None).unwrap().unwrap();
        assert_eq!(remembered.id, "remembered/model");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn plan_file_parses_explicit_task_agent() {
        let plan: PlanFile = serde_json::from_str(
            r#"{"tasks":[{"id":"t1","objective":"ui","agent":"nsh-engineer","kind":"implement","write_scope":["src/**"]}]}"#,
        )
        .unwrap();
        assert_eq!(plan.tasks[0].agent.as_deref(), Some("nsh-engineer"));
        let defaulted: PlanFile = serde_json::from_str(r#"{"tasks":[{"id":"t1","objective":"ui"}]}"#).unwrap();
        assert!(defaulted.tasks[0].agent.is_none());
    }

    #[test]
    fn team_task_assignment_prefers_matching_capability_and_balances_load() {
        let mut contexts = HashMap::new();
        contexts.insert(
            "builtin:rust-engineer".to_string(),
            AgentRunContext {
                agent_id: "builtin:rust-engineer".into(),
                agent_revision: 1,
                content_hash: "test-hash-rust".into(),
                instance_id: Some("ai-rust".into()),
                display_name: "Rust Engineer".into(),
                instructions: "rust".into(),
                model_provider: None,
                model_model: None,
                tools: vec![],
                capabilities: vec!["language.rust".into(), "engineering.implementation".into()],
                skills: vec!["implement-feature".into()],
            },
        );
        contexts.insert(
            "builtin:nsh-engineer".to_string(),
            AgentRunContext {
                agent_id: "builtin:nsh-engineer".into(),
                agent_revision: 1,
                content_hash: "test-hash-nsh".into(),
                instance_id: Some("ai-nsh".into()),
                display_name: "NSH Engineer".into(),
                instructions: "nsh".into(),
                model_provider: None,
                model_model: None,
                tools: vec![],
                capabilities: vec!["framework.nsh".into(), "ui.layout".into()],
                skills: vec!["implement-feature".into()],
            },
        );
        let order = vec!["builtin:rust-engineer".to_string(), "builtin:nsh-engineer".to_string()];
        let loads = HashMap::new();
        let ui_task = PlanTask {
            id: "ui".into(),
            objective: "layout".into(),
            depends_on: vec![],
            kind: Some("implement".into()),
            skills: vec!["ui.layout".into()],
            write_scope: vec!["src/ui/**".into()],
            resources: vec![],
            isolation: "shared".into(),
            consumes: vec![],
            affinity: None,
            acceptance: vec![],
            agent: None,
        };
        let chosen = choose_member_for_task(&ui_task, &order, &contexts, &loads).unwrap();
        assert_eq!(chosen.agent_id, "builtin:nsh-engineer");

        // With equal affinity, the member with the lower current load wins.
        let generic_task = PlanTask { skills: vec![], objective: "generic".into(), ..ui_task.clone() };
        let mut loaded = HashMap::new();
        loaded.insert("builtin:rust-engineer".to_string(), 2usize);
        let chosen = choose_member_for_task(&generic_task, &order, &contexts, &loaded).unwrap();
        assert_eq!(chosen.agent_id, "builtin:nsh-engineer");
    }

    #[tokio::test]
    async fn advanced_foundation_vertical_slice() {
        use forge_evaluation::{
            compare_evaluations, load_independent_fixture, CommandIndependentEvaluator,
            EvaluationRequest, EvaluationSample, IndependentEvaluator, PromotionPolicy,
        };
        let dir = temp_data_dir("adv-vertical");
        let data_dir = dir.join("data");
        let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/fixtures/foundation/symbol-exploration");
        let fixture = load_independent_fixture(&fixture_dir).unwrap();
        let project_root = dir.join("project");
        forge_evaluation::prepare_fixture_workspace(&fixture, &project_root).unwrap();
        std::fs::create_dir_all(project_root.join(".agent")).unwrap();
        std::fs::write(
            project_root.join(".agent/project.toml"),
            "[[commands]]\nid=\"check\"\ncapability=\"type-check\"\nprogram=\"sh\"\nargs=[\"-c\", \"grep -q OrdersSheet src/orders.ts\"]\n",
        )
        .unwrap();
        let forge = Forge::open(&data_dir).unwrap();
        let project = forge.projects.open_project(&project_root).unwrap();

        // 2. Capture the current effective source snapshot (including dirty/untracked files).
        let object_store = forge_artifacts::ObjectStore::new(&data_dir, forge.storage.clone());
        let start = object_store
            .capture_snapshot(&project.id, &project_root, &forge_artifacts::CaptureOptions::default())
            .unwrap();
        assert!(object_store.verify_snapshot(start.id.as_str()).unwrap().ok);

        // 3. Query relevant code through Engineering Graph context.
        let graph = forge_codegraph::EngineeringGraphService::local();
        let context = graph
            .context(&project_root, &["OrdersSheet".to_string()], 2, Some(1200))
            .unwrap();
        assert_eq!(context.results[0].symbol.name, "OrdersSheet");
        assert!(context.results[0].consumers.iter().any(|r| r.path == "src/screen.ts"));
        assert_eq!(context.metadata.freshness, forge_codegraph::GraphFreshness::Current);

        // 4. Start an agent run with a frozen execution manifest.
        let run = forge
            .runs
            .create_run(&project.id, "wire OrdersSheet usage", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        let mut manifest = ExecutionManifest::new(run.id.clone(), "0.1.0");
        manifest.agent = Some(AgentRevisionRef {
            agent_id: AgentId::from("builtin:general"),
            revision: 1,
            content_hash: "test-agent-hash".into(),
        });
        manifest.agents = manifest.agent.clone().into_iter().collect();
        manifest.model = Some(ModelIdentity { provider: "test".into(), id: "mock".into() });
        manifest.skills = vec![SkillRevisionRef { skill_id: "implement-feature".into(), version: "1.0.0".into() }];
        manifest.tools = vec![ToolRevisionRef { name: "read_file".into(), version: "0.1.0".into() }];
        manifest.project_snapshot = Some(start.id.clone());
        manifest.policy_fingerprint = forge_application::policy_fingerprint(&json!({"read_only": false}));
        manifest.pi_sdk_version = Some("0.73.1".into());
        manifest.context_manifest = None;
        manifest.unavailable = vec!["context manifest artifact not persisted".into()];
        let stored_manifest = forge.manifests().record(manifest.seal()).unwrap();
        let loaded = forge.manifests().get(run.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.fingerprint, stored_manifest.fingerprint);
        assert_eq!(loaded.project_snapshot.as_ref(), Some(&start.id));

        // Baseline independent evaluation fails before the agent changes anything.
        let baseline = CommandIndependentEvaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace: project_root.clone(),
                variant_id: "baseline".into(),
                prompt: String::new(),
                execution_success: true,
            })
            .await
            .unwrap();
        assert!(baseline.execution_success && !baseline.checks_passed && !baseline.task_success);

        // 5. Authorized source change through ToolGateway (hash guard + write scope).
        let gateway = ToolGateway::new(&project_root, WritePolicy::Allow)
            .unwrap()
            .with_storage(forge.storage.clone(), Some(run.id.clone()));
        let read = |id: &str| forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: id.into(),
            name: "read_file".into(),
            arguments: json!({"path": "src/orders.ts"}),
        };
        let first = gateway.execute(read("r1")).await;
        let second = gateway.execute(read("r2")).await;
        assert!(first.success && second.success);
        let write = gateway
            .execute(forge_protocol::tools::ToolExecuteParams {
                session_id: "s".into(),
                invocation_id: "i".into(),
                tool_call_id: "w1".into(),
                name: "write_file".into(),
                arguments: json!({
                    "path": "src/usage.ts",
                    "content": "import { OrdersSheet } from './orders';\nexport function renderUsage() { return OrdersSheet({}); }\n"
                }),
            })
            .await;
        assert!(write.success, "write failed: {:?}", write.error);
        let context_json = json!({
            "symbol": context.results[0].symbol.name,
            "consumers": ["src/screen.ts"],
            "tests": ["src/orders.test.ts"],
        });
        let context_write = gateway
            .execute(forge_protocol::tools::ToolExecuteParams {
                session_id: "s".into(),
                invocation_id: "i".into(),
                tool_call_id: "w2".into(),
                name: "write_file".into(),
                arguments: json!({"path": "context.json", "content": context_json.to_string()}),
            })
            .await;
        assert!(context_write.success, "context write failed: {:?}", context_write.error);

        // 6. Capture the new snapshot and compute the ChangeSet.
        let end = object_store
            .capture_snapshot(
                &project.id,
                &project_root,
                &forge_artifacts::CaptureOptions {
                    mode: SnapshotCaptureMode::Incremental,
                    include_ignored: false,
                    parent: Some(start.id.clone()),
                },
            )
            .unwrap();
        let diff = object_store.diff_snapshots(start.id.as_str(), end.id.as_str()).unwrap();
        assert!(diff.changes.iter().any(|c| c.path == "src/usage.ts" && c.kind == SnapshotChangeKind::Created));
        assert!(diff.changes.iter().any(|c| c.path == "context.json" && c.kind == SnapshotChangeKind::Created));
        assert!(object_store.verify_snapshot(end.id.as_str()).unwrap().missing.is_empty());

        // 7. Execute targeted verification.
        let plan = forge.verification.plan(&project_root, VerificationLevel::L1, &[]).unwrap();
        let verified = forge
            .verification
            .execute(&project_root, &plan, Some(project.id.as_str()), Some(run.id.as_str()))
            .await
            .unwrap();
        assert_eq!(verified.outcome, VerificationOutcome::Passed);

        // 8. Persist structured execution observations (duplicate read -> observation).
        let observations = forge.observations().collect_run(run.id.as_str()).unwrap();
        assert!(
            observations.iter().any(|o| o.kind == ObservationKind::RepeatedFileRead),
            "expected repeated read observation, got {:?}",
            observations.iter().map(|o| o.kind).collect::<Vec<_>>()
        );
        assert!(forge.storage.list_observations(Some(run.id.as_str()), None, 50).unwrap().len() >= 1);

        // 9. Compare baseline vs candidate with the independent evaluator.
        let candidate = CommandIndependentEvaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace: project_root.clone(),
                variant_id: "candidate".into(),
                prompt: String::new(),
                execution_success: true,
            })
            .await
            .unwrap();
        assert!(candidate.task_success, "candidate checks failed: {:?}", candidate.checks);
        let samples = vec![EvaluationSample::from(&baseline), EvaluationSample::from(&candidate)];
        let comparison = compare_evaluations(
            "baseline",
            "candidate",
            &samples,
            &PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() },
        );
        assert_eq!(comparison.quality.improvements, 1);
        assert_eq!(comparison.quality.regressions, 0);
        assert!(comparison.quality.quality_noninferiority_confirmed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn evolution_cli_smoke_gate_promote_and_rollback() {
        let dir = temp_data_dir("evo-cli");
        let data_dir = dir.join("data");
        let data = data_dir.to_string_lossy().to_string();
        let forge = Forge::open(&data_dir).unwrap();
        let proposal = forge
            .evolution()
            .create_agent_candidate(
                None,
                "builtin:general",
                "enable review skill to reduce missed checks",
                &json!({"kind": "enable_skill", "skill": "review-changes"}),
            )
            .unwrap();
        let experiment = forge
            .evolution()
            .create_experiment(proposal.id.as_str(), json!({"paired": true}))
            .unwrap();
        for (variant, duration) in [("baseline", "1000"), ("candidate", "700")] {
            let code = evolution_cli::cmd_evolution(vec![
                "experiment".into(),
                "sample".into(),
                experiment.id.to_string(),
                "--fixture".into(),
                "f1".into(),
                "--variant".into(),
                variant.into(),
                "--duration-ms".into(),
                duration.into(),
                "--data-dir".into(),
                data.clone(),
            ])
            .unwrap();
            assert_eq!(code, 0);
        }
        evolution_cli::cmd_evolution(vec![
            "experiment".into(),
            "compare".into(),
            experiment.id.to_string(),
            "--baseline".into(),
            "baseline".into(),
            "--candidate".into(),
            "candidate".into(),
            "--min-samples".into(),
            "1".into(),
            "--no-approval".into(),
            "--json".into(),
            "--data-dir".into(),
            data.clone(),
        ])
        .unwrap();
        assert_eq!(forge.evolution().get_proposal(proposal.id.as_str()).unwrap().status, "eligible");
        evolution_cli::cmd_evolution(vec![
            "promote".into(),
            proposal.id.to_string(),
            "--approved-by".into(),
            "tester".into(),
            "--data-dir".into(),
            data.clone(),
        ])
        .unwrap();
        assert_eq!(forge.agents().active_revision("builtin:general").unwrap().revision, 2);
        evolution_cli::cmd_evolution(vec![
            "rollback".into(),
            "--target-kind".into(),
            "agent".into(),
            "--target-id".into(),
            "builtin:general".into(),
            "--approved-by".into(),
            "tester".into(),
            "--data-dir".into(),
            data.clone(),
        ])
        .unwrap();
        assert_eq!(forge.agents().active_revision("builtin:general").unwrap().revision, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn lab_harness_cli_mock_and_command_subjects() {
        let dir = temp_data_dir("lab-cli");
        let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/fixtures/foundation/symbol-exploration");
        let fixture = forge_evaluation::load_independent_fixture(&fixture_dir).unwrap();
        let ws_mock = dir.join("ws-mock");
        let ws_candidate = dir.join("ws-candidate");
        forge_evaluation::prepare_fixture_workspace(&fixture, &ws_mock).unwrap();
        forge_evaluation::prepare_fixture_workspace(&fixture, &ws_candidate).unwrap();

        let mock_code = lab_cli::cmd_lab(vec![
            "harness".into(),
            "--fixture".into(),
            fixture_dir.to_string_lossy().into_owned(),
            "--workspace".into(),
            ws_mock.to_string_lossy().into_owned(),
            "--subject-kind".into(),
            "mock".into(),
            "--id".into(),
            "mock-1".into(),
            "--json".into(),
        ])
        .await
        .unwrap();
        assert_eq!(mock_code, 1, "execution success without workspace fix must not pass acceptance");

        let script = r#"printf '%s' '{"symbol":"OrdersSheet","consumers":["src/screen.ts"],"tests":["src/orders.test.ts"]}' > "{workspace}/context.json""#;
        let candidate_code = lab_cli::cmd_lab(vec![
            "harness".into(),
            "--fixture".into(),
            fixture_dir.to_string_lossy().into_owned(),
            "--workspace".into(),
            ws_candidate.to_string_lossy().into_owned(),
            "--subject-kind".into(),
            "candidate".into(),
            "--program".into(),
            "sh".into(),
            "--arg".into(),
            "-c".into(),
            "--arg".into(),
            script.into(),
            "--id".into(),
            "candidate-1".into(),
            "--json".into(),
        ])
        .await
        .unwrap();
        assert_eq!(candidate_code, 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
