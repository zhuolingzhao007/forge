use crate::USAGE;
use async_trait::async_trait;
use forge_application::default_data_dir;
use forge_context::SkillRegistry;
use forge_domain::*;
use forge_protocol::tools::*;
use forge_runtime::{model_ref, ToolHandler};
use forge_tools::{ApprovalGate, ApprovalRequest, ToolGateway, WritePolicy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) const DEFAULT_RUN_LEASE_TTL_MS: i64 = 30_000;

pub(crate) fn lease_owner() -> String {
    format!("pid:{}", std::process::id())
}

pub(crate) struct LeaseHeartbeat {
    stop: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
    handle: tokio::task::JoinHandle<()>,
}

impl LeaseHeartbeat {
    pub(crate) fn spawn(
        service: forge_application::RecoveryService,
        run_id: String,
        owner: String,
        generation: u64,
        ttl_ms: i64,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_c = stop.clone();
        let lost = Arc::new(AtomicBool::new(false));
        let lost_c = lost.clone();
        let interval = std::time::Duration::from_millis((ttl_ms.max(1000) / 3).max(200) as u64);
        let handle = tokio::spawn(async move {
            let mut last_ok = std::time::Instant::now();
            loop {
                tokio::time::sleep(interval).await;
                if stop_c.load(Ordering::Relaxed) {
                    break;
                }
                match service.renew_lease(&run_id, &owner, generation, ttl_ms) {
                    Ok(true) => {
                        last_ok = std::time::Instant::now();
                    }
                    Ok(false) => {
                        eprintln!("[forge] lease lost for run {run_id} generation {generation}");
                        lost_c.store(true, Ordering::SeqCst);
                        break;
                    }
                    Err(err) => {
                        eprintln!("[forge] lease renewal failed for run {run_id}: {err}");
                        if last_ok.elapsed().as_millis() as i64 >= ttl_ms {
                            eprintln!(
                                "[forge] lease expired after retry window for run {run_id} generation {generation}"
                            );
                            lost_c.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                }
            }
        });
        Self { stop, lost, handle }
    }

    pub(crate) fn lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.abort();
    }
}

impl Drop for LeaseHeartbeat {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub(crate) struct RunResumePayload {
    #[serde(default)]
    pub(crate) workspace: String,
    #[serde(default)]
    pub(crate) provider: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) system_prompt: String,
    #[serde(default)]
    pub(crate) read_only: bool,
    #[serde(default)]
    pub(crate) ask: bool,
    #[serde(default)]
    pub(crate) context_mode: bool,
    #[serde(default)]
    pub(crate) worktree: bool,
    #[serde(default)]
    pub(crate) verify: Option<String>,
    #[serde(default)]
    pub(crate) mission: Option<String>,
    #[serde(default)]
    pub(crate) agent: Option<String>,
    #[serde(default)]
    pub(crate) conversation: Option<String>,
    #[serde(default)]
    pub(crate) prompt: String,
    #[serde(default)]
    pub(crate) base_revision: Option<String>,
    #[serde(default)]
    pub(crate) start_snapshot_id: Option<String>,
    #[serde(default)]
    pub(crate) runtime_bundle_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub(crate) struct TeamResumePayload {
    #[serde(default)]
    pub(crate) workspace: String,
    #[serde(default)]
    pub(crate) plan_path: String,
    #[serde(default)]
    pub(crate) max_agents: usize,
    #[serde(default)]
    pub(crate) resources: HashMap<String, usize>,
    #[serde(default)]
    pub(crate) provider: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) read_only: bool,
    #[serde(default)]
    pub(crate) ask: bool,
    #[serde(default)]
    pub(crate) context_mode: bool,
    #[serde(default)]
    pub(crate) verify: Option<String>,
    #[serde(default)]
    pub(crate) verify_nodes: Option<String>,
    #[serde(default)]
    pub(crate) mission: Option<String>,
    #[serde(default)]
    pub(crate) team: Option<String>,
    #[serde(default)]
    pub(crate) team_instance: Option<String>,
    #[serde(default)]
    pub(crate) base_revision: Option<String>,
    #[serde(default)]
    pub(crate) start_snapshot_id: Option<String>,
}

pub(crate) struct RunArgs {
    pub(crate) workspace: PathBuf,
    pub(crate) workspace_explicit: bool,
    pub(crate) runtime_dir: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) provider: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) system_prompt: String,
    pub(crate) read_only: bool,
    pub(crate) ask: bool,
    pub(crate) context_mode: bool,
    pub(crate) worktree: bool,
    pub(crate) verify: Option<VerificationLevel>,
    pub(crate) resume: Option<String>,
    pub(crate) resume_run: Option<String>,
    pub(crate) mission: Option<String>,
    pub(crate) agent: Option<String>,
    pub(crate) conversation: Option<String>,
    pub(crate) prompt: String,
}

