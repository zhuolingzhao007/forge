use super::*;

/// Everything needed to rebuild an interrupted run after a process restart or
/// runtime generation switch.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ResumePlan {
    pub run_id: String,
    pub kind: String,
    pub run_status: String,
    pub phase: String,
    pub generation: u64,
    pub session_id: Option<String>,
    pub workspace_root: String,
    pub workspace_snapshot_id: Option<String>,
    pub plan_revision: u64,
    pub resume_payload_json: String,
    pub completed_tasks: Vec<String>,
    pub pending_tasks: Vec<String>,
    pub checkpoint_count: usize,
    pub edit_reconciliation: ReconciliationReport,
    pub process_reconciliation: forge_environment::ReconcileReport,
}

impl RecoveryService {
    /// Create (or reset) the durable cursor for a fresh run.
    pub fn start_run(
        &self,
        run_id: &str,
        kind: &str,
        session_id: Option<&str>,
        workspace_root: &str,
        snapshot_id: Option<&str>,
        plan_revision: u64,
        payload: &serde_json::Value,
    ) -> Result<RunResumeState, ForgeError> {
        let now = now_millis();
        let existing = self.storage.get_run_resume_state(run_id)?;
        let state = RunResumeState {
            run_id: run_id.to_string(),
            kind: kind.to_string(),
            generation: existing.as_ref().map(|s| s.generation).unwrap_or(1),
            runtime_bundle_id: existing.as_ref().and_then(|s| s.runtime_bundle_id.clone()),
            phase: "created".to_string(),
            session_id: session_id.map(|s| s.to_string()),
            workspace_root: workspace_root.to_string(),
            workspace_snapshot_id: snapshot_id.map(|s| s.to_string()),
            plan_revision,
            last_event_seq: self.storage.latest_event_seq()?,
            resume_payload_json: payload.to_string(),
            status: "active".to_string(),
            created_at: existing.as_ref().map(|s| s.created_at).unwrap_or(now),
            updated_at: now,
        };
        self.storage.upsert_run_resume_state(&state)?;
        let checkpoint = self.storage.append_run_checkpoint(
            run_id,
            "run.created",
            None,
            session_id,
            snapshot_id,
            &serde_json::json!({"kind": kind, "generation": state.generation}).to_string(),
        )?;
        self.record_event(
            run_id,
            "run.resume_state_created",
            serde_json::json!({
                "kind": kind,
                "generation": state.generation,
                "snapshot_id": snapshot_id,
                "checkpoint": checkpoint.sequence,
            }),
        );
        Ok(state)
    }

    /// Record a safe-boundary checkpoint. When `expected_generation` is given,
    /// stale generations are rejected (fencing after a resume/upgrade).
    pub fn checkpoint(
        &self,
        run_id: &str,
        expected_generation: Option<u64>,
        phase: &str,
        task_id: Option<&str>,
        session_id: Option<&str>,
        snapshot_id: Option<&str>,
        payload: &serde_json::Value,
    ) -> Result<RunCheckpoint, ForgeError> {
        let mut state = self.get_state(run_id)?.ok_or_else(|| {
            ForgeError::InvalidInput(format!("run {run_id} has no persisted resume state"))
        })?;
        if let Some(expected) = expected_generation {
            if state.generation != expected {
                return Err(ForgeError::InvalidInput(format!(
                    "stale execution generation for run {run_id}: current={} writer={expected}",
                    state.generation
                )));
            }
        }
        let checkpoint = self.storage.append_run_checkpoint(
            run_id,
            phase,
            task_id,
            session_id,
            snapshot_id,
            &payload.to_string(),
        )?;
        state.phase = phase.to_string();
        if let Some(session) = session_id {
            state.session_id = Some(session.to_string());
        }
        if let Some(snapshot) = snapshot_id {
            state.workspace_snapshot_id = Some(snapshot.to_string());
        }
        state.last_event_seq = self.storage.latest_event_seq()?;
        state.updated_at = now_millis();
        self.storage.upsert_run_resume_state(&state)?;
        self.record_event(
            run_id,
            "run.checkpoint",
            serde_json::json!({
                "phase": phase,
                "sequence": checkpoint.sequence,
                "task_id": task_id,
                "generation": state.generation,
                "payload": payload,
            }),
        );
        Ok(checkpoint)
    }

