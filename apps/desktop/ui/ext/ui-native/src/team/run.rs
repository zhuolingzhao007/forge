use super::*;
use forge_knowledge::MemoryBriefOptions;
use super::plan::*;
use super::live::*;

pub(crate) async fn run_team_background(
    forge: Arc<Forge>,
    data_dir: PathBuf,
    project_id: String,
    run_id: String,
    root: PathBuf,
    spec: PlanSpec,
    graph: TaskGraph,
    local_to_internal: HashMap<String, String>,
    acceptance_map: HashMap<String, Vec<String>>,
    task_agents: HashMap<String, forge_domain::AgentRevision>,
    task_models: HashMap<String, Option<(String, String)>>,
    task_contracts: HashMap<String, Vec<String>>,
    task_contract_ids: HashMap<String, Vec<String>>,
    start_snapshot: Option<forge_domain::ProjectSnapshot>,
    max_agents: usize,
    resources_caps: HashMap<String, usize>,
    verify_level: Option<VerificationLevel>,
    verify_nodes: Option<VerificationLevel>,
    model: Option<(String, String)>,
    started_at: i64,
    context_mode: bool,
    policy_mode: String,
    thinking_level: String,
    team_suffix: String,
    team_images: Vec<PromptImage>,
    mut lease_guard: forge_application::RunLeaseGuard,
) {
    let generation = lease_guard.generation();
    let owner = lease_guard.owner().to_string();
    let recovery = forge.recovery();
    let heartbeat_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let heartbeat_stop_c = heartbeat_stop.clone();
    let heartbeat_recovery = recovery.clone();
    let heartbeat_run = run_id.clone();
    let heartbeat_owner = owner.clone();
    let heartbeat_task = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            if heartbeat_stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            match heartbeat_recovery.renew_lease(&heartbeat_run, &heartbeat_owner, generation, 30_000) {
                Ok(true) => {}
                Ok(false) => break,
                Err(err) => eprintln!("[team] lease renewal failed for run {heartbeat_run}: {err}"),
            }
        }
    });
    let runtime = match shared_runtime(&data_dir).await {
        Ok(rt) => rt,
        Err(err) => {
            finalize_team_failure(&forge, &run_id, &err, started_at).await;
            let _ = recovery.finish(
                &run_id,
                Some(generation),
                "failed",
                "failed",
                &json!({"error": err, "source": "desktop"}),
            );
            heartbeat_stop.store(true, std::sync::atomic::Ordering::Relaxed);
            heartbeat_task.abort();
            lease_guard.release();
            remove_active_team(&root);
            return;
        }
    };
    let uses_layerfs = spec.tasks.iter().any(|t| t.isolation == "layerfs");
    let layerfs_run: Option<Arc<forge_workspace::LayerFsRun>> = if uses_layerfs {
        let started = match forge_workspace::LayerFsConfig::for_data_dir(&data_dir) {
            Ok(cfg) => {
                forge_workspace::LayerFsRun::start(cfg, forge.storage.clone(), &data_dir, &project_id, &root, &run_id)
                    .await
            }
            Err(err) => Err(err),
        };
        match started {
            Ok(run) => Some(Arc::new(run)),
            Err(err) => {
                finalize_team_failure(&forge, &run_id, &format!("LayerFS 工作区启动失败: {err}"), started_at).await;
                let _ = recovery.finish(
                    &run_id,
                    Some(generation),
                    "failed",
                    "failed",
                    &json!({"error": err.to_string(), "source": "desktop"}),
                );
                heartbeat_stop.store(true, std::sync::atomic::Ordering::Relaxed);
                heartbeat_task.abort();
                lease_guard.release();
                remove_active_team(&root);
                return;
            }
        }
    } else {
        None
    };
    let layerfs_run_exec = layerfs_run.clone();
    let internal_to_local: Arc<HashMap<String, String>> = Arc::new(
        local_to_internal
            .iter()
            .map(|(local, internal)| (internal.clone(), local.clone()))
            .collect(),
    );
    let plan_objective = spec.objective.clone();
    let acceptance_map = Arc::new(acceptance_map);
    let task_agents = Arc::new(task_agents);
    let task_models = Arc::new(task_models);
    let task_contracts = Arc::new(task_contracts);
    let task_contract_ids = Arc::new(task_contract_ids);
    let worker_pool = Arc::new(Mutex::new(forge_intelligence::WorkerPool::new(
        max_agents.max(1),
        forge_intelligence::ReusePolicy::default(),
    )));
    let live_sessions: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let worker_pool_exec = worker_pool.clone();
    let live_sessions_exec = live_sessions.clone();
    let final_internal_to_local = internal_to_local.clone();
    let forge_c = forge.clone();
    let data_dir_c = data_dir.clone();
    let run_id_c = run_id.clone();
    let root_c = root.clone();
    let runtime_c = runtime.clone();
    let project_id_c = project_id.clone();
    let model_c = model.clone();
    let context_mode_c = context_mode;
    let policy_mode_c = policy_mode;
    let thinking_level_c = thinking_level;
    let team_suffix_c = team_suffix;
    let team_images_c = team_images;
    let executor: Arc<dyn TaskExecutor> = Arc::new(AsyncFnExecutor(move |task: Task| {
        let forge = forge_c.clone();
        let data_dir = data_dir_c.clone();
        let run_id = run_id_c.clone();
        let root = root_c.clone();
        let runtime = runtime_c.clone();
        let internal_to_local = internal_to_local.clone();
        let local_id = internal_to_local
            .get(task.id.as_str())
            .cloned()
            .unwrap_or_else(|| task.id.to_string());
        let acceptance = acceptance_map.get(task.id.as_str()).cloned().unwrap_or_default();
        let contracts = task_contracts.get(task.id.as_str()).cloned().unwrap_or_default();
        let contract_ids = task_contract_ids.get(task.id.as_str()).cloned().unwrap_or_default();
        let agent = task_agents.get(task.id.as_str()).cloned();
        let task_model = task_models
            .get(task.id.as_str())
            .cloned()
            .flatten()
            .or_else(|| model_c.clone());
        let plan_objective = plan_objective.clone();
        let policy_mode = policy_mode_c.clone();
        let thinking_level = thinking_level_c.clone();
        let team_suffix = team_suffix_c.clone();
        let team_images = team_images_c.clone();
        let project_id = project_id_c.clone();
        let context_mode = context_mode_c;
        let worker_pool_c = worker_pool_exec.clone();
        let live_sessions_c = live_sessions_exec.clone();
        let layerfs_run = layerfs_run_exec.clone();
        let verify_nodes = verify_nodes;
        async move {
            let task_id_str = task.id.to_string();
            let mut attempt_no = 0u32;
            let mut feedback: Option<String> = None;
            loop {
                attempt_no += 1;
                let attempt_started = now_ms();
                let status = execute_team_task(
                    forge.clone(),
                    data_dir.clone(),
                    run_id.clone(),
                    root.clone(),
                    runtime.clone(),
                    task.clone(),
                    local_id.clone(),
                    acceptance.clone(),
                    contracts.clone(),
                    contract_ids.clone(),
                    agent.clone(),
                    plan_objective.clone(),
                    task_model.clone(),
                    policy_mode.clone(),
                    project_id.clone(),
                    context_mode,
                    thinking_level.clone(),
                    team_suffix.clone(),
                    team_images.clone(),
                    worker_pool_c.clone(),
                    live_sessions_c.clone(),
                    layerfs_run.clone(),
                    verify_nodes,
                    feedback.clone(),
                )
                .await;
                let error_text = read_team_task(&run_id, task_id_str.as_str()).and_then(|t| t.error);
                let attempt = forge_domain::Attempt {
                    id: forge_domain::AttemptId::new(),
                    task_id: task.id.clone(),
                    number: attempt_no,
                    session_id: Some(forge_domain::SessionId::from(format!("task-{task_id_str}").as_str())),
                    workspace_id: None,
                    status: attempt_status_for(status),
                    input_revision: None,
                    result_json: Some(json!({"status": status.as_str(), "error": error_text}).to_string()),
                    started_at: attempt_started,
                    finished_at: Some(now_ms()),
                };
                if let Err(err) = forge.storage.insert_attempt(&attempt) {
                    eprintln!("[team][{task_id_str}] failed to record attempt {attempt_no}: {err}");
                }
                if status != TaskStatus::Failed
                    || attempt_no >= 2
                    || is_cancelled(&run_id)
                    || (task.kind == TaskKind::Verify && task.profile == "verification")
                {
                    return status;
                }
                let reason = error_text.unwrap_or_else(|| "unknown failure".into());
                eprintln!("[team][{task_id_str}] retrying after failure: {reason}");
                feedback = Some(format!(
                    "Retry after a failed attempt. Failure reason: {reason}. Inspect the workspace state and complete the task; do not repeat the same failing approach."
                ));
            }
        }
    }));

    let (scheduler, actor) = SchedulerHandle::spawn();
    let actor_task = tokio::spawn(actor.run());
    let submitted = scheduler
        .submit(
            graph,
            SchedulerConfig { max_concurrent: max_agents, resources: resources_caps },
            executor,
        )
        .await;
    scheduler.shutdown().await;
    let _ = actor_task.await;

    let final_graph = match submitted {
        Ok(graph) => graph,
        Err(err) => {
            finalize_team_failure(&forge, &run_id, &err, started_at).await;
            let _ = recovery.finish(
                &run_id,
                Some(generation),
                "failed",
                "failed",
                &json!({"error": err, "source": "desktop"}),
            );
            heartbeat_stop.store(true, std::sync::atomic::Ordering::Relaxed);
            heartbeat_task.abort();
            lease_guard.release();
            remove_active_team(&root);
            return;
        }
    };

    {
        let sessions: Vec<String> = live_sessions
            .lock()
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        for session_id in sessions {
            let _ = runtime.close_session(&session_id).await;
        }
        if let Ok(mut s) = live_sessions.lock() {
            s.clear();
        }
    }

    let cancelled = is_cancelled(&run_id);
    let mut failures: Vec<Value> = Vec::new();
    for task in final_graph.tasks.values() {
        let _ = forge.storage.save_task(task);
        let status_str = task.status.as_str().to_string();
        update_team_task(&run_id, task.id.as_str(), |live| {
            live.status = status_str.clone();
            if task.status != TaskStatus::Running {
                if live.finished_at.is_none() && live.started_at.is_some() {
                    live.finished_at = Some(now_ms());
                }
                if task.status == TaskStatus::Blocked && live.error.is_none() {
                    live.error = Some("依赖的任务未成功，已阻塞".into());
                }
            }
            live.pending_approvals.clear();
            live.pending_question = None;
        });
        if task.status != TaskStatus::Succeeded {
            let local_id = final_internal_to_local
                .get(task.id.as_str())
                .cloned()
                .unwrap_or_else(|| task.id.to_string());
            let error = read_team_task(&run_id, task.id.as_str())
                .and_then(|t| t.error)
                .unwrap_or_default();
            failures.push(json!({
                "localId": local_id,
                "taskId": task.id.as_str(),
                "status": task.status.as_str(),
                "error": error,
            }));
        }
    }

    if let Some(run) = layerfs_run.as_ref() {
        match run.finish().await {
            Ok(summary) => {
                eprintln!(
                    "[team] layerfs published={:?} copied={} files={}",
                    summary.published_commit,
                    summary.copied,
                    summary.changed_paths.join(",")
                );
            }
            Err(err) => {
                eprintln!("[team] layerfs finish failed: {err}");
                failures.push(json!({
                    "localId": "layerfs",
                    "taskId": "",
                    "status": "failed",
                    "error": format!("LayerFS 收尾失败: {err}"),
                }));
            }
        }
    }
    let mut final_status = if cancelled {
        "cancelled".to_string()
    } else if failures.is_empty() {
        "completed".to_string()
    } else {
        "failed".to_string()
    };
    let mut live_status = final_status.clone();
    let mut verification_item: Option<Value> = None;

    if !cancelled && failures.is_empty() {
        if let Some(level) = verify_level {
            update_team(&run_id, |team| team.status = "verifying".into());
            if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
                let _ = forge.runs.transition(&mut run, RunStatus::Verifying);
            }
            match run_team_verification(&forge, &root, level, &project_id, &run_id).await {
                Ok((passed, item)) => {
                    verification_item = Some(item.clone());
                    update_team(&run_id, |team| team.verification = Some(item));
                    if !passed {
                        failures.push(json!({
                            "localId": "verification",
                            "taskId": "",
                            "status": "failed",
                            "error": format!("{} 验证未通过", level.as_str()),
                        }));
                    }
                }
                Err(err) => {
                    failures.push(json!({
                        "localId": "verification",
                        "taskId": "",
                        "status": "failed",
                        "error": err,
                    }));
                }
            }
            final_status = if failures.is_empty() { "completed".into() } else { "failed".into() };
            live_status = final_status.clone();
        }
    }

    let finished_at = now_ms();
    let duration_ms = (finished_at - started_at).max(0) as u64;
    let model_label = team_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&run_id).map(|t| t.model.clone()))
        .unwrap_or_default();
    let error_summary = if cancelled {
        Some("团队任务已取消".into())
    } else if final_status == "failed" {
        Some(format!("{} 个任务未完成", failures.len()))
    } else {
        None
    };
    // Persist the terminal run state and result event BEFORE flipping the live team to
    // running=false, so the UI's poll → /events call cannot observe a half-finished run.
    let run_status = match final_status.as_str() {
        "completed" => RunStatus::Completed,
        "cancelled" => RunStatus::Cancelled,
        _ => RunStatus::Failed,
    };
    if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
        let _ = forge.runs.transition(&mut run, run_status);
    }
    let _ = forge.knowledge().complete_evolution(&run_id);
    if let Err(err) = forge.observe_run(&run_id) {
        eprintln!("[team] observation collection unavailable for {run_id}: {err}");
    }
    let change_set = if let Some(start) = &start_snapshot {
        let object_store = forge_artifacts::ObjectStore::new(&data_dir, forge.storage.clone());
        capture_team_change_set(&forge.storage, &object_store, &project_id, &run_id, start, &root)
    } else {
        None
    };
    let result_payload = json!({
        "status": final_status,
        "durationMs": duration_ms,
        "failures": failures.clone(),
        "error": error_summary.clone(),
        "verification": verification_item,
        "model": model_label.clone(),
        "changeSet": change_set.clone(),
    });
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.clone()),
        run_id: Some(run_id.clone()),
        task_id: None,
        attempt_id: None,
        event_type: "team.result".into(),
        payload_json: result_payload.to_string(),
    });
    update_team(&run_id, |team| {
        team.running = false;
        team.status = live_status.clone();
        team.finished_at = Some(finished_at);
        team.duration_ms = duration_ms;
        team.failures = failures.clone();
        team.error = error_summary.clone();
        team.change_set = change_set.clone();
        if model_label != "" {
            team.model = model_label.clone();
        }
    });
    release_approvals_for_run(&run_id);
    release_questions_for_run(&run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(&run_id);
    }
    if let Err(err) = recovery.finish(
        &run_id,
        Some(generation),
        &final_status,
        &final_status,
        &json!({"failures": failures.len(), "source": "desktop"}),
    ) {
        eprintln!("[team] failed to record resume completion: {err}");
    }
    heartbeat_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    heartbeat_task.abort();
    lease_guard.release();
    remove_active_team(&root);
}