impl RunResumePayload {
    pub(crate) fn from_args(args: &RunArgs) -> Self {
        Self {
            workspace: args.workspace.to_string_lossy().into_owned(),
            provider: args.provider.clone(),
            model: args.model.clone(),
            system_prompt: args.system_prompt.clone(),
            read_only: args.read_only,
            ask: args.ask,
            context_mode: args.context_mode,
            worktree: args.worktree,
            verify: args.verify.map(|v| v.as_str().to_string()),
            mission: args.mission.clone(),
            agent: args.agent.clone(),
            conversation: args.conversation.clone(),
            prompt: args.prompt.clone(),
            base_revision: None,
            start_snapshot_id: None,
            runtime_bundle_id: None,
        }
    }
}

/// Resolve the active Lab runtime bundle for the configured target (default
/// `forge`). Promotion is a pointer switch, so a restarted worker picks up the
/// new Pi runtime without editing the installed runtime directory.
pub(crate) fn resolve_active_runtime_dir(
    forge: &forge_application::Forge,
    fallback: &Path,
) -> PathBuf {
    let target = std::env::var("FORGE_RUNTIME_TARGET").unwrap_or_else(|_| "forge".into());
    if let Ok(Some(bundle)) = forge.lab().active_bundle(&target, "global", "*") {
        if let Some(runtime_dir) = forge_application::bundle_pi_runtime_dir(&bundle.manifest) {
            eprintln!(
                "[forge] active runtime bundle target={} bundle={} version={} dir={}",
                target,
                bundle.id,
                bundle.version,
                runtime_dir.display()
            );
            return runtime_dir;
        }
    }
    fallback.to_path_buf()
}

