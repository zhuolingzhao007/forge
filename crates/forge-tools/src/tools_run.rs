use super::*;
use crate::helpers::*;

pub(crate) struct CommandOutcome {
    pub(crate) output: forge_environment::ProcessOutput,
    pub(crate) timeout_secs: u64,
    pub(crate) resource_wait_ms: u64,
    pub(crate) resource_keys: Vec<String>,
}

impl ToolGateway {
    fn check_sandbox(&self, program: &str, args: &[String]) -> Result<(), ToolFailure> {
        if self.sandbox_tier == SandboxTier::Off {
            return Ok(());
        }
        let base = forge_environment::program_base(program);
        if matches!(base.as_str(), "sudo" | "doas") {
            return Err(ToolFailure::new(
                "SANDBOX_DENIED",
                format!(
                    "sandbox tier {} blocks privilege escalation ({base})",
                    self.sandbox_tier.as_str()
                ),
            ));
        }
        let root = &self.root;
        for arg in args {
            let candidate = arg
                .split_once('=')
                .map(|(_, value)| value)
                .unwrap_or(arg.as_str());
            if !(candidate.starts_with('/') || candidate.starts_with("~/")) {
                continue;
            }
            let expanded = if let Some(rest) = candidate.strip_prefix("~/") {
                std::env::var("HOME")
                    .map(|home| Path::new(&home).join(rest).to_string_lossy().into_owned())
                    .unwrap_or_else(|_| candidate.to_string())
            } else {
                candidate.to_string()
            };
            let path = PathBuf::from(&expanded);
            let allowed = expanded == "/dev/null"
                || expanded == "/tmp"
                || expanded.starts_with("/tmp/")
                || expanded.starts_with("/private/tmp/")
                || path == *root
                || path.starts_with(root);
            if !allowed {
                return Err(ToolFailure::new(
                    "SANDBOX_DENIED",
                    format!(
                        "sandbox tier {} blocks path outside workspace: {candidate}",
                        self.sandbox_tier.as_str()
                    ),
                ));
            }
        }
        if self.sandbox_tier == SandboxTier::Strict {
            const NETWORK_PROGRAMS: &[&str] = &[
                "curl", "wget", "ssh", "scp", "sftp", "nc", "ncat", "netcat", "telnet", "ftp",
            ];
            if NETWORK_PROGRAMS.contains(&base.as_str()) {
                return Err(ToolFailure::new(
                    "SANDBOX_DENIED",
                    format!("sandbox tier strict blocks network program: {base}"),
                ));
            }
            let loaded = if self.config.commands.is_empty() {
                forge_environment::load_config(&self.root).ok()
            } else {
                None
            };
            let config = loaded.as_ref().unwrap_or(&self.config);
            let configured = config.commands.iter().any(|cmd| {
                forge_environment::config::program_matches(&cmd.program, program, &base) && {
                    let cfg_args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
                    let actual: Vec<&str> = args.iter().map(String::as_str).collect();
                    cfg_args.len() <= actual.len()
                        && cfg_args.iter().zip(&actual).all(|(a, b)| a == b)
                }
            });
            if !configured {
                return Err(ToolFailure::new(
                    "SANDBOX_DENIED",
                    format!(
                        "sandbox tier strict only allows commands configured in .agent/project.toml: {base} {}",
                        args.join(" ")
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Shared checked-command pipeline: validation, probe guard, optional approval,
    /// resource lease, supervised execution and timeout/spawn error mapping.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn run_checked_command(
        &self,
        tool: &str,
        program: String,
        args: Vec<String>,
        cwd: PathBuf,
        timeout_secs: u64,
        session_id: &str,
        approval_path: &str,
        _approval_summary: &str,
        approval: bool,
    ) -> Result<CommandOutcome, ToolFailure> {
        if program.trim().is_empty() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                format!("{tool} requires a program"),
            ));
        }
        validate_command(&self.config, &program, &args)
            .map_err(|reason| ToolFailure::new("INVALID_ARGS", reason))?;
        if let Some(reason) = shared_cache_violation(&program, &args) {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                format!("refusing command that mutates shared toolchain caches: {reason}"),
            ));
        }
        self.check_sandbox(&program, &args)?;
        if self.write_scope.is_some() {
            if let Some(reason) = shell_edit_reason(&program, &args) {
                return Err(ToolFailure::new(
                    "SCOPE_DENIED",
                    format!("{tool} cannot modify files in a scoped task ({reason}); use edit_file/write_file instead"),
                ));
            }
        }
        let probe_key = format!("{} {} @{}", program, args.join(" "), cwd.display());
        if let Ok(probes) = self.probes.lock() {
            if let forge_intelligence::ProbeDecision::Block { reason, .. } =
                probes.check(&probe_key)
            {
                return Err(ToolFailure::new("PROBE_LIMIT", reason));
            }
        }
        if approval {
            let remembered = matches!(&self.policy, WritePolicy::Ask(_))
                && self.command_allowlisted(&program, &args);
            if !remembered {
                let full_cmd = format!(
                    "$ {}\n工作目录：{}",
                    std::iter::once(program.as_str())
                        .chain(args.iter().map(|s| s.as_str()))
                        .collect::<Vec<_>>()
                        .join(" "),
                    cwd.display()
                );
                self.approve_write(
                    tool,
                    approval_path,
                    &format!(
                        "执行命令 {}",
                        &full_cmd[2..full_cmd.find('\n').unwrap_or(full_cmd.len())]
                    ),
                    Some(full_cmd),
                )
                .await?;
            }
        }
        let lease = if let Some(coordinator) = &self.resources {
            let keys = coordinator.classify(&program, &args, &cwd);
            if keys.is_empty() {
                None
            } else {
                Some(
                    coordinator
                        .acquire(&keys)
                        .await
                        .map_err(|e| ToolFailure::new("RESOURCE_ERROR", e))?,
                )
            }
        } else {
            None
        };
        let resource_wait_ms = lease.as_ref().map(|l| l.wait_ms()).unwrap_or(0);
        let resource_keys = lease
            .as_ref()
            .map(|l| l.keys().to_vec())
            .unwrap_or_default();
        let spec = ProcessSpec {
            program: program.clone(),
            args,
            cwd,
            env: BTreeMap::new(),
            timeout_secs,
            run_id: self.run_id.as_ref().map(|r| r.to_string()),
            task_id: None,
            session_id: Some(session_id.to_string()),
        };
        let outcome = self.supervisor.run(spec).await;
        drop(lease);
        let record_probe = |success: bool| {
            if let Ok(mut probes) = self.probes.lock() {
                probes.record(&probe_key, success);
            }
        };
        let output = match outcome {
            Ok(output) => output,
            Err(ProcessError::Timeout { seconds, .. }) => {
                record_probe(false);
                return Err(ToolFailure::new(
                    "COMMAND_TIMEOUT",
                    format!("command timed out after {seconds}s"),
                ));
            }
            Err(ProcessError::Spawn { program, message }) => {
                record_probe(false);
                return Err(ToolFailure::new(
                    "COMMAND_FAILED",
                    format!("failed to start {program}: {message}"),
                ));
            }
            Err(ProcessError::Io(err)) => {
                record_probe(false);
                return Err(ToolFailure::new(
                    "COMMAND_FAILED",
                    format!("failed to run {program}: {err}"),
                ));
            }
        };
        record_probe(output.exit_code == Some(0));
        Ok(CommandOutcome {
            output,
            timeout_secs,
            resource_wait_ms,
            resource_keys,
        })
    }

