use super::*;

#[derive(Debug, Deserialize)]
pub(crate) struct PlanFile {
    pub(crate) tasks: Vec<PlanTask>,
    #[serde(default)]
    pub(crate) contracts: Vec<forge_intelligence::PlanContract>,
}

pub(crate) fn default_isolation() -> String {
    "layerfs".into()
}

/// Unified team workspace isolation: `layerfs` (default, replaces git worktree) or
/// explicit `shared`. Legacy `worktree` plans are routed through LayerFS.
pub(crate) fn normalize_isolation(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "layerfs" | "layer-fs" | "worktree" => Ok("layerfs".into()),
        "shared" => Ok("shared".into()),
        other => Err(format!(
            "unsupported isolation '{other}' (expected layerfs or shared)"
        )),
    }
}

/// Shift-left per-task verification: runs in the task workspace before merge/finalize.
/// Returns Ok(None) when passed or no checks were discovered, Ok(Some(feedback)) on failure.
pub(crate) async fn shift_left_verify(
    engine: &forge_verification::VerificationEngine,
    workspace: &Path,
    level: VerificationLevel,
    changed: &[String],
    project_id: &str,
    run_id: &str,
) -> Result<Option<String>, String> {
    let plan = engine
        .plan(workspace, level, changed)
        .map_err(|e| e.to_string())?;
    if plan.checks.is_empty() {
        return Ok(None);
    }
    match engine
        .execute(workspace, &plan, Some(project_id), Some(run_id))
        .await
    {
        Ok(res) if res.outcome == VerificationOutcome::Passed => Ok(None),
        Ok(res) => {
            let feedback = res
                .feedback
                .as_ref()
                .map(|f| f.format_for_prompt())
                .unwrap_or_else(|| res.outcome.as_str().to_string());
            Ok(Some(format!(
                "shift-left verification {} failed: {feedback}",
                level.as_str()
            )))
        }
        Err(err) => Err(err.to_string()),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PlanTask {
    pub(crate) id: String,
    pub(crate) objective: String,
    #[serde(default)]
    pub(crate) depends_on: Vec<String>,
    #[serde(default)]
    pub(crate) kind: Option<String>,
    #[serde(default)]
    pub(crate) skills: Vec<String>,
    #[serde(default)]
    pub(crate) write_scope: Vec<String>,
    #[serde(default)]
    pub(crate) resources: Vec<String>,
    #[serde(default = "default_isolation")]
    pub(crate) isolation: String,
    #[serde(default)]
    pub(crate) consumes: Vec<String>,
    #[serde(default)]
    pub(crate) affinity: Option<String>,
    #[serde(default)]
    pub(crate) acceptance: Vec<String>,
    #[serde(default)]
    pub(crate) agent: Option<String>,
}

pub(crate) fn plan_performance_lint(graph: &TaskGraph, plan: &PlanFile) -> Vec<String> {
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
            warnings.push(format!(
                "task {} is an implement task without a write scope",
                task.id
            ));
        }
    }
    let _ = plan;
    warnings
}

pub(crate) fn record_model_usage(
    storage: &Arc<forge_store::Storage>,
    run_id: &str,
    task_id: Option<&str>,
    params: &Value,
) {
    let Some(timing) = params.get("timing") else {
        return;
    };
    let total_ms = timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
    let started_at_ms = timing
        .get("startedAt")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            timing
                .get("startedAt")
                .and_then(|v| v.as_i64())
                .map(|v| v.max(0) as u64)
        })
        .unwrap_or_else(|| (now_millis() as u64).saturating_sub(total_ms));
    let mut attrs = timing.clone();
    attrs["sessionId"] = json!(event_field_value(params, "sessionId"));
    attrs["invocationId"] = json!(event_field_value(params, "invocationId"));
    if let Some(usage) = params.get("usage") {
        attrs["usage"] = usage.clone();
    }
    forge_observability::record_model_span(
        storage,
        run_id,
        task_id,
        started_at_ms,
        total_ms,
        attrs,
    );
}

pub(crate) fn event_field_value<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