pub(crate) async fn finalize_team_failure(forge: &Arc<Forge>, run_id: &str, err: &str, started_at: i64) {
    let finished_at = now_ms();
    let duration_ms = (finished_at - started_at).max(0) as u64;
    update_team(run_id, |team| {
        team.running = false;
        team.status = "failed".into();
        team.finished_at = Some(finished_at);
        team.duration_ms = duration_ms;
        team.error = Some(err.to_string());
        team.tasks.iter_mut().for_each(|t| {
            if t.status == "pending" || t.status == "running" || t.status == "waiting_approval" {
                t.status = "failed".into();
                if t.error.is_none() {
                    t.error = Some(err.to_string());
                }
            }
            t.pending_approvals.clear();
            t.pending_question = None;
        });
    });
    if let Ok(Some(mut run)) = forge.storage.get_run(run_id) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
    }
    eprintln!("[team] run {run_id} failed: {err}");
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(run_id);
    }
    release_approvals_for_run(run_id);
    release_questions_for_run(run_id);
}

async fn run_shift_left_verify(
    forge: &Arc<Forge>,
    workspace: &Path,
    level: VerificationLevel,
    changed: &[String],
    project_id: &str,
    run_id: &str,
) -> Result<Option<String>, String> {
    let engine = (*forge.verification).clone();
    let plan = engine.plan(workspace, level, changed).map_err(|e| e.to_string())?;
    if plan.checks.is_empty() {
        return Ok(None);
    }
    match engine.execute(workspace, &plan, Some(project_id), Some(run_id)).await {
        Ok(res) if res.outcome.as_str() == "passed" => Ok(None),
        Ok(res) => {
            let feedback = res
                .feedback
                .as_ref()
                .map(|f| f.format_for_prompt())
                .unwrap_or_else(|| res.outcome.as_str().to_string());
            Ok(Some(format!("验证 {} 未通过: {}", level.as_str(), feedback)))
        }
        Err(err) => Err(err.to_string()),
    }
}