    /// Fenced checkpoint used by real executors: verifies owner + generation +
    /// unexpired lease inside the same SQLite transaction as the write.
    pub fn checkpoint_fenced(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        phase: &str,
        task_id: Option<&str>,
        session_id: Option<&str>,
        snapshot_id: Option<&str>,
        payload: &serde_json::Value,
    ) -> Result<RunCheckpoint, ForgeError> {
        Ok(self.storage.checkpoint_run_fenced(
            run_id,
            owner,
            generation,
            phase,
            task_id,
            session_id,
            snapshot_id,
            &payload.to_string(),
        )?)
    }

    pub fn acquire_lease(
        &self,
        run_id: &str,
        owner: &str,
        pid: Option<i64>,
        ttl_ms: i64,
    ) -> Result<RunLeaseGuard, ForgeError> {
        let state = self.get_state(run_id)?.ok_or_else(|| {
            ForgeError::InvalidInput(format!("run {run_id} has no persisted resume state"))
        })?;
        let lease = self
            .storage
            .acquire_run_lease(run_id, owner, pid, state.generation, ttl_ms)?
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!(
                    "run {run_id} is currently leased by another active process"
                ))
            })?;
        self.record_event(
            run_id,
            "run.lease_acquired",
            serde_json::json!({
                "owner": owner,
                "generation": lease.generation,
                "expires_at": lease.expires_at,
            }),
        );
        Ok(RunLeaseGuard::new(
            self.storage.clone(),
            run_id.to_string(),
            owner.to_string(),
            lease.generation,
        ))
    }

    pub fn renew_lease(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        ttl_ms: i64,
    ) -> Result<bool, ForgeError> {
        Ok(self
            .storage
            .renew_run_lease(run_id, owner, generation, ttl_ms)?)
    }

    /// Acquire the lease, bump the execution generation, reconcile side effects,
    /// and return the plan a worker needs to continue the run.
    pub fn begin_resume(
        &self,
        run_id: &str,
        owner: &str,
        pid: Option<i64>,
        ttl_ms: i64,
    ) -> Result<(ResumePlan, RunLeaseGuard), ForgeError> {
        let run = self
            .storage
            .get_run(run_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("run not found: {run_id}")))?;
        if run.status.is_terminal() {
            return Err(ForgeError::InvalidInput(format!(
                "run {run_id} is already terminal (status={})",
                run.status.as_str()
            )));
        }
        let project = self.storage.project_for_workspace(run.project_id.as_str())?;
        let roots = [
            PathBuf::from(project.root),
            self.data_dir.join("layerfs"),
            self.data_dir.join("worktrees"),
        ];
        let state = self.get_state(run_id)?.ok_or_else(|| {
            ForgeError::InvalidInput(format!("run {run_id} has no persisted resume state"))
        })?;
        let root = Path::new(&state.workspace_root).canonicalize()?;
        if root != roots[0] && !roots[1..].iter().any(|dir| {
            dir.canonicalize().is_ok_and(|base| root != base && root.starts_with(base))
        }) {
            return Err(ForgeError::InvalidInput("恢复目录与项目不匹配".into()));
        }
        let (next, _lease) = self
            .storage
            .begin_run_resume(run_id, owner, pid, ttl_ms)?
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!(
                    "run {run_id} is currently leased by another active process"
                ))
            })?;
        let generation = next.generation;
        let result = (|| -> Result<ResumePlan, ForgeError> {
            if next.workspace_root != state.workspace_root {
                return Err(ForgeError::InvalidInput("恢复期间工作目录已变更".into()));
            }
            let process_reconciliation =
                forge_environment::ProcessSupervisor::new(Some(self.data_dir.clone()))
                    .reconcile_for_run(run_id, &roots);
            let edit_reconciliation = reconcile_edits_for_run(&self.storage, run_id, &root)?;
            let task_rows = self.storage.list_task_ids_by_status(run_id)?;
            let mut completed_tasks = Vec::new();
            let mut pending_tasks = Vec::new();
            for (id, status) in task_rows {
                match status.as_str() {
                    "succeeded" | "skipped" => completed_tasks.push(id),
                    _ => pending_tasks.push(id),
                }
            }
            let checkpoint_count = self.storage.list_run_checkpoints(run_id, 1000)?.len();
            let plan = ResumePlan {
                run_id: run_id.to_string(),
                kind: next.kind.clone(),
                run_status: run.status.as_str().to_string(),
                phase: next.phase.clone(),
                generation,
                session_id: next.session_id.clone(),
                workspace_root: next.workspace_root.clone(),
                workspace_snapshot_id: next.workspace_snapshot_id.clone(),
                plan_revision: next.plan_revision,
                resume_payload_json: next.resume_payload_json.clone(),
                completed_tasks,
                pending_tasks,
                checkpoint_count,
                edit_reconciliation: edit_reconciliation.clone(),
                process_reconciliation,
            };
            self.checkpoint_fenced(
                run_id,
                owner,
                generation,
                "recovering",
                None,
                plan.session_id.as_deref(),
                plan.workspace_snapshot_id.as_deref(),
                &serde_json::json!({
                    "edit_checked": plan.edit_reconciliation.checked,
                    "edit_conflicts": plan.edit_reconciliation.conflicts,
                    "process_checked": plan.process_reconciliation.checked,
                    "completed_tasks": plan.completed_tasks.len(),
                    "pending_tasks": plan.pending_tasks.len(),
                }),
            )?;
            self.record_event(
                run_id,
                "run.resume_started",
                serde_json::json!({"generation": generation, "owner": owner}),
            );
            Ok(plan)
        })();

        match result {
            Ok(plan) => {
                let guard = RunLeaseGuard::new(
                    self.storage.clone(),
                    run_id.to_string(),
                    owner.to_string(),
                    generation,
                );
                Ok((plan, guard))
            }
            Err(err) => {
                let _ = self.storage.release_run_lease(run_id, owner, generation);
                Err(err)
            }
        }
    }

    /// Mark a run finished/cancelled and append its final checkpoint.
    pub fn finish(
        &self,
        run_id: &str,
        expected_generation: Option<u64>,
        status: &str,
        phase: &str,
        payload: &serde_json::Value,
    ) -> Result<(), ForgeError> {
        let mut state = self.get_state(run_id)?.ok_or_else(|| {
            ForgeError::InvalidInput(format!("run {run_id} has no persisted resume state"))
        })?;
        if let Some(expected) = expected_generation {
            if state.generation != expected {
                return Err(ForgeError::InvalidInput(format!(
                    "stale execution generation for run {run_id}: current={} writer={expected}",
                    state.generation
                )));
            }
        }
        self.storage.append_run_checkpoint(
            run_id,
            phase,
            None,
            state.session_id.as_deref(),
            state.workspace_snapshot_id.as_deref(),
            &payload.to_string(),
        )?;
        state.phase = phase.to_string();
        state.status = status.to_string();
        state.last_event_seq = self.storage.latest_event_seq()?;
        state.updated_at = now_millis();
        self.storage.upsert_run_resume_state(&state)?;
        self.record_event(
            run_id,
            "run.resume_finished",
            serde_json::json!({
                "status": status,
                "phase": phase,
                "generation": state.generation,
            }),
        );
        Ok(())
    }

    /// Fenced terminal commit used by real executors.
    pub fn finish_fenced(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        status: &str,
        phase: &str,
        payload: &serde_json::Value,
    ) -> Result<(), ForgeError> {
        Ok(self.storage.finish_run_fenced(
            run_id,
            owner,
            generation,
            status,
            phase,
            &payload.to_string(),
        )?)
    }

    /// Commit answer + terminal status + checkpoint/resume state atomically.
    /// The status must be one of the existing terminal run states.
    pub fn commit_completion_fenced(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        status: &str,
        phase: &str,
        transcript_payload: &serde_json::Value,
        run_payload: &serde_json::Value,
        finish_payload: &serde_json::Value,
    ) -> Result<(), ForgeError> {
        let parsed = forge_domain::RunStatus::parse(status).ok_or_else(|| {
            ForgeError::InvalidInput(format!("invalid terminal run status: {status}"))
        })?;
        if !parsed.is_terminal() {
            return Err(ForgeError::InvalidInput(format!(
                "completion status must be terminal: {status}"
            )));
        }
        let event_type = format!("run.{status}");
        Ok(self.storage.commit_run_completion_fenced(
            run_id,
            owner,
            generation,
            status,
            phase,
            &transcript_payload.to_string(),
            &event_type,
            &run_payload.to_string(),
            &finish_payload.to_string(),
        )?)
    }

    /// Explicit human pause: keep the cursor and checkpoints, release only an
    /// already-expired lease; a live lease is left untouched.
    pub fn mark_paused(&self, run_id: &str) -> Result<forge_store::RunPauseResult, ForgeError> {
        Ok(self.storage.pause_run_atomic(run_id)?)
    }

    pub(crate) fn record_event(&self, run_id: &str, event_type: &str, payload: serde_json::Value) {
        let _ = self.storage.append_event(NewEvent {
            project_id: None,
            run_id: Some(run_id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: event_type.to_string(),
            payload_json: payload.to_string(),
        });
    }
}
