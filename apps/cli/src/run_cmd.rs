use crate::cli_support::*;
use crate::misc_cli::*;
use crate::team_run::*;
use forge_application::{default_data_dir, Forge, RunLeaseGuard};
use forge_context::{assemble_context, ContextItem};
use forge_domain::*;
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_runtime::{PiRuntime, RuntimeOptions, ToolHandler};
use forge_store::AgentSessionRecord;
use forge_tools::*;
use forge_verification::VerificationOutcome;
use forge_workspace::WorkspaceManager;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub(crate) fn build_context(
    objective_phase: &str,
    base: &str,
    forge: &Forge,
    project_id: &str,
    project_root: &Path,
    run_id: Option<&str>,
    skill_filter: Option<&[String]>,
) -> Result<String, String> {
    let registry =
        load_skill_registry_for_project(forge.data_dir(), Some(project_id)).unwrap_or_default();
    let mut items =
        vec![
            ContextItem::new("base-instructions", "instruction", base, 100, 1.0, true)
                .with_confidence(1.0),
        ];
    let (selected_skills, skill_limit): (Vec<&forge_context::Skill>, usize) = match skill_filter {
        Some(ids) if !ids.is_empty() => (ids.iter().filter_map(|id| registry.get(id)).collect(), 4),
        _ => (registry.select_for_phase(objective_phase), 2),
    };
    for skill in selected_skills.into_iter().take(skill_limit) {
        let content: String = skill
            .content
            .chars()
            .take(skill.max_context_tokens * 3)
            .collect();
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
        items.push(ContextItem::new(
            &item.id,
            &item.kind,
            item.content,
            item.priority,
            item.relevance,
            item.required,
        ));
    }
    let knowledge = forge.knowledge();
    let (fragment, applied_experience_ids, applied_knowledge_ids) = knowledge
        .context_fragment_with_refs(Some(project_id), 6)
        .unwrap_or_default();
    let mut applied_memory: Option<(Vec<String>, Vec<String>)> = None;
    if !fragment.trim().is_empty() {
        items.push(ContextItem::new(
            "project-knowledge",
            "knowledge",
            fragment,
            72,
            0.8,
            false,
        ));
        applied_memory = Some((applied_experience_ids, applied_knowledge_ids));
    }
    let budget = forge
        .evolution()
        .context_budget_for_project(Some(project_id), 8000);
    let artifact = assemble_context(items, budget)?;
    if let Some(run_id) = run_id {
        if artifact
            .manifest
            .iter()
            .any(|(_, id, _)| id == "project-knowledge")
        {
            if let Some((experiences, knowledge_ids)) = &applied_memory {
                if let Err(err) = knowledge.record_applied_memory(
                    run_id,
                    Some(project_id),
                    experiences,
                    knowledge_ids,
                ) {
                    eprintln!("[evolve] failed to record applied memory: {err}");
                }
            }
        }
        forge.record_context_manifest(
            run_id,
            Some(project_id),
            "cli-run",
            budget,
            artifact.used_tokens,
            &artifact.manifest,
            &artifact.dropped,
        );
    }
    eprintln!(
        "[forge] context tokens≈{} items={:?}",
        artifact.used_tokens,
        artifact
            .manifest
            .iter()
            .map(|(k, id, _)| format!("{k}:{id}"))
            .collect::<Vec<_>>()
    );
    Ok(artifact.text)
}