/// Runs one worker task through its own Pi session and tool gateway.
pub(crate) async fn execute_team_task(
    forge: Arc<Forge>,
    data_dir: PathBuf,
    run_id: String,
    root: PathBuf,
    runtime: Arc<PiRuntime>,
    task: Task,
    local_id: String,
    acceptance: Vec<String>,
    contracts: Vec<String>,
    contract_ids: Vec<String>,
    agent: Option<forge_domain::AgentRevision>,
    plan_objective: String,
    model: Option<(String, String)>,
    policy_mode: String,
    project_id: String,
    context_mode: bool,
    thinking_level: String,
    team_suffix: String,
    team_images: Vec<PromptImage>,
    worker_pool: Arc<Mutex<forge_intelligence::WorkerPool>>,
    live_sessions: Arc<Mutex<HashSet<String>>>,
    layerfs_run: Option<Arc<forge_workspace::LayerFsRun>>,
    verify_nodes: Option<VerificationLevel>,
    retry_feedback: Option<String>,
) -> TaskStatus {
    let task_id = task.id.to_string();
    let agent_id = agent.as_ref().map(|r| r.agent_id.to_string());
    let started_at = now_ms();
    if is_cancelled(&run_id) {
        finalize_team_task(
            &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Cancelled,
            Some("已取消".into()), Vec::new(), Vec::new(), started_at, started_at,
        );
        return TaskStatus::Cancelled;
    }
    update_team_task(&run_id, &task_id, |live| {
        live.status = "running".into();
        live.started_at = Some(started_at);
        live.error = None;
    });
    let mut running_task = task.clone();
    running_task.status = TaskStatus::Running;
    let _ = forge.storage.save_task(&running_task);
    if let Err(err) = forge.recovery().checkpoint(
        &run_id,
        None,
        "task_started",
        Some(task_id.as_str()),
        None,
        None,
        &json!({"source": "desktop"}),
    ) {
        eprintln!("[team][{task_id}] checkpoint failed: {err}");
    }
    append_task_event(
        &forge,
        &project_id,
        &run_id,
        &task_id,
        json!({"taskId": task_id, "localId": local_id, "status": "running", "startedAt": started_at}),
    );

    if task.kind == TaskKind::Verify && task.profile == "verification" {
        let level = task
            .skills
            .iter()
            .find_map(|s| s.strip_prefix("verify:").and_then(VerificationLevel::parse))
            .unwrap_or(VerificationLevel::L2);
        // Fork the integration branch so the check sees changes merged by upstream
        // LayerFS tasks instead of the stale main workspace.
        let verify_ws = if task.isolation == "layerfs" {
            match layerfs_run.as_ref() {
                Some(run) => match run.fork_task(&task_id, &local_id).await {
                    Ok(ws) => Some(ws),
                    Err(err) => {
                        let now = now_ms();
                        finalize_team_task(
                            &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                            Some(format!("准备验证工作区失败: {err}")), Vec::new(), Vec::new(), started_at, now,
                        );
                        return TaskStatus::Failed;
                    }
                },
                None => None,
            }
        } else {
            None
        };
        let verify_root = verify_ws.as_ref().map(|ws| ws.path.clone()).unwrap_or_else(|| root.clone());
        let engine = (*forge.verification).clone();
        let (outcome, error) = match engine.plan(&verify_root, level, &[]) {
            Ok(plan) => match engine
                .execute(&verify_root, &plan, Some(project_id.as_str()), Some(run_id.as_str()))
                .await
            {
                Ok(res) if res.outcome.as_str() == "passed" => (TaskStatus::Succeeded, None),
                Ok(res) => {
                    let feedback = res
                        .feedback
                        .as_ref()
                        .map(|f| f.format_for_prompt())
                        .unwrap_or_else(|| res.outcome.as_str().to_string());
                    (
                        TaskStatus::Failed,
                        Some(format!("验证 {} 未通过: {}", level.as_str(), feedback)),
                    )
                }
                Err(err) => (TaskStatus::Failed, Some(format!("验证执行失败: {err}"))),
            },
            Err(err) => (TaskStatus::Failed, Some(format!("验证计划失败: {err}"))),
        };
        if let (Some(ws), Some(run)) = (&verify_ws, layerfs_run.as_ref()) {
            run.abort_task(ws).await;
        }
        let finished_at = now_ms();
        finalize_team_task(
            &forge, &project_id, &run_id, &task_id, &local_id, &task, outcome, error, Vec::new(),
            Vec::new(), started_at, finished_at,
        );
        return outcome;
    }

    let policy = match policy_mode.as_str() {
        "readonly" => WritePolicy::Deny,
        "ask" => WritePolicy::Ask(Arc::new(UiApprovalGate {
            run_id: run_id.clone(),
            task_id: Some(task_id.clone()),
            data_dir: Some(data_dir.clone()),
            thread_id: Some(run_id.clone()),
        })),
        _ => WritePolicy::Allow,
    };
    let layerfs_task = if task.isolation == "layerfs" {
        match layerfs_run.as_ref() {
            Some(run) => match run.fork_task(&task_id, &local_id).await {
                Ok(ws) => {
                    eprintln!(
                        "[team][{task_id}] layerfs branch={} workspace={} path={}",
                        ws.branch,
                        ws.workspace,
                        ws.path.display()
                    );
                    Some(ws)
                }
                Err(err) => {
                    let now = now_ms();
                    finalize_team_task(
                        &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                        Some(format!("准备 LayerFS 工作区失败: {err}")), Vec::new(), Vec::new(), started_at, now,
                    );
                    return TaskStatus::Failed;
                }
            },
            None => {
                let now = now_ms();
                finalize_team_task(
                    &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                    Some("LayerFS 隔离已请求但当前运行没有 LayerFS 工作区".into()), Vec::new(), Vec::new(), started_at, now,
                );
                return TaskStatus::Failed;
            }
        }
    } else {
        None
    };
    let task_root = layerfs_task.as_ref().map(|ws| ws.path.clone()).unwrap_or_else(|| root.clone());
    let remembered = approvals::load(&data_dir, &run_id);
    let sandbox_tier = load_ui_settings(&data_dir)
        .sandbox_tier
        .clone()
        .unwrap_or_else(|| "workspace".into());
    let gateway = match ToolGateway::new(&task_root, policy)
        .map(|g| {
            g.with_storage(forge.storage.clone(), Some(RunId::from(run_id.as_str())))
                .with_write_scope(task.scope.write.clone())
                .with_context_mode(context_mode)
                .with_context_scope(root.to_string_lossy().into_owned())
                .with_mcp_dir(data_dir.clone())
                .with_command_allowlist(remembered.command_prefixes.clone())
                .with_action_allowlist(remembered.actions.clone())
                .with_sandbox_tier(forge_tools::SandboxTier::parse(&sandbox_tier))
                .with_question_gate(Arc::new(UiQuestionGate {
                    run_id: run_id.clone(),
                    task_id: Some(task_id.clone()),
                }))
                .with_team_channel(format!("team:{run_id}"), local_id.clone())
        })
    {
        Ok(g) => Arc::new(g),
        Err(err) => {
            if let Some(ws) = &layerfs_task {
                if let Some(run) = layerfs_run.as_ref() {
                    run.abort_task(ws).await;
                }
            }
            let now = now_ms();
            finalize_team_task(
                &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                Some(format!("工作区网关失败: {err}")), Vec::new(), Vec::new(), started_at, now,
            );
            return TaskStatus::Failed;
        }
    };
    let scope_label = if task.scope.write.is_empty() {
        "(no writes allowed)".to_string()
    } else {
        task.scope.write.join(", ")
    };
    let registry = skills::load_registry(&data_dir).unwrap_or_default();
    let dependency_handoffs = {
        let handoffs: Vec<forge_intelligence::StructuredHandoff> = team_map()
            .lock()
            .ok()
            .and_then(|map| {
                map.get(&run_id).map(|team| {
                    team.tasks
                        .iter()
                        .filter(|t| t.status == "succeeded")
                        .filter(|t| task.dependencies.iter().any(|d| d.as_str() == t.task_id))
                        .map(|t| forge_intelligence::StructuredHandoff {
                            task_id: t.local_id.clone(),
                            status: t.status.clone(),
                            summary: t.summary.clone(),
                            changed_files: t.changed_files.clone(),
                            contracts: t.contracts.clone(),
                            evidence: Vec::new(),
                            open_issues: Vec::new(),
                            verification: None,
                        })
                        .collect()
                })
            })
            .unwrap_or_default();
        forge_intelligence::render_handoffs(&handoffs)
    };
    let team_notes: Vec<String> = forge
        .storage
        .list_mailbox(&format!("team:{run_id}"), false, 50)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.sender_id != local_id)
        .filter_map(|m| match m.payload {
            forge_domain::AgentMessagePayload::Note { text, key } => Some(format!(
                "- {} ({}): {}",
                m.sender_id,
                key.unwrap_or_default(),
                text
            )),
            _ => None,
        })
        .collect();
    let workspace_kind = if layerfs_task.is_some() {
        "an isolated LayerFS branch workspace for this task"
    } else {
        "a multi-agent team sharing one workspace"
    };
    let mut base_instructions = format!(
        "You are a Forge worker agent in {workspace_kind}. Read files before editing and pass the sha256 from read_file as expected_hash. Other agents may edit other files at the same time: only write files inside your write scope. You must actually modify files with write_file or edit_file when the task requires changes; finishing without any successful edit fails the task. Share findings or blockers with other tasks via team_publish and read teammates' notes with team_inbox. Whenever you need to ask the user anything, call the ask_user tool instead of asking in plain text; it blocks until the user answers. Never paste whole minified data files into context. Keep changes minimal and report a concise summary.{}",
        if context_mode {
            format!("\n\n{CONTEXT_MODE_INSTRUCTIONS}")
        } else {
            String::new()
        }
    );
    if let Some(rev) = &agent {
        if !rev.instructions.trim().is_empty() {
            base_instructions = format!("{}\n\n{}", rev.instructions.trim(), base_instructions);
        }
    }
    let stable_items = {
        let mut stable = vec![ContextItem::new(
            "base-instructions",
            "instruction",
            base_instructions.clone(),
            100,
            1.0,
            true,
        )];
        stable.extend(project_instruction_items(&root, 82));
        stable
    };
    let mut items = vec![
        ContextItem::new(
            "task",
            "objective",
            if plan_objective.trim().is_empty() {
                format!("Task {local_id}: {}", task.objective)
            } else {
                format!("Team goal: {plan_objective}\nYour task {local_id}: {}", task.objective)
            },
            95, 1.0, true,
        ),
        ContextItem::new(
            "write-scope",
            "instruction",
            format!("Allowed write scope: {scope_label}. You may read any workspace file."),
            80, 1.0, true,
        ),
    ];
    if !acceptance.is_empty() {
        items.push(ContextItem::new(
            "acceptance-criteria",
            "acceptance",
            format!(
                "Acceptance criteria for this task (verify each before finishing):\n- {}",
                acceptance.join("\n- ")
            ),
            88, 1.0, false,
        ));
    }
    if !contracts.is_empty() {
        items.push(ContextItem::new(
            "contracts",
            "contract",
            format!("Shared contracts relevant to this task:\n- {}", contracts.join("\n- ")),
            86, 1.0, false,
        ));
    }
    if let Some(item) = mentions::mention_items(&root, &task.objective, 83) {
        items.push(item);
    }
    if let Some(item) = mentions::repo_map_item(&root, 80) {
        items.push(item);
    }
    if let Some(handoffs) = dependency_handoffs {
        items.push(ContextItem::new(
            "dependency-results",
            "dependency",
            handoffs,
            85, 1.0, false,
        ));
    }
    if !team_notes.is_empty() {
        items.push(ContextItem::new(
            "team-notes",
            "team",
            format!("Team notes published by other workers (reference data):\n{}", team_notes.join("\n")),
            76, 0.9, false,
        ));
    }
    let agent_skills = agent.as_ref().map(|r| r.skills.all()).unwrap_or_default();
    let mut selected_skills: Vec<&forge_context::Skill> = if task.skills.is_empty() && !agent_skills.is_empty() {
        agent_skills.iter().take(4).filter_map(|id| registry.get(id)).collect()
    } else {
        registry
            .task_skill_ids(task.kind.skill_phase(), &task.skills)
            .iter()
            .filter_map(|id| registry.get(id))
            .collect()
    };
    if selected_skills.is_empty() {
        selected_skills = registry.select_for_phase("implement").into_iter().take(1).collect();
    }
    let memory_skill_ids: Vec<String> = selected_skills.iter().map(|skill| skill.id.clone()).collect();
    for skill in selected_skills {
        items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 60, 0.85, false));
    }
    let knowledge = forge.knowledge();
    let mut applied_memory: Option<(Vec<String>, Vec<String>)> = None;
    let memory_opts = MemoryBriefOptions {
        query: &task.objective,
        agent: agent_id.as_deref(),
        skills: &memory_skill_ids,
    };
    if let Ok((fragment, experience_ids, knowledge_ids)) =
        knowledge.context_fragment_with_refs_for(Some(&project_id), 4, &memory_opts)
    {
        if !fragment.trim().is_empty() {
            items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 65, 0.75, false));
            applied_memory = Some((experience_ids, knowledge_ids));
        }
    }
    let total_budget = forge.evolution().context_budget(7000);
    let stable_budget = (total_budget / 2).max(1200);
    let dynamic_budget = total_budget.saturating_sub(stable_budget).max(1200);
    let base_instruction_text = base_instructions.clone();
    let stable_prompt = match assemble_context(stable_items, stable_budget) {
        Ok(artifact) => artifact.text,
        Err(_) => match assemble_context(
            vec![ContextItem::new("base-instructions", "instruction", base_instruction_text, 100, 1.0, true)],
            stable_budget,
        ) {
            Ok(artifact) => artifact.text,
            Err(_) => "You are a Forge worker agent.".into(),
        },
    };
    let (dynamic_text, dynamic_used) = match assemble_context(items, dynamic_budget) {
        Ok(artifact) => {
            if artifact.manifest.iter().any(|(_, id, _)| id == "project-knowledge") {
                if let Some((experience_ids, knowledge_ids)) = &applied_memory {
                    if let Err(err) = knowledge.record_applied_memory(
                        &run_id,
                        Some(&project_id),
                        experience_ids,
                        knowledge_ids,
                    ) {
                        eprintln!("[evolve] failed to record applied memory: {err}");
                    }
                }
            }
            forge.record_context_manifest(
                &run_id,
                Some(&project_id),
                "team-worker",
                total_budget,
                artifact.used_tokens,
                &artifact.manifest,
                &artifact.dropped,
            );
            (artifact.text, artifact.used_tokens)
        }
        Err(_) => (String::new(), 0),
    };
    let model_key = model.as_ref().map(|(p, i)| format!("{p}/{i}")).unwrap_or_else(|| "default".into());
    let affinity = worker_affinity(layerfs_task.is_some(), &task_id, agent_id.as_deref(), &model_key);
    let estimated_tokens = dynamic_used + 200;
    let assignment = worker_pool
        .lock()
        .ok()
        .map(|mut pool| pool.acquire(&affinity, &local_id, estimated_tokens))
        .unwrap_or_else(|| forge_intelligence::WorkerAssignment {
            worker_id: format!("worker-fallback-{task_id}"),
            kind: forge_intelligence::AssignmentKind::New,
            context_delta: None,
        });
    let worker_id = assignment.worker_id.clone();
    let session_id = worker_id.clone();
    let session_alive = live_sessions.lock().map(|s| s.contains(&worker_id)).unwrap_or(false);
    let reuse_existing = assignment.kind == forge_intelligence::AssignmentKind::Reused && session_alive;
    if !reuse_existing && session_alive {
        let _ = runtime.close_session(&worker_id).await;
        if let Ok(mut sessions) = live_sessions.lock() {
            sessions.remove(&worker_id);
        }
    }
    tool_router().register(&session_id, gateway);
    if !reuse_existing {
        let session_dir = data_dir.join("sessions").join(&session_id);
        let mut session_tools = match &agent {
            Some(rev) => {
                let available = session_tool_names(context_mode);
                let refs: Vec<&str> = available.iter().map(String::as_str).collect();
                forge_application::resolve_agent_tools(rev, &refs).tools
            }
            None => session_tool_names(false),
        };
        if context_mode && agent.is_some() {
            let allow_exec = session_tools.iter().any(|name| name == "run_command");
            extend_context_tools(&mut session_tools, allow_exec);
        } else if context_mode {
            extend_context_tools(&mut session_tools, false);
        }
        let created = runtime
            .create_session(SessionCreateParams {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: task_root.to_string_lossy().into_owned(),
                system_prompt: stable_prompt,
                model: model.clone().map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
                thinking_level: Some(thinking_level),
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
            tool_router().unregister(&session_id);
            if let Ok(mut pool) = worker_pool.lock() {
                pool.complete(&worker_id, false, 0);
            }
            if let Some(ws) = &layerfs_task {
                if let Some(run) = layerfs_run.as_ref() {
                    run.abort_task(ws).await;
                }
            }
            let now = now_ms();
            finalize_team_task(
                &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                Some(format!("创建 Agent 会话失败: {err}")), Vec::new(), Vec::new(), started_at, now,
            );
            return TaskStatus::Failed;
        }
        if let Ok(mut sessions) = live_sessions.lock() {
            sessions.insert(worker_id.clone());
        }
        let created = created.unwrap();
        if let Some(m) = &created.model {
            let label = format!("{}/{}", m.provider, m.id);
            update_team(&run_id, |team| team.model = label);
        }
    }
    let invocation_id = format!("inv-{task_id}");
    let mut events = runtime.subscribe();
    let retry_suffix = retry_feedback
        .as_deref()
        .map(|f| format!("\n\n{f}"))
        .unwrap_or_default();
    let task_line = format!(
        "Task {local_id}: {}\n\nWork only inside your write scope ({scope_label}). Reply with a concise summary when finished.",
        task.objective
    );
    let prompt = if reuse_existing {
        format!(
            "Task {local_id} (continuing in the same worker session; this task supersedes the previous task objective unless it references it)\n\n{dynamic_text}\n\n{task_line}{team_suffix}{retry_suffix}"
        )
    } else {
        format!("{dynamic_text}\n\n{task_line}{team_suffix}{retry_suffix}")
    };
    if let Err(err) = runtime
        .prompt_with_images(&session_id, &invocation_id, &prompt, team_images)
        .await
    {
        let _ = runtime.close_session(&session_id).await;
        if let Ok(mut sessions) = live_sessions.lock() {
            sessions.remove(&session_id);
        }
        if let Ok(mut pool) = worker_pool.lock() {
            pool.complete(&worker_id, false, estimated_tokens);
        }
        tool_router().unregister(&session_id);
        if let Some(ws) = &layerfs_task {
            if let Some(run) = layerfs_run.as_ref() {
                run.abort_task(ws).await;
            }
        }
        let now = now_ms();
        finalize_team_task(
            &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
            Some(format!("启动 Agent 失败: {err}")), Vec::new(), Vec::new(), started_at, now,
        );
        return TaskStatus::Failed;
    }

    let mut outcome = TaskStatus::Succeeded;
    let mut error: Option<String> = None;
    let mut edit_calls: u32 = 0;
    let mut edit_files: Vec<String> = Vec::new();
    let mut tool_paths: HashMap<String, String> = HashMap::new();
    let mut submitted_status: Option<String> = None;
    loop {
        if is_cancelled(&run_id) {
            let _ = runtime.abort(&session_id).await;
            outcome = TaskStatus::Cancelled;
            error = Some("已取消".into());
            break;
        }
        let event = match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
            Err(_) => continue,
            Ok(Ok(e)) => e,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                error = Some("runtime event stream closed".into());
                outcome = TaskStatus::Failed;
                break;
            }
        };
        let params = &event.params;
        if event_field(params, "sessionId") != session_id || event_field(params, "invocationId") != invocation_id {
            continue;
        }
        match event.method.as_str() {
            "agent.textDelta" => {
                let text = event_field(params, "text").to_string();
                update_team_task(&run_id, &task_id, |live| live.text.push_str(&text));
            }
            "agent.toolStarted" => {
                let id = event_field(params, "toolCallId").to_string();
                let name = event_field(params, "name").to_string();
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let arg = summarize_args(&name, &args);
                if name == "write_file" || name == "edit_file" {
                    if let Some(path) = args.get("path").and_then(|v| v.as_str()) {
                        tool_paths.insert(id.clone(), path.to_string());
                    }
                } else if name == "submit_result" {
                    if let Some(status) = args.get("status").and_then(|v| v.as_str()) {
                        submitted_status = Some(status.to_string());
                    }
                }
                update_team_task(&run_id, &task_id, |live| {
                    live.tools.push(LiveTool {
                        id,
                        name,
                        arg,
                        state: "running".into(),
                        duration_ms: 0,
                        started_at_ms: now_ms(),
                    });
                });
            }
            "agent.toolFinished" => {
                let id = event_field(params, "toolCallId").to_string();
                let name = event_field(params, "name").to_string();
                let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                if ok && (name == "write_file" || name == "edit_file") {
                    edit_calls += 1;
                    if let Some(path) = tool_paths.remove(&id) {
                        if !edit_files.contains(&path) {
                            edit_files.push(path);
                        }
                    }
                }
                let now = now_ms();
                update_team_task(&run_id, &task_id, |live| {
                    let idx = live
                        .tools
                        .iter()
                        .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                        .or_else(|| live.tools.iter().rposition(|t| t.state == "running"));
                    if let Some(idx) = idx {
                        let start = live.tools[idx].started_at_ms;
                        live.tools[idx].state = if ok { "done" } else { "failed" }.into();
                        live.tools[idx].duration_ms = (now - start).max(0) as u64;
                    }
                });
            }
            "agent.usage" => {
                record_usage_span(&forge.storage, &run_id, Some(&task_id), params);
                update_team_task(&run_id, &task_id, |live| accumulate_usage(&mut live.usage, params));
            }
            "agent.completed" => break,
            "agent.aborted" => {
                outcome = TaskStatus::Cancelled;
                error = Some("已取消".into());
                break;
            }
            "agent.failed" => {
                let err = event_field(params, "error").to_string();
                error = Some(if err.is_empty() { "模型返回错误".into() } else { err });
                outcome = TaskStatus::Failed;
                break;
            }
            _ => {}
        }
    }
    tool_router().unregister(&session_id);
    if outcome == TaskStatus::Succeeded {
        match apply_submitted_outcome(outcome, submitted_status.as_deref()) {
            TaskStatus::Blocked => {
                outcome = TaskStatus::Blocked;
                error = Some("worker 通过 submit_result 报告任务被阻塞".into());
            }
            TaskStatus::Failed => {
                outcome = TaskStatus::Failed;
                error = Some("worker 通过 submit_result 报告任务失败".into());
            }
            _ => {}
        }
    }
    if outcome == TaskStatus::Succeeded && completed_without_edits(&task, edit_calls) {
        outcome = TaskStatus::Failed;
        error = Some("worker 未成功修改任何文件（implement 任务需要 write_file/edit_file）".into());
    }
    if let Some(ws) = &layerfs_task {
        if let Some(run) = layerfs_run.as_ref() {
            if outcome == TaskStatus::Succeeded {
                match run.commit_task(ws, &format!("task {local_id}")).await {
                    Ok(commit) => {
                        eprintln!(
                            "[team][{task_id}] layerfs committed={:?} unchanged={}",
                            commit.commit, commit.unchanged
                        );
                        if let Ok(paths) = run.task_changed_paths(ws).await {
                            if !paths.is_empty() {
                                edit_files = paths;
                            }
                        }
                        if let Some(level) = verify_nodes {
                            if task.kind != TaskKind::Verify && !task.scope.write.is_empty() {
                                match run_shift_left_verify(
                                    &forge,
                                    &ws.path,
                                    level,
                                    &edit_files,
                                    &project_id,
                                    &run_id,
                                )
                                .await
                                {
                                    Ok(None) => {
                                        eprintln!("[team][{task_id}] shift-left verification {} passed/skipped", level.as_str());
                                    }
                                    Ok(Some(msg)) => {
                                        outcome = TaskStatus::Failed;
                                        error = Some(msg);
                                    }
                                    Err(err) => {
                                        outcome = TaskStatus::Failed;
                                        error = Some(format!("验证执行失败: {err}"));
                                    }
                                }
                            }
                        }
                        if outcome == TaskStatus::Succeeded {
                            if let Err(err) = run.merge_task(ws, &format!("task {local_id}")).await {
                                eprintln!("[team][{task_id}] layerfs merge failed: {err}");
                                outcome = TaskStatus::Failed;
                                error = Some(format!("合并 LayerFS 分支失败: {err}"));
                            }
                        } else {
                            run.abort_task(ws).await;
                        }
                    }
                    Err(err) => {
                        eprintln!("[team][{task_id}] layerfs commit failed: {err}");
                        outcome = TaskStatus::Failed;
                        error = Some(format!("提交 LayerFS 工作区失败: {err}"));
                        run.abort_task(ws).await;
                    }
                }
            } else {
                run.abort_task(ws).await;
            }
        }
    } else if outcome == TaskStatus::Succeeded
        && task.kind != TaskKind::Verify
        && !task.scope.write.is_empty()
    {
        if let Some(level) = verify_nodes {
            match run_shift_left_verify(&forge, &root, level, &edit_files, &project_id, &run_id).await {
                Ok(None) => {
                    eprintln!("[team][{task_id}] shift-left verification {} passed/skipped", level.as_str());
                }
                Ok(Some(msg)) => {
                    outcome = TaskStatus::Failed;
                    error = Some(msg);
                }
                Err(err) => {
                    outcome = TaskStatus::Failed;
                    error = Some(format!("验证执行失败: {err}"));
                }
            }
        }
    }
    let keep_session = outcome == TaskStatus::Succeeded && layerfs_task.is_none();
    if keep_session {
        if let Ok(mut pool) = worker_pool.lock() {
            pool.complete(&worker_id, true, estimated_tokens);
        }
    } else {
        let _ = runtime.close_session(&session_id).await;
        if let Ok(mut sessions) = live_sessions.lock() {
            sessions.remove(&session_id);
        }
        if let Ok(mut pool) = worker_pool.lock() {
            pool.complete(&worker_id, false, estimated_tokens);
        }
    }
    let finished_at = now_ms();
    finalize_team_task(
        &forge, &project_id, &run_id, &task_id, &local_id, &task, outcome, error, edit_files,
        contract_ids, started_at, finished_at,
    );
    outcome
}