    pub(crate) async fn run_command(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        let args: RunCommandArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("run_command: {e}")))?;
        if self.context_mode {
            if let Some(hint) =
                crate::tools_context::context_mode_network_hint(&args.program, &args.args)
            {
                return Err(ToolFailure::new("CONTEXT_MODE", hint));
            }
        }
        let cwd = match args.cwd.as_deref() {
            Some(path) if !path.is_empty() => {
                let resolved = self.resolve_existing(path)?;
                if !resolved.is_dir() {
                    return Err(ToolFailure::new(
                        "INVALID_ARGS",
                        "run_command cwd must be a directory",
                    ));
                }
                resolved
            }
            _ => self.root.clone(),
        };
        let approval_path = cwd
            .strip_prefix(&self.root)
            .unwrap_or(&cwd)
            .to_string_lossy()
            .into_owned();
        let cmd_label = format!("{} {}", args.program, args.args.join(" "));
        let timeout_secs = args
            .timeout_seconds
            .unwrap_or(self.default_command_timeout_secs)
            .clamp(1, 600);
        let summary = format!("run {cmd_label}");
        let outcome = self
            .run_checked_command(
                "run_command",
                args.program,
                args.args,
                cwd,
                timeout_secs,
                session_id,
                &approval_path,
                &summary,
                true,
            )
            .await?;
        let exit_code = outcome.output.exit_code;
        let duration_ms = outcome.output.duration_ms;
        let full_stdout = outcome.output.stdout;
        let full_stderr = outcome.output.stderr;
        let combined =
            format!("$ {cmd_label}\n--- stdout ---\n{full_stdout}\n--- stderr ---\n{full_stderr}");
        let mut stdout = truncate_output(&full_stdout);
        let mut stderr = truncate_output(&full_stderr);
        let mut context_note: Option<String> = None;
        let mut context_meta: Option<forge_store::ContextSourceRecord> = None;
        let mut context_indexed = false;
        if self.context_mode
            && combined.len() > crate::tools_context::CONTEXT_OUTPUT_CAP
            && (!full_stdout.trim().is_empty() || !full_stderr.trim().is_empty())
        {
            let label = format!(
                "run_command: {}",
                crate::helpers::truncate_chars(&cmd_label, 80)
            );
            let tail_out = truncate_output_limit(
                &full_stdout,
                crate::tools_context::CONTEXT_COMMAND_PREVIEW_BYTES,
            );
            let tail_err = truncate_output_limit(
                &full_stderr,
                crate::tools_context::CONTEXT_COMMAND_PREVIEW_BYTES,
            );
            match self.index_context_text(
                &label,
                "command",
                &combined,
                tail_out.len() + tail_err.len(),
            ) {
                Ok(source) => {
                    stdout = tail_out;
                    stderr = tail_err;
                    context_indexed = true;
                    context_note = Some(format!(
                        "[context-mode] full output {} B indexed as \"{}\" ({} chunks, source {}); only a short tail preview is in context. Use ctx_search to query the full output.",
                        source.bytes, source.label, source.chunks, source.id
                    ));
                    context_meta = Some(source);
                }
                Err(err) => {
                    context_note = Some(format!(
                        "[context-mode] failed to index output: {}",
                        err.message
                    ));
                }
            }
        }
        let mut text = format!(
            "exit_code: {:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}",
            exit_code
        );
        if let Some(note) = &context_note {
            text = format!("{note}\n{text}");
        }
        let mut meta = serde_json::Map::new();
        meta.insert("exit_code".into(), json!(exit_code));
        if !context_indexed {
            meta.insert("stdout".into(), json!(stdout));
            meta.insert("stderr".into(), json!(stderr));
        }
        meta.insert("timeout_seconds".into(), json!(outcome.timeout_secs));
        meta.insert("duration_ms".into(), json!(duration_ms));
        meta.insert("resource_wait_ms".into(), json!(outcome.resource_wait_ms));
        meta.insert("resources".into(), json!(outcome.resource_keys));
        if let Some(source) = context_meta {
            meta.insert(
                "context".into(),
                json!({
                    "sourceId": source.id,
                    "label": source.label,
                    "chunks": source.chunks,
                    "bytes": source.bytes,
                }),
            );
        }
        Ok(ToolExecuteResult::text(text, Value::Object(meta)))
    }

    pub(crate) async fn submit_plan(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let parsed: Result<forge_domain::planning::ProposedPlan, _> = serde_json::from_value(args);
        let plan = match parsed {
            Ok(plan) => plan,
            Err(err) => {
                return Ok(ToolExecuteResult::text(
                    json!({"accepted": false, "errors": [{"path": "$", "code": "INVALID_SCHEMA", "message": err.to_string()}]}).to_string(),
                    json!({"accepted": false}),
                ))
            }
        };
        let errors = forge_domain::planning::validate_plan(&plan);
        if !errors.is_empty() {
            return Ok(ToolExecuteResult::text(
                json!({"accepted": false, "errors": errors}).to_string(),
                json!({"accepted": false, "errorCount": errors.len()}),
            ));
        }
        if let Some(gate) = &self.plan_gate {
            let plan_value = serde_json::to_value(&plan).unwrap_or(Value::Null);
            let decision = gate
                .review(&plan_value, self.run_id.as_ref().map(|r| r.as_str()))
                .await;
            if !decision.approved {
                let feedback = decision.feedback.trim();
                let message = if feedback.is_empty() {
                    "User rejected the plan. Revise it and call submit_plan again.".to_string()
                } else {
                    format!(
                        "User rejected the plan: {feedback}. Revise it and call submit_plan again."
                    )
                };
                return Err(ToolFailure::new("PLAN_REJECTED", message));
            }
        }
        let mut revision = None;
        if let (Some(storage), Some(run_id)) = (&self.storage, &self.run_id) {
            let fp = forge_domain::planning::plan_fingerprint(run_id.as_str(), &plan);
            match storage.next_plan_revision(run_id.as_str()) {
                Ok(rev) => {
                    let graph_json = serde_json::to_string(&plan.tasks).unwrap_or_default();
                    if let Err(err) = storage.insert_plan_revision(
                        run_id.as_str(),
                        rev,
                        &serde_json::to_string(&plan).unwrap_or_default(),
                        &graph_json,
                        &fp,
                    ) {
                        return Ok(ToolExecuteResult::failure("STORE_ERROR", err.to_string()));
                    }
                    revision = Some(rev);
                }
                Err(err) => return Ok(ToolExecuteResult::failure("STORE_ERROR", err.to_string())),
            }
        }
        let mut response = json!({"accepted": true, "approved": true, "revision": revision});
        if let (Some(gate), Some(rev)) = (&self.plan_gate, revision) {
            if let Some(outcome) = gate
                .after_approval(&plan, rev)
                .await
                .map_err(|reason| ToolFailure::new("DELEGATION_FAILED", reason))?
            {
                response["delegation"] = outcome;
            }
        }
        Ok(ToolExecuteResult::text(response.to_string(), response))
    }

    pub(crate) fn submit_result(&self, args: Value) -> ToolExecuteResult {
        #[derive(Deserialize)]
        struct ResultArgs {
            status: String,
            summary: String,
            #[serde(default)]
            #[allow(dead_code)]
            evidence: Value,
        }
        let parsed: Result<ResultArgs, _> = serde_json::from_value(args);
        let result = match parsed {
            Ok(r) if matches!(r.status.as_str(), "completed" | "blocked" | "failed") && !r.summary.trim().is_empty() => r,
            _ => {
                return ToolExecuteResult::text(
                    json!({"accepted": false, "error": "status must be completed|blocked|failed and summary non-empty"}).to_string(),
                    json!({"accepted": false}),
                )
            }
        };
        if let (Some(storage), Some(run_id)) = (&self.storage, &self.run_id) {
            let fp = hash_text(&format!("{}|{}", result.status, result.summary));
            let cp = forge_store::CheckpointRecord {
                id: uuid::Uuid::new_v4().to_string(),
                run_id: Some(run_id.to_string()),
                attempt_id: None,
                task_id: None,
                workspace_path: None,
                file_hash: None,
                result_fingerprint: Some(fp),
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_checkpoint(&cp) {
                return ToolExecuteResult::failure("STORE_ERROR", err.to_string());
            }
        }
        ToolExecuteResult::text(
            json!({"accepted": true, "status": result.status}).to_string(),
            json!({"accepted": true}),
        )
    }

    pub(crate) fn begin_edit_intent(
        &self,
        tool: &str,
        rel: &str,
        before: Option<&str>,
        after_hash: &str,
        session_id: &str,
    ) -> Option<String> {
        let storage = self.storage.as_ref()?;
        let run_id = self.run_id.as_ref()?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_millis();
        let record = forge_store::EditJournalRecord {
            id: id.clone(),
            run_id: Some(run_id.to_string()),
            session_id: Some(session_id.to_string()),
            tool: tool.to_string(),
            path: rel.to_string(),
            workspace_root: Some(self.root.to_string_lossy().into_owned()),
            before_hash: before.map(hash_text),
            after_hash: after_hash.to_string(),
            status: "intent".to_string(),
            created_at: now,
            updated_at: now,
        };
        if let Err(err) = storage.insert_edit_intent(&record) {
            eprintln!("[forge] failed to record edit intent: {err}");
            return None;
        }
        Some(id)
    }

    pub(crate) fn finish_edit(&self, intent: Option<String>, rel: &str, after_hash: &str) {
        self.codegraph.invalidate(&[rel.to_string()]);
        let Some(storage) = self.storage.as_ref() else {
            return;
        };
        let _ = storage.invalidate_knowledge_for_path(rel);
        let _ = forge_project::invalidate_path(storage, &self.root, rel);
        if let Some(id) = intent {
            if let Err(err) = storage.update_edit_status(&id, "applied") {
                eprintln!("[forge] failed to update edit journal: {err}");
            }
        }
        if let Some(run_id) = self.run_id.as_ref() {
            let cp = forge_store::CheckpointRecord {
                id: uuid::Uuid::new_v4().to_string(),
                run_id: Some(run_id.to_string()),
                attempt_id: None,
                task_id: None,
                workspace_path: Some(rel.to_string()),
                file_hash: Some(after_hash.to_string()),
                result_fingerprint: None,
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_checkpoint(&cp) {
                eprintln!("[forge] failed to record checkpoint: {err}");
            }
        }
    }

    pub(crate) fn project_info(&self) -> ToolExecuteResult {
        let name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let markers = forge_project::discover(&self.root)
            .unwrap_or_default()
            .markers;
        ToolExecuteResult::text(
            format!(
                "project: {name}\nroot: {}\nmarkers: {}",
                self.root.display(),
                markers.join(", ")
            ),
            json!({"name": name, "root": self.root, "markers": markers}),
        )
    }

    pub(crate) fn resolve_existing(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let candidate = self.relative_candidate(raw)?;
        let resolved = candidate
            .canonicalize()
            .map_err(|e| ToolFailure::new("NOT_FOUND", format!("cannot resolve {raw}: {e}")))?;
        if !resolved.starts_with(&self.root) {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                "path is outside the workspace root",
            ));
        }
        if resolved.components().any(|c| c.as_os_str() == ".git") {
            return Err(ToolFailure::new("PERMISSION_DENIED", ".git is protected"));
        }
        Ok(resolved)
    }

    pub(crate) fn resolve_for_write(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let candidate = self.relative_candidate(raw)?;
        if candidate.exists() {
            return self.resolve_existing(raw);
        }
        // canonicalize the nearest existing ancestor to defeat symlink escapes
        let mut ancestor = candidate.clone();
        let mut tail = Vec::new();
        while !ancestor.exists() {
            let Some(name) = ancestor.file_name().map(|n| n.to_os_string()) else {
                return Err(ToolFailure::new("INVALID_ARGS", "invalid path"));
            };
            tail.push(name);
            if !ancestor.pop() {
                return Err(ToolFailure::new("INVALID_ARGS", "invalid path"));
            }
        }
        let mut base = ancestor.canonicalize().map_err(|e| {
            ToolFailure::new("NOT_FOUND", format!("cannot resolve parent of {raw}: {e}"))
        })?;
        if !base.starts_with(&self.root) {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                "path is outside the workspace root",
            ));
        }
        for name in tail.into_iter().rev() {
            base.push(name);
        }
        Ok(base)
    }

    pub(crate) fn relative_candidate(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let path = Path::new(raw);
        if raw.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "path must not be empty"));
        }
        if path.is_absolute() {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                "absolute paths are not allowed",
            ));
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                "'..' is not allowed in workspace paths",
            ));
        }
        if path.components().any(|c| c.as_os_str() == ".git") {
            return Err(ToolFailure::new("PERMISSION_DENIED", ".git is protected"));
        }
        Ok(self.root.join(path))
    }

    pub(crate) fn relative(&self, resolved: &Path) -> String {
        resolved
            .strip_prefix(&self.root)
            .unwrap_or(resolved)
            .to_string_lossy()
            .into_owned()
    }
}