pub(crate) async fn cmd_run(args: Vec<String>) -> Result<i32, String> {
    let mut args = parse_run_args(args)?;
    let mut resume_state: Option<RunResumeState> = None;
    let mut resume_payload: Option<RunResumePayload> = None;
    if let Some(run_id) = args.resume_run.clone() {
        let forge = Forge::open(&args.data_dir).map_err(|e| e.to_string())?;
        let state = forge
            .recovery()
            .get_state(&run_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("run {run_id} has no persisted resume state; cannot resume"))?;
        if state.kind != "run" {
            return Err(format!(
                "run {run_id} is a '{}' run; resume it with `forge team --resume-run {run_id}`",
                state.kind
            ));
        }
        let payload: RunResumePayload = serde_json::from_str(&state.resume_payload_json)
            .map_err(|e| format!("invalid resume payload for run {run_id}: {e}"))?;
        if !payload.workspace.is_empty() {
            args.workspace = PathBuf::from(&payload.workspace);
            args.workspace_explicit = true;
        }
        args.provider = payload.provider.clone();
        args.model = payload.model.clone();
        if !payload.system_prompt.is_empty() {
            args.system_prompt = payload.system_prompt.clone();
        }
        args.read_only = payload.read_only;
        args.ask = payload.ask;
        args.context_mode = payload.context_mode;
        args.worktree = payload.worktree;
        args.verify = payload.verify.as_deref().and_then(VerificationLevel::parse);
        args.mission = payload.mission.clone();
        args.agent = payload.agent.clone();
        args.conversation = payload.conversation.clone();
        args.prompt = payload.prompt.clone();
        resume_state = Some(state);
        resume_payload = Some(payload);
    }
    let is_resume = resume_state.is_some();
    if !is_resume && !args.context_mode {
        args.context_mode = remembered_context_mode(&args.data_dir);
    }
    let thinking_level =
        Some(remembered_thinking_level(&args.data_dir).unwrap_or_else(|| "medium".into()));
    let forge = Forge::open(&args.data_dir).map_err(|e| e.to_string())?;
    let recovery = forge.recovery();
    let runtime_dir = resolve_active_runtime_dir(&forge, &args.runtime_dir);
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
            eprintln!(
                "[forge] agent={} rev={} ({})",
                def.id, rev.revision, rev.identity.name
            );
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

    if !is_resume {
        if let Some(session_id) = &args.resume {
            if let Some(record) = forge
                .storage
                .get_agent_session(session_id)
                .map_err(|e| e.to_string())?
            {
                if !args.workspace_explicit {
                    args.workspace = PathBuf::from(&record.workspace_root);
                }
            } else {
                return Err(format!("session not found: {session_id}"));
            }
        }
    }

    let project_root = args
        .workspace
        .canonicalize()
        .map_err(|e| format!("cannot open workspace {}: {e}", args.workspace.display()))?;
    let project = forge
        .projects
        .open_project(&project_root)
        .map_err(|e| e.to_string())?;
    let environment = prepare_execution_environment(&project_root, &args.data_dir)?;
    let base_revision = if let Some(payload) = &resume_payload {
        payload.base_revision.clone()
    } else {
        WorkspaceManager::head(&project_root).await.ok().flatten()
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
                    "[forge] stored start snapshot unavailable; capturing current workspace state"
                );
                object_store
                    .capture_snapshot(
                        &project.id,
                        &project_root,
                        &forge_artifacts::CaptureOptions::default(),
                    )
                    .ok()
            }
        }
    } else {
        match object_store.capture_snapshot(
            &project.id,
            &project_root,
            &forge_artifacts::CaptureOptions::default(),
        ) {
            Ok(snapshot) => {
                eprintln!(
                    "[forge] snapshot start={} files={} source={}",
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
                eprintln!("[forge] snapshot capture unavailable: {err}");
                None
            }
        }
    };
    let start_snapshot_id = start_snapshot.as_ref().map(|s| s.id.to_string());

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
                &args.prompt,
                ExecutionStrategy::Focused,
                RiskLevel::Low,
                base_revision.clone(),
            )
            .map_err(|e| e.to_string())?;
        eprintln!("[forge] project={} run={}", project.name, run.id);
        run
    };
    if run.status.is_terminal() {
        return Err(format!(
            "run {} is already terminal (status={})",
            run.id,
            run.status.as_str()
        ));
    }
    if !is_resume {
        if let Some(cid) = &conversation_id {
            if let Err(err) = conversation_service.link_run(cid, &run.id) {
                eprintln!("[forge] failed to link run to conversation: {err}");
            }
        }
    }

    let mut workspace_root = project_root.clone();
    let mut layerfs_single: Option<(
        Arc<forge_workspace::LayerFsRun>,
        forge_workspace::LayerFsTaskWorkspace,
    )> = None;
    if is_resume {
        if let Some(state) = &resume_state {
            if !state.workspace_root.is_empty() {
                let candidate = PathBuf::from(&state.workspace_root);
                if candidate.is_dir() {
                    workspace_root = candidate.canonicalize().unwrap_or(candidate);
                }
            }
        }
    } else if args.worktree {
        let cfg = forge_workspace::LayerFsConfig::for_data_dir(&args.data_dir)
            .map_err(|e| e.to_string())?;
        let lfs_run = Arc::new(
            forge_workspace::LayerFsRun::start(
                cfg,
                forge.storage.clone(),
                &args.data_dir,
                project.id.as_str(),
                &project_root,
                run.id.as_str(),
            )
            .await
            .map_err(|e| format!("layerfs workspace start failed: {e}"))?,
        );
        let ws = lfs_run
            .fork_task(run.id.as_str(), "run")
            .await
            .map_err(|e| e.to_string())?;
        eprintln!(
            "[forge] layerfs branch={} workspace={} path={}",
            ws.branch,
            ws.workspace,
            ws.path.display()
        );
        workspace_root = ws.path.clone();
        layerfs_single = Some((lfs_run, ws));
    }

    let session_id = if let Some(state) = &resume_state {
        state
            .session_id
            .clone()
            .or_else(|| args.resume.clone())
            .unwrap_or_else(|| format!("session-{}", run.id))
    } else {
        args.resume
            .clone()
            .unwrap_or_else(|| format!("session-{}", run.id))
    };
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
            "[forge] resume run={} generation={} phase={} checkpoints={} completed_tasks={} pending_tasks={} edits_applied={} edits_conflicts={} processes_checked={}",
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
                eprintln!("[forge] reconcile: {entry}");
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
        let mut payload = RunResumePayload::from_args(&args);
        payload.workspace = project_root.to_string_lossy().into_owned();
        payload.base_revision = base_revision.clone();
        payload.start_snapshot_id = start_snapshot_id.clone();
        let payload_value = serde_json::to_value(&payload).map_err(|e| e.to_string())?;
        recovery
            .start_run(
                run.id.as_str(),
                "run",
                Some(session_id.as_str()),
                &workspace_root.to_string_lossy(),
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

    let (evo_max_read_chars, evo_default_timeout) = forge.evolution().tool_runtime_limits();
    let gateway = Arc::new(
        ToolGateway::new(&workspace_root, policy_from_flags(args.read_only, args.ask))
            .map_err(|e| e.to_string())?
            .with_storage(forge.storage.clone(), Some(run.id.clone()))
            .with_mcp_dir(args.data_dir.clone())
            .with_context_mode(args.context_mode)
            .with_context_scope(project_root.to_string_lossy().into_owned())
            .with_runtime_tool_limits(evo_max_read_chars, evo_default_timeout)
            .with_environment(
                environment.config,
                environment.references,
                environment.supervisor,
                Some(environment.resources),
            ),
    );
    let (runtime, pi_sdk_version) = start_runtime(
        runtime_dir.clone(),
        args.data_dir.clone(),
        Arc::new(SharedGateway(gateway)),
    )
    .await?;

    let invocation_id = format!("invocation-{}-gen{}", run.id, generation);
    let agent_model = agent_revision.as_ref().and_then(|rev| {
        match (&rev.model_policy.provider, &rev.model_policy.model) {
            (Some(p), Some(m)) => Some((p.as_str(), m.as_str())),
            _ => None,
        }
    });
    let model = resolve_run_model_with_agent(
        args.provider.as_deref(),
        args.model.as_deref(),
        &args.data_dir,
        agent_model,
    )?;
    let conversation_context = match &conversation_id {
        Some(cid) => conversation_service
            .context_text(cid, 6000)
            .unwrap_or_else(|err| {
                eprintln!("[forge] conversation context unavailable: {err}");
                String::new()
            }),
        None => String::new(),
    };
    let mut base_prompt = match &args.mission {
        Some(mission_id) => match forge_application::MissionService::new(forge.storage.clone())
            .resume_context(mission_id)
        {
            Ok(ctx) => format!("{ctx}\n\n{}", args.system_prompt),
            Err(err) => {
                eprintln!("[forge] mission context unavailable: {err}");
                args.system_prompt.clone()
            }
        },
        None => args.system_prompt.clone(),
    };
    if let Some(rev) = &agent_revision {
        if !rev.instructions.trim().is_empty() {
            base_prompt = format!("{}\n\n{}", rev.instructions.trim(), base_prompt);
        }
    }
    if !conversation_context.is_empty() {
        base_prompt = format!(
            "Conversation history (oldest to newest):\n{conversation_context}\n\n{base_prompt}"
        );
    }
    if args.context_mode {
        base_prompt = format!(
            "{base_prompt}\n\n{}",
            forge_tools::CONTEXT_MODE_INSTRUCTIONS
        );
    }
    let agent_skills = agent_revision
        .as_ref()
        .map(|r| r.skills.all())
        .filter(|v| !v.is_empty());
    let mut session_tools: Vec<String> = match &agent_revision {
        Some(rev) => {
            let resolution = forge_application::resolve_agent_tools(rev, TOOL_NAMES);
            for warning in &resolution.warnings {
                eprintln!("[forge] agent tool warning: {warning}");
            }
            resolution.tools
        }
        None => TOOL_NAMES.iter().map(|s| s.to_string()).collect(),
    };
    if args.context_mode {
        let allow_exec = session_tools.iter().any(|name| name == "run_command");
        forge_tools::extend_context_tools(&mut session_tools, allow_exec);
    }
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
    let restore = args.resume.is_some() || (is_resume && session_dir_has_files(&session_dir));
    let manifest_skills = session_skills.clone();
    let manifest_tools = session_tools.clone();
    let created = runtime
        .create_session(SessionCreateParams {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: workspace_root.to_string_lossy().into_owned(),
            system_prompt: assembled_system_prompt,
            model: model.clone(),
            thinking_level: thinking_level.clone(),
            skills: session_skills,
            tools: session_tools,
            persistence: Some(SessionPersistence {
                mode: "persistent".into(),
                directory: Some(session_dir.to_string_lossy().into_owned()),
                restore,
            }),
        })
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[forge] session={} model={} file={}",
        created.session_id,
        created
            .model
            .as_ref()
            .map(|m| format!("{}/{}", m.provider, m.id))
            .unwrap_or_else(|| "default".into()),
        created
            .session_file
            .clone()
            .unwrap_or_else(|| "memory".into())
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
        "context_mode": args.context_mode,
        "worktree": args.worktree,
        "verify": args.verify.map(|v| v.as_str()),
        "resume": args.resume.is_some(),
    });
    if !is_resume {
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
            &runtime_dir,
            start_snapshot.as_ref(),
            manifest_policy,
            Some(pi_sdk_version.as_str()),
            None,
            Vec::new(),
        ) {
            eprintln!("[forge] execution manifest unavailable: {err}");
        }
    }
    if let Err(err) = recovery.checkpoint_fenced(
        run.id.as_str(),
        &owner,
        generation,
        "session_created",
        None,
        Some(&session_id),
        start_snapshot_id.as_deref(),
        &json!({
            "model": created.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)),
            "restore": restore,
            "resumed": is_resume,
        }),
    ) {
        eprintln!("[forge] checkpoint failed: {err}");
    }

    install_ctrl_c(&runtime, &session_id);

    let mut prompt_images: Vec<forge_protocol::runtime::PromptImage> = Vec::new();
    if let Some(cid) = &conversation_id {
        if !is_resume {
            if let Err(err) = conversation_service.send_message(
                cid,
                SenderKind::User,
                None,
                &args.prompt,
                &[],
                None,
            ) {
                eprintln!("[forge] failed to record user message: {err}");
            }
        }
        match conversation_service.recent_image_attachments(cid, 4) {
            Ok(images) => {
                for att in images {
                    match conversation_service.attachment_bytes(&att) {
                        Ok(bytes) => prompt_images.push(forge_protocol::runtime::PromptImage {
                            data: forge_application::base64_encode(&bytes),
                            mime_type: att.media_type.clone(),
                        }),
                        Err(err) => {
                            eprintln!("[forge] image {} unavailable: {err}", att.display_name)
                        }
                    }
                }
            }
            Err(err) => eprintln!("[forge] failed to load conversation images: {err}"),
        }
        if !prompt_images.is_empty() {
            eprintln!(
                "[forge] attached {} image(s) from conversation",
                prompt_images.len()
            );
        }
    }

    let prompt_text = if is_resume {
        if restore {
            format!(
                "Resume interrupted run {}. The prior session history and workspace state have been restored. Continue the original task from where it stopped without repeating completed work. Original request:\n\n{}",
                run.id, args.prompt
            )
        } else {
            format!(
                "Resume interrupted run {} in a fresh session. The workspace may already contain partial work from the interrupted attempt; reconcile it before continuing. Original request:\n\n{}",
                run.id, args.prompt
            )
        }
    } else {
        args.prompt.clone()
    };
    let mut events = runtime.subscribe();
    let accepted = runtime
        .prompt_with_images(&session_id, &invocation_id, &prompt_text, prompt_images)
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
        let event = tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {
                if heartbeat.as_ref().map(|h| h.lost()).unwrap_or(false) {
                    let _ = runtime.abort(&session_id).await;
                    failure_message = Some("lease lost; execution stopped".into());
                    agent_failed = true;
                    break;
                }
                continue;
            }
            received = events.recv() => match received {
                Ok(e) => e,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    eprintln!("[forge] dropped {n} events");
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    return Err("runtime event stream closed".into())
                }
            },
        };
        let params = &event.params;
        if event_field(params, "sessionId") != session_id
            || event_field(params, "invocationId") != invocation_id
        {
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
                let tool_name = event_field(params, "name");
                let tool_call_id = params
                    .get("toolCallId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                eprintln!(
                    "\n[forge] → {}({})",
                    tool_name,
                    params.get("arguments").cloned().unwrap_or(Value::Null)
                );
                if let Err(err) = recovery.checkpoint_fenced(
                    run.id.as_str(),
                    &owner,
                    generation,
                    "tool_started",
                    None,
                    Some(&session_id),
                    start_snapshot_id.as_deref(),
                    &json!({"tool": tool_name, "tool_call_id": tool_call_id}),
                ) {
                    eprintln!("[forge] checkpoint failed: {err}");
                }
            }
            "agent.toolFinished" => {
                let tool_name = event_field(params, "name");
                let ok = !params
                    .get("isError")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let tool_call_id = params
                    .get("toolCallId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                eprintln!(
                    "[forge] ← {} {}",
                    tool_name,
                    if ok { "ok" } else { "error" }
                );
                if let Err(err) = recovery.checkpoint_fenced(
                    run.id.as_str(),
                    &owner,
                    generation,
                    "tool_finished",
                    None,
                    Some(&session_id),
                    start_snapshot_id.as_deref(),
                    &json!({"tool": tool_name, "tool_call_id": tool_call_id, "is_error": !ok}),
                ) {
                    eprintln!("[forge] checkpoint failed: {err}");
                }
            }
            "agent.usage" => {
                if let Some(usage) = params.get("usage") {
                    let cache_read = usage.get("cacheRead").and_then(|v| v.as_u64()).unwrap_or(0);
                    let latency = params
                        .pointer("/timing/totalMs")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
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
                if let Err(err) = recovery.checkpoint_fenced(
                    run.id.as_str(),
                    &owner,
                    generation,
                    "agent_completed",
                    None,
                    Some(&session_id),
                    start_snapshot_id.as_deref(),
                    &json!({"assistant_chars": assistant_text.chars().count()}),
                ) {
                    eprintln!("[forge] checkpoint failed: {err}");
                }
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

    let mut exit_code = if agent_failed {
        1
    } else if cancelled {
        130
    } else {
        0
    };
    let mut layerfs_failed = false;
    if let Some((lfs_run, ws)) = layerfs_single.take() {
        match lfs_run.commit_task(&ws, &format!("run {}", run.id)).await {
            Ok(_) => {
                let export = args
                    .data_dir
                    .join("layerfs")
                    .join("worktrees")
                    .join(project.id.as_str())
                    .join(run.id.as_str());
                match lfs_run.export_kept(&ws, &export).await {
                    Ok(path) => {
                        eprintln!("[forge] layerfs export={} (kept after run)", path.display());
                        workspace_root = path;
                    }
                    Err(err) => {
                        eprintln!("[forge] layerfs export failed: {err}");
                        layerfs_failed = true;
                        exit_code = 1;
                        lfs_run.abort_task(&ws).await;
                    }
                }
            }
            Err(err) => {
                eprintln!("[forge] layerfs commit failed: {err}");
                layerfs_failed = true;
                exit_code = 1;
                lfs_run.abort_task(&ws).await;
            }
        }
    }
    if agent_failed || layerfs_failed {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
    } else if cancelled {
        let _ = forge.runs.transition(&mut run, RunStatus::Cancelled);
    } else if let Some(level) = args.verify {
        let _ = forge.runs.transition(&mut run, RunStatus::Verifying);
        match run_verification(
            &forge,
            &workspace_root,
            level,
            &[],
            project.id.as_str(),
            run.id.as_str(),
            true,
        )
        .await
        {
            Ok(passed) => {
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
        let remaining = if run.status == RunStatus::Completed {
            String::new()
        } else {
            run.status.as_str().to_string()
        };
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
    let final_status = run.status.as_str().to_string();
    if let Err(err) = recovery.finish_fenced(
        run.id.as_str(),
        &owner,
        generation,
        &final_status,
        &final_status,
        &json!({"exit_code": exit_code, "status": final_status}),
    ) {
        eprintln!("[forge] failed to record resume completion: {err}");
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
        &workspace_root,
    )
    .await;
    run_evolution(&forge, run.id.as_str());
    collect_run_observations(&forge, run.id.as_str());
    eprintln!(
        "[forge] run {} finished with status {}",
        run.id,
        run.status.as_str()
    );
    Ok(exit_code)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn record_execution_manifest(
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
    let skill_registry = load_skill_registry(forge.data_dir()).unwrap_or_default();
    for id in skill_ids {
        match skill_registry.get(id) {
            Some(skill) => manifest.skills.push(SkillRevisionRef {
                skill_id: skill.id.clone(),
                version: skill.version.clone(),
            }),
            None => unavailable.push(format!(
                "skill '{id}' not found in resources; version unavailable"
            )),
        }
    }
    if let Ok(items) = forge
        .knowledge()
        .list_knowledge(Some(project_id.as_str()), 8)
    {
        for item in items {
            manifest.knowledge.push(KnowledgeRevisionRef {
                knowledge_id: item.id,
                revision: 0,
            });
        }
        if !manifest.knowledge.is_empty() {
            unavailable.push(
                "knowledge revisions are not versioned yet; ids recorded with revision 0".into(),
            );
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
    let stored = forge
        .manifests()
        .record(manifest)
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[forge] manifest run={} fingerprint={} snapshot={}",
        stored.run_id,
        stored.fingerprint,
        stored
            .project_snapshot
            .as_ref()
            .map(|s| s.as_str())
            .unwrap_or("-")
    );
    Ok(stored)
}

pub(crate) async fn capture_run_change_set(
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
    let created = diff
        .changes
        .iter()
        .filter(|c| c.kind == SnapshotChangeKind::Created)
        .count();
    let modified = diff
        .changes
        .iter()
        .filter(|c| c.kind == SnapshotChangeKind::Modified)
        .count();
    let deleted = diff
        .changes
        .iter()
        .filter(|c| c.kind == SnapshotChangeKind::Deleted)
        .count();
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

pub(crate) fn collect_run_observations(forge: &Forge, run_id: &str) {
    match forge.observe_run(run_id) {
        Ok((observations, opportunities)) => {
            if observations > 0 || opportunities > 0 {
                eprintln!(
                    "[forge] observations run={run_id} count={observations} opportunities={opportunities}"
                );
            }
        }
        Err(err) => eprintln!("[forge] observation collection unavailable: {err}"),
    }
}

fn session_dir_has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

pub(crate) async fn start_runtime(
    runtime_dir: PathBuf,
    data_dir: PathBuf,
    handler: Arc<dyn ToolHandler>,
) -> Result<(Arc<PiRuntime>, String), String> {
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir,
            agent_dir: data_dir.join("pi"),
            tool_handler: handler,
            stderr_prefix: "pi".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    let info = runtime
        .initialize(env!("CARGO_PKG_VERSION"))
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[forge] runtime={} sdk={} protocol={}",
        info.runtime, info.sdk_version, info.protocol_version
    );
    Ok((runtime, info.sdk_version))
}

pub(crate) fn install_ctrl_c(runtime: &Arc<PiRuntime>, session_id: &str) {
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

pub(crate) async fn run_verification(
    forge: &Forge,
    project_root: &Path,
    level: VerificationLevel,
    changed: &[String],
    project_id: &str,
    run_id: &str,
    use_cache: bool,
) -> Result<bool, String> {
    let plan = forge
        .verification
        .plan(project_root, level, changed)
        .map_err(|e| e.to_string())?;
    println!(
        "[verify] level={} revision={}",
        plan.level.as_str(),
        plan.revision
    );
    for rationale in &plan.rationale {
        println!("[verify] rationale: {rationale}");
    }
    for check in &plan.checks {
        println!(
            "[verify] check {} ({}): {} {}",
            check.id,
            check.kind,
            check.program,
            check.args.join(" ")
        );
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
        println!(
            "[verify] {} {} ({} ms)",
            check.outcome.as_str(),
            check.check_id,
            check.duration_ms
        );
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

pub(crate) async fn cmd_verify(args: Vec<String>) -> Result<i32, String> {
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
                level =
                    VerificationLevel::parse(&value).ok_or(format!("invalid level: {value}"))?;
            }
            "--changed" => changed.push(next("--changed")?),
            "--no-cache" => use_cache = false,
            other => return Err(format!("unknown verify option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;
    let passed = run_verification(
        &forge,
        &root,
        level,
        &changed,
        project.id.as_str(),
        "",
        use_cache,
    )
    .await?;
    Ok(if passed { 0 } else { 1 })
}