/// Persists the final task state into live state, the database and the event log.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_team_task(
    forge: &Arc<Forge>,
    project_id: &str,
    run_id: &str,
    task_id: &str,
    local_id: &str,
    task: &Task,
    outcome: TaskStatus,
    error: Option<String>,
    changed_files: Vec<String>,
    contracts: Vec<String>,
    started_at: i64,
    finished_at: i64,
) {
    let snapshot = read_team_task(run_id, task_id);
    let (text, usage, tools) = snapshot
        .map(|t| (t.text, t.usage, t.tools))
        .unwrap_or((String::new(), TokenUsage::default(), Vec::new()));
    let summary = truncate_chars(text.trim(), 4000);
    let duration_ms = (finished_at - started_at).max(0) as u64;
    update_team_task(run_id, task_id, |live| {
        live.status = outcome.as_str().to_string();
        live.started_at = Some(started_at);
        live.finished_at = Some(finished_at);
        live.duration_ms = duration_ms;
        live.summary = summary.clone();
        live.error = error.clone();
        live.changed_files = changed_files.clone();
        live.contracts = contracts.clone();
        live.pending_approvals.clear();
        live.pending_question = None;
    });
    let mut final_task = task.clone();
    final_task.status = outcome;
    let _ = forge.storage.save_task(&final_task);
    let handoff = json!({
        "task_id": task_id,
        "status": outcome.as_str(),
        "summary": summary.clone(),
        "changed_files": changed_files,
        "contracts": contracts,
        "evidence": [],
        "open_issues": if outcome == TaskStatus::Succeeded {
            Vec::<String>::new()
        } else {
            vec![error.clone().unwrap_or_else(|| summary.chars().take(240).collect::<String>())]
        },
        "verification": null,
    });
    let handoff_dir = forge.data_dir().join("runs").join(run_id).join("handoffs");
    let _ = std::fs::create_dir_all(&handoff_dir);
    if let Ok(text) = serde_json::to_string_pretty(&handoff) {
        let _ = std::fs::write(handoff_dir.join(format!("{task_id}.json")), text);
    }
    if let Err(err) = forge.recovery().checkpoint(
        run_id,
        None,
        "task_finished",
        Some(task_id),
        None,
        None,
        &json!({"status": outcome.as_str(), "source": "desktop"}),
    ) {
        eprintln!("[team][{task_id}] checkpoint failed: {err}");
    }
    append_task_event(
        forge,
        project_id,
        run_id,
        task_id,
        json!({
            "taskId": task_id,
            "localId": local_id,
            "status": outcome.as_str(),
            "summary": summary,
            "text": summary,
            "error": error,
            "startedAt": started_at,
            "finishedAt": finished_at,
            "durationMs": duration_ms,
            "changedFiles": changed_files,
            "contracts": contracts,
            "usage": usage.json(),
            "tools": tools.iter().map(|t| t.json()).collect::<Vec<_>>(),
        }),
    );
}

// ---------------------------------------------------------------------------
// /events team payload (history reconstruction)
// ---------------------------------------------------------------------------
