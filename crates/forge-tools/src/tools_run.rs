use super::*;
use crate::helpers::*;

impl ToolGateway {
    pub(crate) async fn run_command(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: RunCommandArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("run_command: {e}")))?;
        if args.program.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "run_command requires a program"));
        }
        validate_command(&self.config, &args.program, &args.args)
            .map_err(|reason| ToolFailure::new("INVALID_ARGS", reason))?;
        if let Some(reason) = shared_cache_violation(&args.program, &args.args) {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                format!("refusing command that mutates shared toolchain caches: {reason}"),
            ));
        }
        if self.write_scope.is_some() {
            if let Some(reason) = shell_edit_reason(&args.program, &args.args) {
                return Err(ToolFailure::new(
                    "SCOPE_DENIED",
                    format!(
                        "run_command cannot modify files in a scoped task ({reason}); use edit_file/write_file instead"
                    ),
                ));
            }
        }
        let cwd = match args.cwd.as_deref() {
            Some(path) if !path.is_empty() => {
                let resolved = self.resolve_existing(path)?;
                if !resolved.is_dir() {
                    return Err(ToolFailure::new("INVALID_ARGS", "run_command cwd must be a directory"));
                }
                resolved
            }
            _ => self.root.clone(),
        };
        let probe_key = format!("{} {} @{}", args.program, args.args.join(" "), cwd.display());
        if let Ok(probes) = self.probes.lock() {
            if let forge_intelligence::ProbeDecision::Block { reason, .. } = probes.check(&probe_key) {
                return Err(ToolFailure::new("PROBE_LIMIT", reason));
            }
        }
        self.approve_write(
            "run_command",
            &cwd.strip_prefix(&self.root).unwrap_or(&cwd).to_string_lossy(),
            &format!("run {} {}", args.program, args.args.join(" ")),
        )
        .await?;
        let timeout_secs = args.timeout_seconds.unwrap_or(60).clamp(1, 600);
        let lease = if let Some(coordinator) = &self.resources {
            let keys = coordinator.classify(&args.program, &args.args, &cwd);
            if keys.is_empty() {
                None
            } else {
                Some(coordinator.acquire(&keys).await.map_err(|e| ToolFailure::new("RESOURCE_ERROR", e))?)
            }
        } else {
            None
        };
        let resource_wait_ms = lease.as_ref().map(|l| l.wait_ms()).unwrap_or(0);
        let resource_keys = lease.as_ref().map(|l| l.keys().to_vec()).unwrap_or_default();
        let program = args.program.clone();
        let spec = ProcessSpec {
            program: args.program,
            args: args.args,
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
                return Err(ToolFailure::new("COMMAND_TIMEOUT", format!("command timed out after {seconds}s")))
            }
            Err(ProcessError::Spawn { program, message }) => {
                record_probe(false);
                return Err(ToolFailure::new("COMMAND_FAILED", format!("failed to start {program}: {message}")))
            }
            Err(ProcessError::Io(err)) => {
                record_probe(false);
                return Err(ToolFailure::new("COMMAND_FAILED", format!("failed to run {program}: {err}")))
            }
        };
        record_probe(output.exit_code == Some(0));
        let exit_code = output.exit_code;
        let stdout = truncate_output(&output.stdout);
        let stderr = truncate_output(&output.stderr);
        let text = format!("exit_code: {:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}", exit_code);
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "exit_code": exit_code,
                "stdout": stdout,
                "stderr": stderr,
                "timeout_seconds": timeout_secs,
                "duration_ms": output.duration_ms,
                "resource_wait_ms": resource_wait_ms,
                "resources": resource_keys,
            }),
        ))
    }

    pub(crate) fn submit_plan(&self, args: Value) -> ToolExecuteResult {
        let parsed: Result<forge_domain::planning::ProposedPlan, _> = serde_json::from_value(args);
        let plan = match parsed {
            Ok(plan) => plan,
            Err(err) => {
                return ToolExecuteResult::text(
                    json!({"accepted": false, "errors": [{"path": "$", "code": "INVALID_SCHEMA", "message": err.to_string()}]}).to_string(),
                    json!({"accepted": false}),
                )
            }
        };
        let errors = forge_domain::planning::validate_plan(&plan);
        if !errors.is_empty() {
            return ToolExecuteResult::text(
                json!({"accepted": false, "errors": errors}).to_string(),
                json!({"accepted": false, "errorCount": errors.len()}),
            );
        }
        let mut revision = None;
        if let (Some(storage), Some(run_id)) = (&self.storage, &self.run_id) {
            let fp = forge_domain::planning::plan_fingerprint(run_id.as_str(), &plan);
            match storage.next_plan_revision(run_id.as_str()) {
                Ok(rev) => {
                    let graph_json = serde_json::to_string(&plan.tasks).unwrap_or_default();
                    if let Err(err) = storage.insert_plan_revision(run_id.as_str(), rev, &serde_json::to_string(&plan).unwrap_or_default(), &graph_json, &fp) {
                        return ToolExecuteResult::failure("STORE_ERROR", err.to_string());
                    }
                    revision = Some(rev);
                }
                Err(err) => return ToolExecuteResult::failure("STORE_ERROR", err.to_string()),
            }
        }
        ToolExecuteResult::text(
            json!({"accepted": true, "revision": revision}).to_string(),
            json!({"accepted": true, "revision": revision}),
        )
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
        let Some(storage) = self.storage.as_ref() else { return };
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
        let markers: Vec<&str> = ["Cargo.toml", "package.json", "Package.swift", "pyproject.toml", "go.mod", ".agent/project.toml"]
            .into_iter()
            .filter(|m| self.root.join(m).exists())
            .collect();
        ToolExecuteResult::text(
            format!("project: {name}\nroot: {}\nmarkers: {}", self.root.display(), markers.join(", ")),
            json!({"name": name, "root": self.root, "markers": markers}),
        )
    }

    pub(crate) fn resolve_existing(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let candidate = self.relative_candidate(raw)?;
        let resolved = candidate
            .canonicalize()
            .map_err(|e| ToolFailure::new("NOT_FOUND", format!("cannot resolve {raw}: {e}")))?;
        if !resolved.starts_with(&self.root) {
            return Err(ToolFailure::new("PERMISSION_DENIED", "path is outside the workspace root"));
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
        let mut base = ancestor
            .canonicalize()
            .map_err(|e| ToolFailure::new("NOT_FOUND", format!("cannot resolve parent of {raw}: {e}")))?;
        if !base.starts_with(&self.root) {
            return Err(ToolFailure::new("PERMISSION_DENIED", "path is outside the workspace root"));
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
            return Err(ToolFailure::new("PERMISSION_DENIED", "absolute paths are not allowed"));
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(ToolFailure::new("PERMISSION_DENIED", "'..' is not allowed in workspace paths"));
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