pub(crate) fn looks_like_uuid(value: &str) -> bool {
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
pub(crate) fn is_run_analytics_invocation(rest: &[String]) -> bool {
    let Some(sub) = rest.first().map(|s| s.as_str()) else {
        return false;
    };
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

pub(crate) fn model_tier_for_kind(kind: &str) -> forge_intelligence::ModelTier {
    forge_intelligence::ModelRouter::tier_for_kind(kind)
}

pub(crate) fn build_model_router(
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

pub(crate) fn record_model_observation(
    router: &Arc<std::sync::Mutex<forge_intelligence::ModelRouter>>,
    candidate: Option<&forge_intelligence::ModelCandidate>,
    params: &Value,
) {
    let Some(candidate) = candidate else { return };
    let Some(timing) = params.get("timing") else {
        return;
    };
    let stop_reason = timing
        .get("stopReason")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let observation = forge_intelligence::ModelObservation {
        success: !matches!(stop_reason, "error" | "aborted"),
        latency_ms: timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0),
        input_tokens: timing
            .get("inputTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        output_tokens: timing
            .get("outputTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        cache_read_tokens: timing
            .get("cacheReadTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        cache_write_tokens: timing
            .get("cacheWriteTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        retry: stop_reason == "error",
        error: timing
            .get("stopReason")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    };
    if let Ok(mut guard) = router.lock() {
        guard.record(candidate, &observation);
    }
}

pub(crate) fn progress_policy(
    config: &forge_environment::ProgressConfig,
) -> forge_intelligence::ProgressPolicy {
    forge_intelligence::ProgressPolicy {
        max_identical_probes: config.max_identical_probes,
        max_repeated_failures: config.max_repeated_failures,
        warn_requests_without_edit: config.warn_requests_without_edit,
        intervene_requests_without_edit: config.intervene_requests_without_edit,
    }
}

pub(crate) fn worker_pool_policy(
    config: &forge_environment::ExecutionConfig,
) -> forge_intelligence::ReusePolicy {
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

pub(crate) struct TeamArgs {
    pub(crate) workspace: PathBuf,
    pub(crate) runtime_dir: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) plan_path: PathBuf,
    pub(crate) resume_run: Option<String>,
    pub(crate) max_agents: usize,
    pub(crate) resources: HashMap<String, usize>,
    pub(crate) provider: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) read_only: bool,
    pub(crate) ask: bool,
    pub(crate) context_mode: bool,
    pub(crate) verify: Option<VerificationLevel>,
    pub(crate) verify_nodes: Option<VerificationLevel>,
    pub(crate) mission: Option<String>,
    pub(crate) team: Option<String>,
    pub(crate) team_instance: Option<String>,
}

pub(crate) fn parse_team_args(raw: Vec<String>) -> Result<TeamArgs, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut runtime_dir = default_runtime_dir();
    let mut data_dir = default_data_dir();
    let mut plan_path = None;
    let mut resume_run = None;
    let mut max_agents = 4usize;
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
    let mut context_mode = false;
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
            "--resume-run" => resume_run = Some(next("--resume-run")?),
            "--max-agents" => {
                max_agents = next("--max-agents")?
                    .parse()
                    .map_err(|_| "invalid --max-agents".to_string())?
            }
            "--resource" => {
                let value = next("--resource")?;
                let (key, cap) = value.split_once('=').ok_or("--resource expects KEY=CAP")?;
                resources.insert(
                    key.to_string(),
                    cap.parse().map_err(|_| "invalid resource capacity")?,
                );
            }
            "--provider" => provider = Some(next("--provider")?),
            "--model" => model = Some(next("--model")?),
            "--read-only" => read_only = true,
            "--ask" => ask = true,
            "--context-mode" => context_mode = true,
            "--mission" => mission = Some(next("--mission")?),
            "--team" => team = Some(next("--team")?),
            "--team-instance" => team_instance = Some(next("--team-instance")?),
            "--verify-nodes" => {
                let value = next("--verify-nodes")?;
                verify_nodes = Some(
                    VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?,
                );
            }
            "--verify" => {
                let value = next("--verify")?;
                verify = Some(
                    VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?,
                );
            }
            other => return Err(format!("unknown team option: {other}")),
        }
    }
    if read_only && ask {
        return Err("--read-only and --ask are mutually exclusive".into());
    }
    let plan_path = match (plan_path, &resume_run) {
        (Some(path), _) => path,
        (None, Some(_)) => PathBuf::new(),
        (None, None) => return Err("team requires --plan FILE".into()),
    };
    Ok(TeamArgs {
        workspace,
        runtime_dir,
        data_dir,
        plan_path,
        resume_run,
        max_agents: max_agents.max(1),
        resources,
        provider,
        model,
        read_only,
        ask,
        context_mode,
        verify,
        verify_nodes,
        mission,
        team,
        team_instance,
    })
}

impl TeamResumePayload {
    pub(crate) fn from_args(args: &TeamArgs) -> Self {
        Self {
            workspace: args.workspace.to_string_lossy().into_owned(),
            plan_path: args.plan_path.to_string_lossy().into_owned(),
            max_agents: args.max_agents,
            resources: args.resources.clone(),
            provider: args.provider.clone(),
            model: args.model.clone(),
            read_only: args.read_only,
            ask: args.ask,
            context_mode: args.context_mode,
            verify: args.verify.map(|v| v.as_str().to_string()),
            verify_nodes: args.verify_nodes.map(|v| v.as_str().to_string()),
            mission: args.mission.clone(),
            team: args.team.clone(),
            team_instance: args.team_instance.clone(),
            base_revision: None,
            start_snapshot_id: None,
        }
    }
}

/// Keep persisted terminal task states when rebuilding a resumed team graph;
/// interrupted/failed tasks are reset to Pending so only incomplete work runs.
pub(crate) fn apply_persisted_task_statuses(
    graph: &mut TaskGraph,
    persisted: &HashMap<String, String>,
) {
    for task in graph.tasks.values_mut() {
        if let Some(status) = persisted.get(task.id.as_str()) {
            task.status = match status.as_str() {
                "succeeded" => TaskStatus::Succeeded,
                "skipped" => TaskStatus::Skipped,
                _ => TaskStatus::Pending,
            };
        }
    }
}

/// Persists task status transitions and marks an interrupted task failed on drop.
pub(crate) struct TaskPersistence {
    storage: Arc<forge_store::Storage>,
    task: Task,
    persisted: bool,
}

impl TaskPersistence {
    pub(crate) fn start(storage: Arc<forge_store::Storage>, task: &Task) -> Result<Self, String> {
        let mut current = task.clone();
        current.status = TaskStatus::Running;
        current.revision = current.revision.saturating_add(1);
        storage
            .save_task(&current)
            .map_err(|err| format!("save running task {} (stage=running): {err}", task.id))?;
        Ok(Self {
            storage,
            task: current,
            persisted: false,
        })
    }

    pub(crate) fn finish(&mut self, status: TaskStatus) -> Result<(), String> {
        let mut current = self.task.clone();
        current.status = status;
        current.revision = current.revision.saturating_add(1);
        let saved = self
            .storage
            .save_task_if_revision(&current, self.task.revision)
            .map_err(|err| {
                format!(
                    "save terminal task {} (stage=terminal, status={}): {err}",
                    current.id,
                    status.as_str()
                )
            })?;
        if !saved {
            return Err(format!(
                "save terminal task {} (stage=terminal, status={}): revision changed from {}",
                current.id,
                status.as_str(),
                self.task.revision
            ));
        }
        self.task = current;
        self.persisted = true;
        Ok(())
    }
}

impl Drop for TaskPersistence {
    fn drop(&mut self) {
        if !self.persisted {
            let mut current = self.task.clone();
            current.status = TaskStatus::Failed;
            current.revision = current.revision.saturating_add(1);
            match self
                .storage
                .save_task_if_revision(&current, self.task.revision)
            {
                Ok(true) => {}
                Ok(false) => eprintln!(
                    "[team][{}] drop fallback skipped: task revision changed from {}",
                    current.id, self.task.revision
                ),
                Err(err) => eprintln!(
                    "[team][{}] drop fallback failed to persist failed state: {err}",
                    current.id
                ),
            }
        }
    }
}

pub(crate) fn finish_task_status(
    persistence: &mut TaskPersistence,
    status: TaskStatus,
) -> TaskStatus {
    match persistence.finish(status) {
        Ok(()) => status,
        Err(err) => {
            eprintln!("[team] {err}");
            TaskStatus::Failed
        }
    }
}

pub(crate) fn task_kind(raw: Option<&str>) -> TaskKind {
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
pub(crate) struct AgentRunContext {
    pub(crate) agent_id: String,
    pub(crate) agent_revision: u64,
    pub(crate) content_hash: String,
    pub(crate) instance_id: Option<String>,
    pub(crate) display_name: String,
    pub(crate) instructions: String,
    pub(crate) model_provider: Option<String>,
    pub(crate) model_model: Option<String>,
    pub(crate) tools: Vec<String>,
    pub(crate) capabilities: Vec<String>,
    pub(crate) skills: Vec<String>,
}

pub(crate) fn agent_run_context(
    revision: &AgentRevision,
    instance_id: Option<String>,
) -> AgentRunContext {
    let resolution = forge_application::resolve_agent_tools(revision, TOOL_NAMES);
    for warning in &resolution.warnings {
        eprintln!("[team] agent {} tool warning: {warning}", revision.agent_id);
    }
    let (model_provider, model_model) = match (
        &revision.model_policy.provider,
        &revision.model_policy.model,
    ) {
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
        capabilities: revision
            .capabilities
            .iter()
            .map(|c| c.capability.clone())
            .collect(),
        skills: revision.skills.all(),
    }
}

pub(crate) fn load_team_member_contexts(
    service: &forge_application::TeamService,
    instance_id: &str,
    contexts: &mut HashMap<String, AgentRunContext>,
    order: &mut Vec<String>,
) -> Result<(), String> {
    let pairs = service
        .member_revisions(instance_id)
        .map_err(|e| e.to_string())?;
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

pub(crate) fn choose_member_for_task(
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
        let Some(ctx) = contexts.get(key) else {
            continue;
        };
        let mut score: i64 = 0;
        for token in &tokens {
            if ctx
                .capabilities
                .iter()
                .any(|c| c.to_ascii_lowercase().contains(token.as_str()))
            {
                score += 3;
            }
            if ctx.skills.iter().any(|s| {
                s.to_ascii_lowercase() == *token || s.to_ascii_lowercase().contains(token.as_str())
            }) {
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
        if best
            .as_ref()
            .map(|(best_score, _)| score > *best_score)
            .unwrap_or(true)
        {
            best = Some((score, ctx.clone()));
        }
    }
    best.map(|(_, ctx)| ctx)
}
