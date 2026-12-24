use crate::cli_support::*;
use crate::misc_cli::*;
use crate::run_cmd::*;
use forge_application::{default_data_dir, Forge, RunLeaseGuard};
use forge_domain::*;
use forge_execution::SchedulerConfig;
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_runtime::model_ref;
use forge_tools::*;
use forge_verification::VerificationOutcome;
use forge_workspace::{LayerFsConfig, LayerFsRun, WorkspaceManager};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod helpers;
pub(crate) use helpers::*;

pub(crate) async fn cmd_team(args: Vec<String>) -> Result<i32, String> {
    let mut args = parse_team_args(args)?;
    let forge = Forge::open(&args.data_dir).map_err(|e| e.to_string())?;
    let recovery = forge.recovery();
    let runtime_dir = resolve_active_runtime_dir(&forge, &args.runtime_dir);
    let mut resume_state: Option<RunResumeState> = None;
    let mut resume_payload: Option<TeamResumePayload> = None;
    if let Some(run_id) = args.resume_run.clone() {
        let state = recovery
            .get_state(&run_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("run {run_id} has no persisted resume state; cannot resume"))?;
        if state.kind != "team" {
            return Err(format!(
                "run {run_id} is a '{}' run; resume it with `forge run --resume-run {run_id}`",
                state.kind
            ));
        }
        let payload: TeamResumePayload = serde_json::from_str(&state.resume_payload_json)
            .map_err(|e| format!("invalid resume payload for run {run_id}: {e}"))?;
        if !payload.workspace.is_empty() {
            args.workspace = PathBuf::from(&payload.workspace);
        }
        if !payload.plan_path.is_empty() {
            args.plan_path = PathBuf::from(&payload.plan_path);
        }
        if payload.max_agents > 0 {
            args.max_agents = payload.max_agents;
        }
        if !payload.resources.is_empty() {
            args.resources = payload.resources.clone();
        }
        args.provider = payload.provider.clone();
        args.model = payload.model.clone();
        args.read_only = payload.read_only;
        args.ask = payload.ask;
        args.context_mode = payload.context_mode;
        args.verify = payload.verify.as_deref().and_then(VerificationLevel::parse);
        args.verify_nodes = payload
            .verify_nodes
            .as_deref()
            .and_then(VerificationLevel::parse);
        args.mission = payload.mission.clone();
        args.team = payload.team.clone();
        args.team_instance = payload.team_instance.clone();
        resume_state = Some(state);
        resume_payload = Some(payload);
    }
    let is_resume = resume_state.is_some();
    if !is_resume && !args.context_mode {
        args.context_mode = remembered_context_mode(&args.data_dir);
    }
    let thinking_level =
        Some(remembered_thinking_level(&args.data_dir).unwrap_or_else(|| "medium".into()));
    let root = args
        .workspace
        .canonicalize()
        .map_err(|e| format!("cannot open workspace: {e}"))?;
    let plan_text =
        std::fs::read_to_string(&args.plan_path).map_err(|e| format!("cannot read plan: {e}"))?;
    let plan: PlanFile =
        serde_json::from_str(&plan_text).map_err(|e| format!("invalid plan json: {e}"))?;
    if plan.tasks.is_empty() {
        return Err("plan has no tasks".into());
    }

    let environment = prepare_execution_environment(&root, &args.data_dir)?;
    for (key, capacity) in &environment.config.resources {
        args.resources.entry(key.clone()).or_insert(*capacity);
    }
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;
    let base_revision = if let Some(payload) = &resume_payload {
        payload.base_revision.clone()
    } else {
        WorkspaceManager::head(&root).await.ok().flatten()
    };
    let object_store = forge_artifacts::ObjectStore::new(&args.data_dir, forge.storage.clone());
    let start_snapshot = if let Some(state) = &resume_state {
        match state
            .workspace_snapshot_id
            .as_deref()
            .and_then(|id| object_store.get_snapshot(id).ok())
        {
            Some(snapshot) => Some(snapshot),
            None => {
                eprintln!(
                    "[team] stored start snapshot unavailable; capturing current workspace state"
                );
                object_store
                    .capture_snapshot(
                        &project.id,
                        &root,
                        &forge_artifacts::CaptureOptions::default(),
                    )
                    .ok()
            }
        }
    } else {
        match object_store.capture_snapshot(
            &project.id,
            &root,
            &forge_artifacts::CaptureOptions::default(),
        ) {
            Ok(snapshot) => {
                eprintln!(
                    "[team] snapshot start={} files={} source={}",
                    snapshot.id,
                    snapshot
                        .metadata
                        .get("file_count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    snapshot.source.as_str()
                );
                Some(snapshot)
            }
            Err(err) => {
                eprintln!("[team] snapshot capture unavailable: {err}");
                None
            }
        }
    };
    let start_snapshot_id = start_snapshot.as_ref().map(|s| s.id.to_string());
    let registry = forge.agents();
    let team_service = forge.teams();
    if args.team.is_some() && args.team_instance.is_some() {
        return Err("use either --team or --team-instance, not both".into());
    }
    let mut team_instance_id: Option<String> = None;
    let mut member_contexts: HashMap<String, AgentRunContext> = HashMap::new();
    let mut member_order: Vec<String> = Vec::new();
    if let Some(instance_id) = &args.team_instance {
        let instance = team_service
            .get_instance(instance_id)
            .map_err(|e| e.to_string())?;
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
        load_team_member_contexts(
            &team_service,
            instance.id.as_str(),
            &mut member_contexts,
            &mut member_order,
        )?;
        team_instance_id = Some(instance.id.to_string());
        eprintln!(
            "[team] team_instance={} members={}",
            instance.id,
            member_order.len()
        );
    } else if let Some(team_id) = &args.team {
        let instance = team_service
            .instantiate(team_id, None, Some(project.id.clone()))
            .map_err(|e| e.to_string())?;
        load_team_member_contexts(
            &team_service,
            instance.id.as_str(),
            &mut member_contexts,
            &mut member_order,
        )?;
        team_instance_id = Some(instance.id.to_string());
        eprintln!(
            "[team] team={} team_instance={} members={}",
            team_id,
            instance.id,
            member_order.len()
        );
    }
    let team_mode = team_instance_id.is_some();
    let team_max_active = if let Some(instance_id) = &team_instance_id {
        let instance = team_service
            .get_instance(instance_id)
            .map_err(|e| e.to_string())?;
        Some(
            team_service
                .membership_policy_for(&instance)
                .map_err(|e| e.to_string())?
                .max_active_agents
                .max(1),
        )
    } else {
        None
    };
    let effective_max_agents = team_max_active
        .map(|limit| args.max_agents.max(1).min(limit as usize))
        .unwrap_or(args.max_agents.max(1));
    let effective_max_agents = forge
        .evolution()
        .max_concurrency_cap()
        .map(|cap| effective_max_agents.min(cap).max(1))
        .unwrap_or(effective_max_agents);
    let mut task_assignments: HashMap<String, AgentRunContext> = HashMap::new();
    let mut member_loads: HashMap<String, usize> =
        member_order.iter().map(|k| (k.clone(), 0)).collect();
    if team_mode {
        if member_order.is_empty() {
            return Err("team instance has no active members".into());
        }
        for task in &plan.tasks {
            let ctx = if let Some(raw_agent) = &task.agent {
                let def = registry.get(raw_agent).map_err(|e| e.to_string())?;
                member_contexts
                    .get(def.id.as_str())
                    .cloned()
                    .ok_or_else(|| {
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
            eprintln!(
                "[team] task {} -> agent {} ({})",
                task.id, ctx.agent_id, ctx.display_name
            );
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
                eprintln!(
                    "[team] task {} -> agent {} ({})",
                    task.id, def.id, revision.identity.name
                );
                task_assignments.insert(task.id.clone(), agent_run_context(&revision, None));
            }
        }
    }
    let task_assignments = Arc::new(task_assignments);
    let cli_model_explicit = args.provider.is_some() && args.model.is_some();
    let strategy = if plan.tasks.len() > 1 {
        ExecutionStrategy::Parallel
    } else {
        ExecutionStrategy::Planned
    };
    let mut run = if let Some(state) = &resume_state {
        forge
            .storage
            .get_run(&state.run_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("run {} not found", state.run_id))?
    } else {
        let run = forge
            .runs
            .create_run(
                &project.id,
                &format!("team plan: {}", args.plan_path.display()),
                strategy,
                RiskLevel::Low,
                base_revision.clone(),
            )
            .map_err(|e| e.to_string())?;
        eprintln!(
            "[team] run={} tasks={} max_agents={}",
            run.id,
            plan.tasks.len(),
            args.max_agents
        );
        run
    };
    if run.status.is_terminal() {
        return Err(format!(
            "run {} is already terminal (status={})",
            run.id,
            run.status.as_str()
        ));
    }
    let owner = lease_owner();
    let pid = std::process::id() as i64;
    let mut lease_guard: Option<RunLeaseGuard>;
    let mut heartbeat: Option<LeaseHeartbeat>;
    let generation: u64;
    if let Some(state) = &resume_state {
        let (plan, guard) = recovery
            .begin_resume(&state.run_id, &owner, Some(pid), DEFAULT_RUN_LEASE_TTL_MS)
            .map_err(|e| e.to_string())?;
        eprintln!(
            "[team] resume run={} generation={} phase={} checkpoints={} completed_tasks={} pending_tasks={} edits_applied={} edits_conflicts={} processes_checked={}",
            plan.run_id,
            plan.generation,
            plan.phase,
            plan.checkpoint_count,
            plan.completed_tasks.len(),
            plan.pending_tasks.len(),
            plan.edit_reconciliation.applied,
            plan.edit_reconciliation.conflicts,
            plan.process_reconciliation.checked
        );
        for entry in &plan.edit_reconciliation.entries {
            if entry.contains("needs human") {
                eprintln!("[team] reconcile: {entry}");
            }
        }
        generation = guard.generation();
        forge
            .runs
            .transition(&mut run, RunStatus::Recovering)
            .map_err(|e| e.to_string())?;
        heartbeat = Some(LeaseHeartbeat::spawn(
            recovery.clone(),
            run.id.to_string(),
            owner.clone(),
            generation,
            DEFAULT_RUN_LEASE_TTL_MS,
        ));
        lease_guard = Some(guard);
        forge
            .runs
            .transition(&mut run, RunStatus::Executing)
            .map_err(|e| e.to_string())?;
    } else {
        let mut payload = TeamResumePayload::from_args(&args);
        payload.workspace = root.to_string_lossy().into_owned();
        payload.plan_path = args
            .plan_path
            .canonicalize()
            .unwrap_or_else(|_| args.plan_path.clone())
            .to_string_lossy()
            .into_owned();
        payload.base_revision = base_revision.clone();
        payload.start_snapshot_id = start_snapshot_id.clone();
        if let Some(instance_id) = &team_instance_id {
            payload.team_instance = Some(instance_id.clone());
            payload.team = None;
        }
        let payload_value = serde_json::to_value(&payload).map_err(|e| e.to_string())?;
        recovery
            .start_run(
                run.id.as_str(),
                "team",
                None,
                &root.to_string_lossy(),
                start_snapshot_id.as_deref(),
                run.plan_revision,
                &payload_value,
            )
            .map_err(|e| e.to_string())?;
        let guard = recovery
            .acquire_lease(run.id.as_str(), &owner, Some(pid), DEFAULT_RUN_LEASE_TTL_MS)
            .map_err(|e| e.to_string())?;
        generation = guard.generation();
        heartbeat = Some(LeaseHeartbeat::spawn(
            recovery.clone(),
            run.id.to_string(),
            owner.clone(),
            generation,
            DEFAULT_RUN_LEASE_TTL_MS,
        ));
        lease_guard = Some(guard);
        forge
            .runs
            .transition(&mut run, RunStatus::Executing)
            .map_err(|e| e.to_string())?;
    }

    let mut contracts = plan.contracts.clone();
    for task in &plan.tasks {
        for cid in &task.consumes {
            let Some(contract) = contracts.iter_mut().find(|c| &c.id == cid) else {
                return Err(format!(
                    "plan lint: task {} consumes unknown contract '{cid}'",
                    task.id
                ));
            };
            if !contract.consumers.contains(&task.id) {
                contract.consumers.push(task.id.clone());
            }
        }
    }
    for contract in &contracts {
        if let Some(owner) = &contract.owner {
            if !plan.tasks.iter().any(|t| &t.id == owner) {
                return Err(format!(
                    "contract lint: contract '{}' owner task '{}' does not exist",
                    contract.id, owner
                ));
            }
        }
    }
    let mut contract_registry = forge_intelligence::ContractRegistry::from_plan(&contracts)
        .map_err(|errs| format!("contract lint errors: {}", errs.join("; ")))?;
    let persisted_task_statuses: HashMap<String, String> = if is_resume {
        forge
            .storage
            .list_task_ids_by_status(run.id.as_str())
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect()
    } else {
        HashMap::new()
    };
    if is_resume {
        for (task_id, status) in &persisted_task_statuses {
            if status == "succeeded" {
                contract_registry.mark_ready_for_task(task_id);
            }
        }
    }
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

    let uses_layerfs = plan.tasks.iter().any(|t| {
        normalize_isolation(&t.isolation)
            .map(|v| v == "layerfs")
            .unwrap_or(false)
    });
    let mut graph = TaskGraph::new();
    for pt in &plan.tasks {
        let isolation =
            normalize_isolation(&pt.isolation).map_err(|err| format!("task {}: {err}", pt.id))?;
        let resources = pt
            .resources
            .iter()
            .map(|key| ResourceRequirement {
                key: key.clone(),
                units: 1,
                access: ResourceAccess::Exclusive,
            })
            .collect();
        let mut dependencies: Vec<String> = pt.depends_on.clone();
        for cid in &pt.consumes {
            if let Some(contract) = contract_registry.get(cid) {
                if !contract.contract.frozen {
                    if let Some(owner) = &contract.contract.owner {
                        if owner == &pt.id {
                            return Err(format!(
                                "task {} consumes its own non-frozen contract '{cid}'",
                                pt.id
                            ));
                        }
                        if !dependencies.contains(owner) {
                            dependencies.push(owner.clone());
                            eprintln!(
                                "[team] contract {cid}: task {} waits for contract owner {owner}",
                                pt.id
                            );
                        }
                    } else {
                        return Err(format!(
                            "task {} consumes non-frozen contract '{cid}' which has no owner task",
                            pt.id
                        ));
                    }
                }
            }
        }
        let task_kind = task_kind(pt.kind.as_deref());
        let task = Task {
            id: TaskId::from(pt.id.as_str()),
            run_id: run.id.clone(),
            objective: pt.objective.clone(),
            kind: task_kind,
            status: TaskStatus::Pending,
            dependencies: dependencies
                .iter()
                .map(|d| TaskId::from(d.as_str()))
                .collect(),
            profile: task_kind.profile(&pt.skills).into(),
            skills: pt.skills.clone(),
            scope: FileScope {
                read: vec!["**".into()],
                write: pt.write_scope.clone(),
                exclude: vec![],
                protected: vec![".agent/**".into()],
            },
            isolation,
            risk: RiskLevel::Low,
            acceptance: vec![],
            resources,
            revision: 0,
        };
        graph
            .add_task(task)
            .map_err(|e| format!("plan lint: {e}"))?;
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
    // Shift-left: per-task verification runs inside each task workspace before
    // merge/finalize instead of scheduling separate post-hoc verification nodes.
    let verify_nodes_level = args.verify_nodes;
    if is_resume {
        apply_persisted_task_statuses(&mut graph, &persisted_task_statuses);
    }
    for task in graph.tasks.values() {
        forge.storage.save_task(task).map_err(|e| e.to_string())?;
    }

    let layerfs_run = if uses_layerfs {
        let cfg = LayerFsConfig::for_data_dir(&args.data_dir).map_err(|e| e.to_string())?;
        match LayerFsRun::start(
            cfg,
            forge.storage.clone(),
            &args.data_dir,
            project.id.as_str(),
            &root,
            run.id.as_str(),
        )
        .await
        {
            Ok(run) => Some(Arc::new(run)),
            Err(err) => {
                let _ = forge.runs.transition(&mut run, RunStatus::Failed);
                let _ = recovery.finish_fenced(
                    run.id.as_str(),
                    &owner,
                    generation,
                    "failed",
                    "failed",
                    &json!({"error": err.to_string(), "source": "cli"}),
                );
                if let Some(h) = heartbeat.take() {
                    h.stop();
                }
                if let Some(mut g) = lease_guard.take() {
                    g.release();
                }
                return Err(format!("layerfs workspace start failed: {err}"));
            }
        }
    } else {
        None
    };

    let router = Arc::new(SessionToolRouter::new());
    let (runtime, pi_sdk_version) =
        start_runtime(runtime_dir.clone(), args.data_dir.clone(), router.clone()).await?;
    let policy = policy_from_flags(args.read_only, args.ask);
    let model = resolve_run_model(
        args.provider.as_deref(),
        args.model.as_deref(),
        &args.data_dir,
    )?;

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
    let summaries = Arc::new(std::sync::Mutex::new(HashMap::<
        String,
        forge_intelligence::StructuredHandoff,
    >::new()));
    if is_resume {
        let handoff_dir = data_dir.join("runs").join(run_id.as_str()).join("handoffs");
        if let Ok(entries) = std::fs::read_dir(&handoff_dir) {
            if let Ok(mut map) = summaries.lock() {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        if let Ok(handoff) =
                            serde_json::from_str::<forge_intelligence::StructuredHandoff>(&text)
                        {
                            map.insert(handoff.task_id.clone(), handoff);
                        }
                    }
                }
            }
        }
    }
    let skills_registry = load_skill_registry(forge.data_dir()).unwrap_or_default();
    let stable_skills: Vec<(String, String)> = skills_registry
        .select_for_phase("implement")
        .into_iter()
        .take(1)
        .map(|skill| {
            let content: String = skill
                .content
                .chars()
                .take(skill.max_context_tokens.saturating_mul(3))
                .collect();
            (
                skill.id.clone(),
                format!("{}\n{}", skill.description, content),
            )
        })
        .collect();
    let stable_skill_ids: Vec<String> = stable_skills.iter().map(|(id, _)| id.clone()).collect();
    let task_skill_texts: Arc<HashMap<String, String>> = Arc::new(
        skills_registry
            .skills
            .iter()
            .map(|skill| {
                let content: String = skill
                    .content
                    .chars()
                    .take(skill.max_context_tokens.saturating_mul(3))
                    .collect();
                (
                    skill.id.clone(),
                    format!("{}\n{}", skill.description, content),
                )
            })
            .collect(),
    );
    let skills_registry_for_tasks = skills_registry.clone();
    let knowledge_fragment = forge_knowledge::KnowledgeService::new(forge.storage.clone())
        .context_fragment(Some(project.id.as_str()), 4)
        .unwrap_or_default();
    {
        let mut team_agents: std::collections::BTreeMap<String, AgentRevisionRef> =
            std::collections::BTreeMap::new();
        for ctx in task_assignments.values().chain(member_contexts.values()) {
            team_agents
                .entry(ctx.agent_id.clone())
                .or_insert_with(|| AgentRevisionRef {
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
        if args.context_mode {
            forge_tools::extend_context_tools(&mut team_tools, false);
        }
        let team_skill_ids: Vec<String> = stable_skills.iter().map(|(id, _)| id.clone()).collect();
        let team_policy = json!({
            "kind": "team",
            "max_agents": args.max_agents,
            "resources": args.resources,
            "read_only": args.read_only,
            "ask": args.ask,
            "context_mode": args.context_mode,
            "verify": args.verify.map(|v| v.as_str()),
            "verify_nodes": args.verify_nodes.map(|v| v.as_str()),
            "team": args.team,
            "team_instance": args.team_instance,
        });
        if !is_resume {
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
                &runtime_dir,
                start_snapshot.as_ref(),
                team_policy,
                Some(pi_sdk_version.as_str()),
                None,
                Vec::new(),
            ) {
                eprintln!("[team] execution manifest unavailable: {err}");
            }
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
    let stable_system_prompt = if args.context_mode {
        format!(
            "{stable_system_prompt}\n\n{}",
            forge_tools::CONTEXT_MODE_INSTRUCTIONS
        )
    } else {
        stable_system_prompt
    };
    let progress_policy = progress_policy(&env_config.progress);
    let worker_policy = worker_pool_policy(&env_config.execution);
    let facts_path = data_dir
        .join("runs")
        .join(run_id.as_str())
        .join("facts.json");
    let mut fact_store = forge_intelligence::FactStore::load(&facts_path)
        .unwrap_or_else(|_| forge_intelligence::FactStore::persisted(&facts_path));
    if fact_store.list().is_empty() {
        if let Ok(items) = forge_knowledge::KnowledgeService::new(forge.storage.clone())
            .list_knowledge(Some(project.id.as_str()), 20)
        {
            for item in items {
                let statement = format!(
                    "{}: {}",
                    item.title,
                    item.content.chars().take(280).collect::<String>()
                );
                fact_store.add(&statement, &format!("knowledge:{}", item.id), true, vec![]);
            }
            let _ = fact_store.save();
        }
    }
    let facts = Arc::new(std::sync::Mutex::new(fact_store));
    let contracts_state = Arc::new(std::sync::Mutex::new(contract_registry));
    let worker_pool = Arc::new(std::sync::Mutex::new(forge_intelligence::WorkerPool::new(
        effective_max_agents,
        worker_policy,
    )));
    let model_router = Arc::new(std::sync::Mutex::new(build_model_router(
        &env_config,
        model.as_ref(),
        &data_dir,
    )));
    let live_sessions = Arc::new(std::sync::Mutex::new(
        std::collections::HashSet::<String>::new(),
    ));
    let router_for_save = model_router.clone();
    let verification_commands: Vec<String> = env_config
        .commands
        .iter()
        .filter(|c| {
            matches!(
                c.capability.as_str(),
                "type-check"
                    | "lint"
                    | "test"
                    | "targeted-test"
                    | "integration-test"
                    | "verify"
                    | "model-check"
            )
        })
        .map(|c| format!("{} {}", c.program, c.args.join(" ")))
        .collect();
    let reference_lines: Vec<String> = env_config
        .references
        .iter()
        .map(|r| format!("{}: {}", r.id, r.path))
        .collect();
    let context_mode_enabled = args.context_mode;
    let thinking_level_c = thinking_level;
    let recovery_for_tasks = recovery.clone();
    let owner_for_tasks = owner.clone();
    let team_instance_for_tasks = team_instance_id.clone();
    let team_max_active_for_tasks = team_max_active;
    let layerfs_run_exec = layerfs_run.clone();
    let executor: Arc<dyn forge_execution::TaskExecutor> = Arc::new(
        forge_execution::AsyncFnExecutor(move |task: Task| {
            let context_mode = context_mode_enabled;
            let thinking_level = thinking_level_c.clone();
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
            let stable_skill_ids = stable_skill_ids.clone();
            let task_skill_texts = task_skill_texts.clone();
            let skills_registry_for_tasks = skills_registry_for_tasks.clone();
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
            let recovery = recovery_for_tasks.clone();
            let lease_owner = owner_for_tasks.clone();
            let team_instance_id_c = team_instance_for_tasks.clone();
            let team_max_active_c = team_max_active_for_tasks;
            let generation = generation;
            let layerfs_run = layerfs_run_exec.clone();
            let verify_nodes_level = verify_nodes_level;
            async move {
                let task_id = task.id.to_string();
                let mut task_persistence = match TaskPersistence::start(storage.clone(), &task) {
                    Ok(persistence) => persistence,
                    Err(err) => {
                        eprintln!("[team][{task_id}] {err}");
                        return TaskStatus::Failed;
                    }
                };
                if let Err(err) = recovery.checkpoint_fenced(
                    run_id.as_str(),
                    &lease_owner,
                    generation,
                    "task_started",
                    Some(task_id.as_str()),
                    None,
                    None,
                    &json!({"kind": task.kind.as_str()}),
                ) {
                    eprintln!("[team][{task_id}] checkpoint failed: {err}");
                }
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
                    // Fork the integration branch so the check sees changes merged by upstream
                    // LayerFS tasks instead of the stale main workspace.
                    let verify_ws = if task.isolation == "layerfs" {
                        match layerfs_run.as_ref() {
                            Some(run) => match run.fork_task(&task_id, &task_id).await {
                                Ok(ws) => Some(ws),
                                Err(err) => {
                                    eprintln!("[team][{task_id}] verification workspace fork failed: {err}");
                                    let _ = finish_task_status(
                                        &mut task_persistence,
                                        TaskStatus::Failed,
                                    );
                                    return TaskStatus::Failed;
                                }
                            },
                            None => None,
                        }
                    } else {
                        None
                    };
                    let verify_root = verify_ws
                        .as_ref()
                        .map(|ws| ws.path.clone())
                        .unwrap_or_else(|| root.clone());
                    let plan = match engine.plan(&verify_root, level, &[]) {
                        Ok(p) => p,
                        Err(err) => {
                            eprintln!("[team][{task_id}] verification plan error: {err}");
                            if let (Some(ws), Some(run)) = (&verify_ws, layerfs_run.as_ref()) {
                                run.abort_task(ws).await;
                            }
                            let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                            return TaskStatus::Failed;
                        }
                    };
                    let result = engine
                        .execute(
                            &verify_root,
                            &plan,
                            Some(project_id_c.as_str()),
                            Some(run_id.as_str()),
                        )
                        .await;
                    if let (Some(ws), Some(run)) = (&verify_ws, layerfs_run.as_ref()) {
                        run.abort_task(ws).await;
                    }
                    match result {
                        Ok(res) if res.outcome == VerificationOutcome::Passed => {
                            eprintln!("[team][{task_id}] verification {} passed", level.as_str());
                            return finish_task_status(
                                &mut task_persistence,
                                TaskStatus::Succeeded,
                            );
                        }
                        Ok(res) => {
                            eprintln!(
                                "[team][{task_id}] verification {} {}",
                                level.as_str(),
                                res.outcome.as_str()
                            );
                            if let Some(feedback) = &res.feedback {
                                eprintln!("[team][{task_id}] {}", feedback.format_for_prompt());
                            }
                            let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                            return TaskStatus::Failed;
                        }
                        Err(err) => {
                            eprintln!("[team][{task_id}] verification error: {err}");
                            let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                            return TaskStatus::Failed;
                        }
                    }
                }
                let layerfs_task = if task.isolation == "layerfs" {
                    match layerfs_run.as_ref() {
                        Some(run) => match run.fork_task(&task_id, &task_id).await {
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
                                eprintln!("[team][{task_id}] layerfs fork failed: {err}");
                                let _ =
                                    finish_task_status(&mut task_persistence, TaskStatus::Failed);
                                return TaskStatus::Failed;
                            }
                        },
                        None => {
                            eprintln!("[team][{task_id}] layerfs isolation requested but no layerfs run is active");
                            let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                            return TaskStatus::Failed;
                        }
                    }
                } else {
                    None
                };
                let task_root = layerfs_task
                    .as_ref()
                    .map(|ws| ws.path.clone())
                    .unwrap_or_else(|| root.clone());
                let affinity = if layerfs_task.is_some() {
                    format!("layerfs:{task_id}")
                } else if let Some(ctx) = &agent_ctx {
                    format!("agent:{}", ctx.agent_id)
                } else {
                    affinity_map
                        .get(&task_id)
                        .cloned()
                        .unwrap_or_else(|| forge_execution::affinity_key(&task))
                };
                let handoffs_for_task: Vec<forge_intelligence::StructuredHandoff> = summaries
                    .lock()
                    .ok()
                    .map(|map| {
                        task.dependencies
                            .iter()
                            .filter_map(|dep| map.get(dep.as_str()).cloned())
                            .collect()
                    })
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
                                    c.contract
                                        .description
                                        .as_ref()
                                        .map(|d| format!(" — {d}"))
                                        .unwrap_or_default()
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
                    .map(|store| {
                        store
                            .verified()
                            .iter()
                            .take(12)
                            .map(|f| f.statement.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let mut pack =
                    forge_context::ContextPack::new(format!("Task {task_id}: {}", task.objective));
                pack.acceptance = acceptance_map.get(&task_id).cloned().unwrap_or_default();
                pack.owned_files = task.scope.write.clone();
                pack.contracts = contract_lines;
                pack.facts = fact_lines;
                pack.references = reference_lines.clone();
                pack.handoffs = handoffs_for_task.iter().map(|h| h.render()).collect();
                pack.verification = verification_commands.clone();
                pack.skills = skills_registry_for_tasks
                    .task_skill_ids(task.kind.skill_phase(), &task.skills)
                    .iter()
                    .filter(|id| !stable_skill_ids.contains(id))
                    .filter_map(|id| task_skill_texts.get(id).cloned())
                    .collect();
                let mut notes = vec![format!(
                    "Workspace: {} ({})",
                    task_root.display(),
                    if layerfs_task.is_some() {
                        "isolated LayerFS workspace"
                    } else {
                        "shared workspace"
                    }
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
                let team_notes: Vec<String> = storage
                    .list_mailbox(&format!("team:{run_id}"), false, 30)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|m| m.sender_id != task_id)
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
                if !team_notes.is_empty() {
                    notes.push(format!(
                        "Team notes from other tasks:\n{}",
                        team_notes.join("\n")
                    ));
                }
                notes.push(
                    "Share findings or blockers with other tasks via team_publish; read teammates' notes with team_inbox."
                        .to_string(),
                );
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
                let gateway = match ToolGateway::new(&task_root, policy.clone()).map(|g| {
                    g.with_storage(storage.clone(), Some(run_id.clone()))
                        .with_mcp_dir(data_dir.clone())
                        .with_write_scope(task.scope.write.clone())
                        .with_context_mode(context_mode)
                        .with_context_scope(root.to_string_lossy().into_owned())
                        .with_team_channel(format!("team:{run_id}"), task_id.clone())
                        .with_environment(
                            env_config.clone(),
                            env_references.clone(),
                            env_supervisor.clone(),
                            Some(env_resources.clone()),
                        )
                }) {
                    Ok(g) => Arc::new(g),
                    Err(err) => {
                        eprintln!("[team][{task_id}] gateway error: {err}");
                        if let Ok(mut pool) = worker_pool.lock() {
                            pool.complete(&worker_id, false, 0);
                        }
                        if let Some(ws) = &layerfs_task {
                            if let Some(run) = layerfs_run.as_ref() {
                                run.abort_task(ws).await;
                            }
                        }
                        let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                        return TaskStatus::Failed;
                    }
                };
                if let Err(err) = router.register(&session_id, gateway.clone()) {
                    eprintln!("[team][{task_id}] gateway registration failed: {err}");
                    let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                    return TaskStatus::Failed;
                }
                let knowledge = forge_knowledge::KnowledgeService::new(knowledge_storage);
                if let Ok((_fragment, experience_ids, knowledge_ids)) =
                    knowledge.context_fragment_with_refs(Some(project_id_c.as_str()), 4)
                {
                    if let Err(err) = knowledge.record_applied_memory(
                        run_id.as_str(),
                        Some(project_id_c.as_str()),
                        &experience_ids,
                        &knowledge_ids,
                    ) {
                        eprintln!("[team][{task_id}] failed to record applied memory: {err}");
                    }
                }
                let tier = model_tier_for_kind(task.kind.as_str());
                let chosen_candidate = model_router
                    .lock()
                    .ok()
                    .and_then(|router| router.choose(tier));
                let mut chosen_model = chosen_candidate
                    .as_ref()
                    .and_then(|c| model_ref(&c.provider, &c.id))
                    .or(model.clone());
                if !cli_model_explicit {
                    if let Some(ctx) = &agent_ctx {
                        if let (Some(provider), Some(model_id)) =
                            (&ctx.model_provider, &ctx.model_model)
                        {
                            if let Some(bound) = model_ref(provider, model_id) {
                                chosen_model = Some(bound);
                            }
                        }
                    }
                }
                let session_alive = live_sessions
                    .lock()
                    .map(|set| set.contains(&session_id))
                    .unwrap_or(false);
                let reuse_existing =
                    assignment.kind == forge_intelligence::AssignmentKind::Reused && session_alive;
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
                let mut session_tools: Vec<String> = agent_ctx
                    .as_ref()
                    .map(|ctx| ctx.tools.clone())
                    .unwrap_or_else(|| TOOL_NAMES.iter().map(|s| s.to_string()).collect());
                if context_mode {
                    forge_tools::extend_context_tools(&mut session_tools, false);
                }
                if let (Some(team_instance_id), Some(instance_id)) = (
                    &team_instance_id_c,
                    agent_ctx.as_ref().and_then(|c| c.instance_id.clone()),
                ) {
                    let max_active = team_max_active_c.unwrap_or(1);
                    loop {
                        match storage.claim_team_slot(
                            team_instance_id,
                            &instance_id,
                            max_active,
                            Some(task_id.as_str()),
                            now_millis(),
                        ) {
                            Ok(true) => break,
                            Ok(false) => {
                                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                            }
                            Err(err) => {
                                eprintln!("[team][{task_id}] team slot claim failed: {err}");
                                let _ =
                                    finish_task_status(&mut task_persistence, TaskStatus::Failed);
                                return TaskStatus::Failed;
                            }
                        }
                    }
                }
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
                            thinking_level: thinking_level.clone(),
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
                        if let Some(instance_id) =
                            agent_ctx.as_ref().and_then(|c| c.instance_id.as_deref())
                        {
                            let _ = storage.update_agent_instance_status(
                                instance_id,
                                AgentInstanceStatus::Failed,
                                Some(task_id.as_str()),
                                now_millis(),
                            );
                        }
                        router.unregister_if(&session_id, &gateway);
                        if let Ok(mut pool) = worker_pool.lock() {
                            pool.complete(&worker_id, false, 0);
                        }
                        if let Some(ws) = &layerfs_task {
                            if let Some(run) = layerfs_run.as_ref() {
                                run.abort_task(ws).await;
                            }
                        }
                        let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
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
                        let _ = storage.set_agent_instance_session(
                            instance_id,
                            Some(session_id.as_str()),
                            now_millis(),
                        );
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
                    if let Some(instance_id) =
                        agent_ctx.as_ref().and_then(|c| c.instance_id.as_deref())
                    {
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
                    router.unregister_if(&session_id, &gateway);
                    if let Ok(mut pool) = worker_pool.lock() {
                        pool.complete(&worker_id, false, estimated_tokens);
                    }
                    if let Some(ws) = &layerfs_task {
                        if let Some(run) = layerfs_run.as_ref() {
                            run.abort_task(ws).await;
                        }
                    }
                    let _ = finish_task_status(&mut task_persistence, TaskStatus::Failed);
                    return TaskStatus::Failed;
                }
                let mut status = TaskStatus::Succeeded;
                let mut summary_all = String::new();
                let mut summary_last = String::new();
                let mut edit_calls: u32 = 0;
                let mut submitted_status: Option<String> = None;
                let mut edit_files: Vec<String> = Vec::new();
                let mut tool_paths: HashMap<String, String> = HashMap::new();
                let mut progress =
                    forge_intelligence::ProgressTracker::new(progress_policy.clone());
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
                    if event_field(p, "sessionId") != session_id
                        || event_field(p, "invocationId") != invocation_id
                    {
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
                                    p.get("arguments")
                                        .and_then(|a| a.get("path"))
                                        .and_then(|v| v.as_str()),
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
                            let args = p
                                .get("arguments")
                                .cloned()
                                .unwrap_or(Value::Null)
                                .to_string();
                            let truncated: String = args.chars().take(160).collect();
                            let ellipsis = if args.chars().count() > 160 {
                                "…"
                            } else {
                                ""
                            };
                            eprintln!("[team][{task_id}] → {} {}{}", name, truncated, ellipsis);
                        }
                        "agent.usage" => {
                            if let Some(usage) = p.get("usage") {
                                let input =
                                    usage.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
                                let output =
                                    usage.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
                                let cache_read =
                                    usage.get("cacheRead").and_then(|v| v.as_u64()).unwrap_or(0);
                                let cache_write = usage
                                    .get("cacheWrite")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                requests += 1;
                                max_input = max_input.max(input);
                                total_input += input;
                                total_output += output;
                                total_cache_read += cache_read;
                                total_cache_write += cache_write;
                                let latency = p
                                    .pointer("/timing/totalMs")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                eprintln!("[team][{task_id}] usage in={input} out={output} cache_read={cache_read} cache_write={cache_write} latency_ms={latency}");
                            }
                            record_model_usage(
                                &span_storage,
                                run_id.as_str(),
                                Some(task_id.as_str()),
                                p,
                            );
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
                            let is_error =
                                p.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                            if !is_error && (name == "write_file" || name == "edit_file") {
                                edit_calls += 1;
                                progress.record_edit();
                                if let Some(call_id) = p.get("toolCallId").and_then(|v| v.as_str())
                                {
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
                        eprintln!(
                            "[team][{task_id}] {}: worker reported {}",
                            status.as_str(),
                            submitted_status.as_deref().unwrap_or("")
                        );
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
                if let Some(ws) = &layerfs_task {
                    if let Some(run) = layerfs_run.as_ref() {
                        if status == TaskStatus::Succeeded {
                            match run.commit_task(ws, &format!("task {task_id}")).await {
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
                                    if let Some(level) = verify_nodes_level {
                                        match shift_left_verify(
                                            engine.as_ref(),
                                            &ws.path,
                                            level,
                                            &edit_files,
                                            project_id_c.as_str(),
                                            run_id.as_str(),
                                        )
                                        .await
                                        {
                                            Ok(None) => {
                                                eprintln!("[team][{task_id}] shift-left verification {} passed/skipped", level.as_str());
                                            }
                                            Ok(Some(feedback)) => {
                                                eprintln!("[team][{task_id}] {feedback}");
                                                status = TaskStatus::Failed;
                                                summary_last = feedback.clone();
                                                summary_all = feedback;
                                            }
                                            Err(err) => {
                                                eprintln!("[team][{task_id}] shift-left verification error: {err}");
                                                status = TaskStatus::Failed;
                                                summary_last =
                                                    format!("shift-left verification error: {err}");
                                                summary_all = summary_last.clone();
                                            }
                                        }
                                    }
                                    if status == TaskStatus::Succeeded {
                                        if let Err(err) =
                                            run.merge_task(ws, &format!("task {task_id}")).await
                                        {
                                            eprintln!(
                                                "[team][{task_id}] layerfs merge failed: {err}"
                                            );
                                            status = TaskStatus::Failed;
                                            summary_last = format!("layerfs merge failed: {err}");
                                            summary_all = summary_last.clone();
                                        }
                                    } else {
                                        run.abort_task(ws).await;
                                    }
                                }
                                Err(err) => {
                                    eprintln!("[team][{task_id}] layerfs commit failed: {err}");
                                    status = TaskStatus::Failed;
                                    summary_last = format!("layerfs commit failed: {err}");
                                    summary_all = summary_last.clone();
                                    run.abort_task(ws).await;
                                }
                            }
                        } else {
                            run.abort_task(ws).await;
                        }
                    }
                } else if status == TaskStatus::Succeeded
                    && task.kind != TaskKind::Verify
                    && !task.scope.write.is_empty()
                {
                    if let Some(level) = verify_nodes_level {
                        match shift_left_verify(
                            engine.as_ref(),
                            &root,
                            level,
                            &edit_files,
                            project_id_c.as_str(),
                            run_id.as_str(),
                        )
                        .await
                        {
                            Ok(None) => {
                                eprintln!(
                                    "[team][{task_id}] shift-left verification {} passed/skipped",
                                    level.as_str()
                                );
                            }
                            Ok(Some(feedback)) => {
                                eprintln!("[team][{task_id}] {feedback}");
                                status = TaskStatus::Failed;
                                summary_last = feedback.clone();
                                summary_all = feedback;
                            }
                            Err(err) => {
                                eprintln!("[team][{task_id}] shift-left verification error: {err}");
                                status = TaskStatus::Failed;
                                summary_last = format!("shift-left verification error: {err}");
                                summary_all = summary_last.clone();
                            }
                        }
                    }
                }
                if let Err(err) = task_persistence.finish(status) {
                    eprintln!("[team][{task_id}] {err}");
                    let save_note = format!("结果保存失败: {err}");
                    summary_last = if summary_last.trim().is_empty() {
                        save_note.clone()
                    } else {
                        format!("{}; {save_note}", summary_last.trim())
                    };
                    summary_all = if summary_all.trim().is_empty() {
                        save_note
                    } else {
                        format!("{}; {save_note}", summary_all.trim())
                    };
                    status = TaskStatus::Failed;
                }
                if let Err(err) = recovery.checkpoint_fenced(
                    run_id.as_str(),
                    &lease_owner,
                    generation,
                    "task_finished",
                    Some(task_id.as_str()),
                    None,
                    None,
                    &json!({"status": status.as_str(), "edits": edit_calls}),
                ) {
                    eprintln!("[team][{task_id}] checkpoint failed: {err}");
                }
                let final_text = pick_worker_summary(&summary_last, &summary_all, status.as_str());
                let trimmed: String = final_text.chars().take(1200).collect();
                if let Ok(mut store) = facts.lock() {
                    for path in &edit_files {
                        store.invalidate_path(path);
                    }
                    if !trimmed.is_empty() {
                        store.add(
                            &format!(
                                "Task {task_id} {}: {}",
                                status.as_str(),
                                trimmed.chars().take(240).collect::<String>()
                            ),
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
                            let consumers: Vec<String> = ready
                                .iter()
                                .flat_map(|id| registry.consumers_of(id))
                                .collect();
                            eprintln!(
                                "[team][{task_id}] contracts ready: {} (consumers: {})",
                                ready.join(","),
                                consumers.join(",")
                            );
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
                    open_issues: if status == TaskStatus::Succeeded {
                        vec![]
                    } else {
                        vec![trimmed.chars().take(240).collect()]
                    },
                    verification: None,
                };
                let handoff_dir = run_dir.join("handoffs");
                let _ = std::fs::create_dir_all(&handoff_dir);
                if let Ok(text) = serde_json::to_string_pretty(&handoff) {
                    let _ = std::fs::write(handoff_dir.join(format!("{task_id}.json")), text);
                }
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
                        let _ = storage.update_agent_instance_status(
                            instance_id,
                            final_status,
                            None,
                            now_millis(),
                        );
                    }
                }
                if let Ok(mut pool) = worker_pool.lock() {
                    pool.complete(
                        &worker_id,
                        status == TaskStatus::Succeeded,
                        max_input.max(estimated_tokens as u64) as usize,
                    );
                }
                let keep_session = status == TaskStatus::Succeeded && layerfs_task.is_none();
                if !keep_session {
                    let _ = rt.close_session(&session_id).await;
                    if let Ok(mut set) = live_sessions.lock() {
                        set.remove(&session_id);
                    }
                    router.unregister_if(&session_id, &gateway);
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
                eprintln!(
                    "[team][{task_id}] {} {}",
                    status.as_str(),
                    trimmed
                        .chars()
                        .take(400)
                        .collect::<String>()
                        .replace('\n', " ")
                );
                status
            }
        }),
    );
    let (scheduler, actor) = forge_execution::SchedulerHandle::spawn();
    let actor_task = tokio::spawn(actor.run());
    let final_graph = scheduler
        .submit(
            graph,
            SchedulerConfig {
                max_concurrent: effective_max_agents,
                resources: args.resources.clone(),
            },
            executor,
        )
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
            remaining_tasks.push(format!(
                "{}: {} ({})",
                task.id,
                task.objective,
                task.status.as_str()
            ));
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
                failures += 1;
                remaining_tasks.push(format!("layerfs finish: {err}"));
            }
        }
    }
    let mut exit_code = if failures == 0 { 0 } else { 1 };
    if failures == 0 {
        if let Some(level) = args.verify {
            let _ = forge.runs.transition(&mut run, RunStatus::Verifying);
            let passed = run_verification(
                &forge,
                &root,
                level,
                &[],
                project.id.as_str(),
                run.id.as_str(),
                true,
            )
            .await?;
            let _ = forge.runs.transition(
                &mut run,
                if passed {
                    RunStatus::Completed
                } else {
                    RunStatus::Failed
                },
            );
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
    let final_status = run.status.as_str().to_string();
    if let Err(err) = recovery.finish_fenced(
        run.id.as_str(),
        &owner,
        generation,
        &final_status,
        &final_status,
        &json!({"failures": failures, "status": final_status}),
    ) {
        eprintln!("[team] failed to record resume completion: {err}");
    }
    if let Some(guard) = lease_guard.take() {
        let mut guard = guard;
        guard.release();
    }
    if let Some(heartbeat) = heartbeat.take() {
        heartbeat.stop();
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
    eprintln!(
        "[team] run {} finished with {} failure(s)",
        run.id, failures
    );
    Ok(exit_code)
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