pub(crate) fn default_runtime_dir() -> PathBuf {
    if let Some(forced) = std::env::var_os("FORGE_RUNTIME_DIR") {
        return PathBuf::from(forced);
    }
    let data_dir = std::env::var_os("FORGE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(forge_application::default_data_dir);
    if data_dir.join("forge.db").is_file() {
        if let Ok(storage) = forge_store::Storage::open(data_dir.join("forge.db")) {
            let lab = forge_application::LabService::new(std::sync::Arc::new(storage), &data_dir);
            if let Ok(Some(bundle)) = lab.active_bundle("forge", "global", "*") {
                if let Some(pi_root) = forge_application::bundle_pi_runtime_dir(&bundle.manifest) {
                    return pi_root;
                }
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../runtime/pi")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("runtime/pi"))
}

pub(crate) fn remembered_model(data_dir: &Path) -> Option<(String, String)> {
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

/// Global UI setting: Context Mode applies to every run/team unless `--context-mode` is passed.
pub(crate) fn remembered_context_mode(data_dir: &Path) -> bool {
    let text = std::fs::read_to_string(data_dir.join("ui-settings.json")).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    value
        .get("contextMode")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Global UI setting: reasoning effort for Pi sessions (`medium` is the Pi default).
pub(crate) fn remembered_thinking_level(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(data_dir.join("ui-settings.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let raw = value.get("thinkingLevel")?.as_str()?;
    matches!(raw, "off" | "minimal" | "low" | "medium" | "high" | "xhigh").then(|| raw.to_string())
}

pub(crate) fn pick_worker_summary<'a>(last: &'a str, all: &'a str, fallback: &'a str) -> &'a str {
    if !last.trim().is_empty() {
        last.trim()
    } else if !all.trim().is_empty() {
        all.trim()
    } else {
        fallback
    }
}

pub(crate) fn completed_without_edits(task: &Task, edit_calls: u32) -> bool {
    task.kind == TaskKind::Implement && !task.scope.write.is_empty() && edit_calls == 0
}

pub(crate) fn apply_submitted_status(status: TaskStatus, submitted: Option<&str>) -> TaskStatus {
    if status != TaskStatus::Succeeded {
        return status;
    }
    match submitted {
        Some("blocked") => TaskStatus::Blocked,
        Some("failed") => TaskStatus::Failed,
        _ => status,
    }
}

pub(crate) struct ExecutionEnvironment {
    pub(crate) config: forge_environment::ProjectConfig,
    pub(crate) references: Option<forge_environment::ReferenceRegistry>,
    pub(crate) supervisor: forge_environment::ProcessSupervisor,
    pub(crate) resources: Arc<forge_environment::ResourceCoordinator>,
}

/// Preflight the workspace and assemble deterministic execution services. Any
/// required reference or invalid declared command fails before a run is created.
pub(crate) fn prepare_execution_environment(
    root: &Path,
    data_dir: &Path,
) -> Result<ExecutionEnvironment, String> {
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
        Some(forge_environment::ReferenceRegistry::from_config(
            root, &config,
        )?)
    };
    let supervisor = forge_environment::ProcessSupervisor::new(Some(data_dir.to_path_buf()));
    let resources = Arc::new(forge_environment::ResourceCoordinator::from_config(
        root.to_path_buf(),
        &config,
    ));
    Ok(ExecutionEnvironment {
        config,
        references,
        supervisor,
        resources,
    })
}

pub(crate) fn resolve_run_model(
    provider: Option<&str>,
    model: Option<&str>,
    data_dir: &Path,
) -> Result<Option<forge_protocol::runtime::ModelRef>, String> {
    resolve_run_model_with_agent(provider, model, data_dir, None)
}

/// Explicit CLI `--provider/--model` wins; otherwise an agent revision's explicit
/// model binding (when present) wins over the remembered UI model.
pub(crate) fn resolve_run_model_with_agent(
    provider: Option<&str>,
    model: Option<&str>,
    data_dir: &Path,
    agent_model: Option<(&str, &str)>,
) -> Result<Option<forge_protocol::runtime::ModelRef>, String> {
    match (provider, model) {
        (Some(p), Some(m)) => Ok(model_ref(p, m)),
        (Some(_), None) | (None, Some(_)) => {
            Err("--provider and --model must be given together".into())
        }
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

pub(crate) fn parse_run_args(raw: Vec<String>) -> Result<RunArgs, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut workspace_explicit = false;
    let mut runtime_dir = default_runtime_dir();
    let mut data_dir = default_data_dir();
    let mut provider = None;
    let mut model = None;
    let mut read_only = false;
    let mut ask = false;
    let mut context_mode = false;
    let mut worktree = false;
    let mut verify = None;
    let mut resume = None;
    let mut resume_run = None;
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
            "--resume-run" => resume_run = Some(next("--resume-run")?),
            "--mission" => mission = Some(next("--mission")?),
            "--agent" => agent = Some(next("--agent")?),
            "--conversation" => conversation = Some(next("--conversation")?),
            "--read-only" => read_only = true,
            "--ask" => ask = true,
            "--context-mode" => context_mode = true,
            "--worktree" => worktree = true,
            "--verify" => {
                let value = next("--verify")?;
                verify = Some(
                    VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?,
                );
            }
            "-h" | "--help" => return Err(USAGE.into()),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => words.push(other.to_string()),
        }
    }
    if read_only && ask {
        return Err("--read-only and --ask are mutually exclusive".into());
    }
    if words.is_empty() && resume_run.is_none() {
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
        context_mode,
        worktree,
        verify,
        resume,
        resume_run,
        mission,
        agent,
        conversation,
        prompt: words.join(" "),
    })
}

pub(crate) struct CliApprovalGate;

#[async_trait]
impl ApprovalGate for CliApprovalGate {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        let summary = request.summary.clone();
        let tool = request.tool.clone();
        eprintln!("\n[approval] {tool}: {summary}\n[approval] allow? [y/N]");
        tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map(|_| ())
                .unwrap_or(());
            matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
        })
        .await
        .unwrap_or(false)
    }
}

pub(crate) struct SharedGateway(pub(crate) Arc<ToolGateway>);

#[async_trait]
impl ToolHandler for SharedGateway {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        self.0.execute(params).await
    }
}

pub(crate) fn event_field<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

pub(crate) fn policy_from_flags(read_only: bool, ask: bool) -> WritePolicy {
    if read_only {
        WritePolicy::Deny
    } else if ask {
        WritePolicy::Ask(Arc::new(CliApprovalGate))
    } else {
        WritePolicy::Allow
    }
}

pub(crate) fn default_resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../resources")
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from("resources"))
        })
}

pub(crate) fn load_skill_registry(data_dir: &Path) -> Result<SkillRegistry, String> {
    load_skill_registry_for_project(data_dir, None)
}

pub(crate) fn load_skill_registry_for_project(
    data_dir: &Path,
    project_id: Option<&str>,
) -> Result<SkillRegistry, String> {
    let mut registry = SkillRegistry::load_dir(&default_resources_dir().join("skills"))?;
    let mut overlays: Vec<SkillRegistry> =
        vec![SkillRegistry::load_dir(&data_dir.join("skills")).unwrap_or_default()];
    if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
        if pid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            overlays.push(
                SkillRegistry::load_dir(&data_dir.join("project_skills").join(pid))
                    .unwrap_or_default(),
            );
        }
    }
    for overlay in overlays {
        for skill in overlay.skills {
            if let Some(existing) = registry.skills.iter_mut().find(|s| s.id == skill.id) {
                *existing = skill;
            } else {
                registry.skills.push(skill);
            }
        }
    }
    Ok(registry)
}
