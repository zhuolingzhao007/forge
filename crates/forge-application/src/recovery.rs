use forge_domain::{now_millis, ForgeError, RunCheckpoint, RunLease, RunResumeState};
use forge_store::{NewEvent, Storage};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ReconciliationReport {
    pub checked: usize,
    pub applied: usize,
    pub not_applied: usize,
    pub conflicts: usize,
    #[serde(default)]
    pub unresolved: usize,
    #[serde(default)]
    pub read_errors: usize,
    pub entries: Vec<String>,
}

fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

fn canonical_or(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn classify_intent(
    storage: &Storage,
    rec: &forge_store::EditJournalRecord,
    workspace: &Path,
    report: &mut ReconciliationReport,
) -> Result<(), ForgeError> {
    report.checked += 1;
    let path = workspace.join(&rec.path);
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) => {
            report.read_errors += 1;
            report.unresolved += 1;
            report
                .entries
                .push(format!("{}: read failed ({err}); left pending", rec.path));
            return Ok(());
        }
    };
    let current = hash_text(&content);
    if current == rec.after_hash {
        if storage.update_edit_status_if_intent(&rec.id, "reconciled_applied")? {
            report.applied += 1;
            report
                .entries
                .push(format!("{}: already applied", rec.path));
        }
    } else if rec.before_hash.as_deref() == Some(current.as_str()) {
        if storage.update_edit_status_if_intent(&rec.id, "reconciled_not_applied")? {
            report.not_applied += 1;
            report
                .entries
                .push(format!("{}: not applied (safe to redo)", rec.path));
        }
    } else if storage.update_edit_status_if_intent(&rec.id, "reconciled_conflict")? {
        report.conflicts += 1;
        report.entries.push(format!(
            "{}: content differs from before/after (needs human)",
            rec.path
        ));
    }
    Ok(())
}

fn record_workspace(
    storage: &Storage,
    rec: &forge_store::EditJournalRecord,
) -> Result<Option<PathBuf>, ForgeError> {
    if let Some(root) = rec.workspace_root.as_deref().filter(|s| !s.is_empty()) {
        return Ok(Some(canonical_or(Path::new(root))));
    }
    let Some(run_id) = rec.run_id.as_deref() else {
        return Ok(None);
    };
    let Some(state) = storage.get_run_resume_state(run_id)? else {
        return Ok(None);
    };
    if state.workspace_root.is_empty() {
        return Ok(None);
    }
    Ok(Some(canonical_or(Path::new(&state.workspace_root))))
}

fn run_confirmed_interrupted(storage: &Storage, run_id: &str) -> Result<bool, ForgeError> {
    let Some(run) = storage.get_run(run_id)? else {
        return Ok(false);
    };
    if run.status.is_terminal() || run.status == forge_domain::RunStatus::Paused {
        return Ok(false);
    }
    if let Some(lease) = storage.get_run_lease(run_id)? {
        if lease.expires_at > now_millis() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Reconcile unfinished edit intents against current file contents. Never replays
/// writes: it only classifies what already happened on disk.
pub fn reconcile_edits(
    storage: &Storage,
    project_root: &Path,
) -> Result<ReconciliationReport, ForgeError> {
    let mut report = ReconciliationReport::default();
    let root = canonical_or(project_root);
    let pending = storage.list_edit_journal(Some("intent"))?;
    for rec in pending {
        let Some(workspace) = record_workspace(storage, &rec)? else {
            report.unresolved += 1;
            report
                .entries
                .push(format!("{}: workspace unknown; left pending", rec.path));
            continue;
        };
        if workspace != root {
            continue;
        }
        if let Some(run_id) = rec.run_id.as_deref() {
            if !run_confirmed_interrupted(storage, run_id)? {
                continue;
            }
        }
        classify_intent(storage, &rec, &workspace, &mut report)?;
    }
    Ok(report)
}

/// Reconcile only intents owned by `run_id`, using each record's actual
/// workspace (legacy records are inferred only when unambiguous).
pub fn reconcile_edits_for_run(
    storage: &Storage,
    run_id: &str,
    fallback_workspace_root: &Path,
) -> Result<ReconciliationReport, ForgeError> {
    let mut report = ReconciliationReport::default();
    let pending = storage.list_edit_journal_for_run(run_id, Some("intent"))?;
    let explicit_roots: BTreeSet<PathBuf> = pending
        .iter()
        .filter_map(|rec| rec.workspace_root.as_deref().filter(|s| !s.is_empty()))
        .map(|root| canonical_or(Path::new(root)))
        .collect();
    let state_root = storage
        .get_run_resume_state(run_id)?
        .map(|s| s.workspace_root)
        .filter(|s| !s.is_empty())
        .map(|s| canonical_or(Path::new(&s)));
    let fallback = canonical_or(fallback_workspace_root);
    for rec in pending {
        let workspace = if let Some(root) = rec.workspace_root.as_deref().filter(|s| !s.is_empty())
        {
            Some(canonical_or(Path::new(root)))
        } else if explicit_roots.len() > 1 {
            None
        } else if explicit_roots.len() == 1 {
            let only = explicit_roots.iter().next().cloned();
            match (&only, &state_root) {
                (Some(root), Some(state)) if root != state => None,
                _ => only,
            }
        } else {
            Some(state_root.clone().unwrap_or_else(|| fallback.clone()))
        };
        let Some(workspace) = workspace else {
            report.unresolved += 1;
            report
                .entries
                .push(format!("{}: workspace ambiguous; left pending", rec.path));
            continue;
        };
        classify_intent(storage, &rec, &workspace, &mut report)?;
    }
    Ok(report)
}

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

/// Owns a run lease and releases it on drop. Also carries the generation used
/// for fencing stale writers after a resume.
pub struct RunLeaseGuard {
    storage: Arc<Storage>,
    run_id: String,
    owner: String,
    generation: u64,
    released: bool,
}

impl RunLeaseGuard {
    pub(crate) fn new(storage: Arc<Storage>, run_id: String, owner: String, generation: u64) -> Self {
        Self {
            storage,
            run_id,
            owner,
            generation,
            released: false,
        }
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn release(&mut self) {
        if !self.released {
            let _ = self
                .storage
                .release_run_lease(&self.run_id, &self.owner, self.generation);
            self.released = true;
        }
    }
}

impl Drop for RunLeaseGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// Durable execution-state service: resume cursors, append-only checkpoints,
/// leases with generation fencing, and reconciliation before resume.
#[derive(Clone)]
pub struct RecoveryService {
    storage: Arc<Storage>,
    data_dir: PathBuf,
}

impl RecoveryService {
    pub fn new(storage: Arc<Storage>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            storage,
            data_dir: data_dir.into(),
        }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn get_state(&self, run_id: &str) -> Result<Option<RunResumeState>, ForgeError> {
        Ok(self.storage.get_run_resume_state(run_id)?)
    }

    pub fn list_states(&self, limit: usize) -> Result<Vec<RunResumeState>, ForgeError> {
        Ok(self.storage.list_run_resume_states(limit)?)
    }

    pub fn list_checkpoints(
        &self,
        run_id: &str,
        limit: usize,
    ) -> Result<Vec<RunCheckpoint>, ForgeError> {
        Ok(self.storage.list_run_checkpoints(run_id, limit)?)
    }

    pub fn latest_checkpoint(&self, run_id: &str) -> Result<Option<RunCheckpoint>, ForgeError> {
        Ok(self.storage.latest_run_checkpoint(run_id)?)
    }

    pub fn get_lease(&self, run_id: &str) -> Result<Option<RunLease>, ForgeError> {
        Ok(self.storage.get_run_lease(run_id)?)
    }

    pub fn list_leases(&self, limit: usize) -> Result<Vec<RunLease>, ForgeError> {
        Ok(self.storage.list_run_leases(limit)?)
    }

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

    fn record_event(&self, run_id: &str, event_type: &str, payload: serde_json::Value) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_domain::now_millis;
    use forge_store::EditJournalRecord;

    fn setup() -> (Arc<Storage>, RecoveryService) {
        let dir = std::env::temp_dir().join(format!(
            "forge-recovery-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = RecoveryService::new(storage.clone(), dir);
        (storage, service)
    }

    #[test]
    fn classifies_intents_without_replaying_writes() {
        let dir = std::env::temp_dir().join(format!(
            "forge-recover-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "new").unwrap();
        std::fs::write(dir.join("b.txt"), "old").unwrap();
        let storage = Storage::open_in_memory().unwrap();
        for (name, before, after) in [("a.txt", "old", "new"), ("b.txt", "old", "new")] {
            storage
                .insert_edit_intent(&EditJournalRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    run_id: None,
                    session_id: None,
                    tool: "edit_file".into(),
                    path: name.into(),
                    workspace_root: Some(dir.to_string_lossy().into_owned()),
                    before_hash: Some(hash_text(before)),
                    after_hash: hash_text(after),
                    status: "intent".into(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                })
                .unwrap();
        }
        let report = reconcile_edits(&storage, &dir).unwrap();
        assert_eq!(report.checked, 2);
        assert_eq!(report.applied, 1);
        assert_eq!(report.not_applied, 1);
        assert_eq!(report.conflicts, 0);
        assert!(storage
            .list_edit_journal(Some("intent"))
            .unwrap()
            .is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn checkpoints_and_resume_bump_generation_and_fence_stale_writers() {
        let (storage, service) = setup();
        let dir = service.data_dir.canonicalize().unwrap().join("ws");
        std::fs::create_dir(&dir).unwrap();
        let project = forge_domain::Project {
            id: forge_domain::ProjectId::new(),
            name: "demo".into(),
            root: dir.to_string_lossy().into_owned(),
            created_at: 1,
            updated_at: 1,
        };
        storage.register_project(&project, None).unwrap();
        let run = forge_domain::Run {
            id: forge_domain::RunId::new(),
            project_id: project.id.clone(),
            request: "fix bug".into(),
            strategy: forge_domain::ExecutionStrategy::Focused,
            status: forge_domain::RunStatus::Executing,
            risk: forge_domain::RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: 1,
            updated_at: 1,
        };
        storage.insert_run(&run).unwrap();
        let run_id = run.id.as_str().to_string();
        service
            .start_run(
                &run_id,
                "run",
                Some("session-1"),
                &project.root,
                Some("snap-1"),
                0,
                &serde_json::json!({"prompt":"fix"}),
            )
            .unwrap();
        let cp = service
            .checkpoint(
                &run_id,
                Some(1),
                "tool_started",
                None,
                Some("session-1"),
                None,
                &serde_json::json!({"tool":"read_file"}),
            )
            .unwrap();
        assert_eq!(cp.sequence, 2);

        let moved = dir.with_file_name("moved");
        std::fs::rename(&dir, &moved).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert!(service.begin_resume(&run_id, "owner-a", None, 60_000).is_err());
        assert!(storage.get_run_lease(&run_id).unwrap().is_none());
        assert_eq!(service.get_state(&run_id).unwrap().unwrap().generation, 1);
        std::fs::remove_dir(&dir).unwrap();
        std::fs::rename(&moved, &dir).unwrap();

        let mut guard = service
            .acquire_lease(&run_id, "owner-a", Some(1), 60_000)
            .unwrap();
        assert_eq!(guard.generation(), 1);
        assert!(service
            .acquire_lease(&run_id, "owner-b", Some(2), 60_000)
            .is_err());

        // The same owner may resume; the generation bump fences its old guard.
        let (plan, resumed_guard) = service
            .begin_resume(&run_id, "owner-a", Some(1), 60_000)
            .unwrap();
        assert_eq!(plan.generation, 2);
        assert_eq!(plan.checkpoint_count, 2);
        assert_eq!(resumed_guard.generation(), 2);
        assert_eq!(
            service.get_state(&run_id).unwrap().unwrap().status,
            "resuming"
        );
        // The old generation can no longer write checkpoints or release the new lease.
        assert!(service
            .checkpoint(
                &run_id,
                Some(1),
                "stale",
                None,
                None,
                None,
                &serde_json::json!({})
            )
            .is_err());
        guard.release();
        assert!(storage.get_run_lease(&run_id).unwrap().is_some());

        service
            .finish(
                &run_id,
                Some(2),
                "completed",
                "completed",
                &serde_json::json!({"exit_code": 0}),
            )
            .unwrap();
        let state = service.get_state(&run_id).unwrap().unwrap();
        assert_eq!(state.status, "completed");
        assert_eq!(state.phase, "completed");
        let mut resumed_guard = resumed_guard;
        resumed_guard.release();
        assert!(storage.get_run_lease(&run_id).unwrap().is_none());
        let _ = std::fs::remove_dir_all(service.data_dir.clone());
    }

    #[test]
    fn resume_reconciles_edits_and_reports_completed_and_pending_tasks() {
        let (storage, service) = setup();
        let dir = service.data_dir.canonicalize().unwrap().join("ws");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "new").unwrap();
        let project = forge_domain::Project {
            id: forge_domain::ProjectId::new(),
            name: "demo".into(),
            root: dir.to_string_lossy().into_owned(),
            created_at: 1,
            updated_at: 1,
        };
        storage.register_project(&project, None).unwrap();
        let run = forge_domain::Run {
            id: forge_domain::RunId::new(),
            project_id: project.id.clone(),
            request: "team".into(),
            strategy: forge_domain::ExecutionStrategy::Parallel,
            status: forge_domain::RunStatus::Executing,
            risk: forge_domain::RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: 1,
            updated_at: 1,
        };
        storage.insert_run(&run).unwrap();
        let run_id = run.id.as_str().to_string();
        let mut task_a = forge_domain::Task {
            id: forge_domain::TaskId::from("a"),
            run_id: run.id.clone(),
            objective: "a".into(),
            kind: forge_domain::TaskKind::Implement,
            status: forge_domain::TaskStatus::Succeeded,
            dependencies: vec![],
            profile: "worker".into(),
            skills: vec![],
            scope: forge_domain::FileScope::default(),
            isolation: "shared".into(),
            risk: forge_domain::RiskLevel::Low,
            acceptance: vec![],
            resources: vec![],
            revision: 1,
        };
        storage.save_task(&task_a).unwrap();
        task_a.id = forge_domain::TaskId::from("b");
        task_a.status = forge_domain::TaskStatus::Running;
        storage.save_task(&task_a).unwrap();
        storage
            .insert_edit_intent(&EditJournalRecord {
                id: uuid::Uuid::new_v4().to_string(),
                run_id: Some(run_id.clone()),
                session_id: None,
                tool: "write_file".into(),
                path: "a.txt".into(),
                workspace_root: Some(dir.to_string_lossy().into_owned()),
                before_hash: Some(hash_text("old")),
                after_hash: hash_text("new"),
                status: "intent".into(),
                created_at: now_millis(),
                updated_at: now_millis(),
            })
            .unwrap();
        service
            .start_run(
                &run_id,
                "team",
                None,
                &dir.to_string_lossy(),
                None,
                0,
                &serde_json::json!({"plan":"p"}),
            )
            .unwrap();
        let (plan, guard) = service
            .begin_resume(&run_id, "owner", None, 60_000)
            .unwrap();
        assert_eq!(plan.kind, "team");
        assert_eq!(plan.completed_tasks, vec!["a".to_string()]);
        assert_eq!(plan.pending_tasks, vec!["b".to_string()]);
        assert_eq!(plan.edit_reconciliation.applied, 1);
        assert_eq!(plan.edit_reconciliation.conflicts, 0);
        drop(guard);
        let _ = std::fs::remove_dir_all(service.data_dir.clone());
    }

    #[test]
    fn reconcile_edits_for_run_never_touches_another_workspace() {
        let dir = std::env::temp_dir().join(format!(
            "forge-recover-isolation-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("main.rs"), "new-a").unwrap();
        std::fs::write(b.join("main.rs"), "old-b").unwrap();
        let storage = Storage::open_in_memory().unwrap();
        for (run_id, root, before, after) in [
            ("run-a", &a, "old-a", "new-a"),
            ("run-b", &b, "old-b", "new-b"),
        ] {
            storage
                .insert_edit_intent(&EditJournalRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    run_id: Some(run_id.into()),
                    session_id: None,
                    tool: "write_file".into(),
                    path: "main.rs".into(),
                    workspace_root: Some(root.to_string_lossy().into_owned()),
                    before_hash: Some(hash_text(before)),
                    after_hash: hash_text(after),
                    status: "intent".into(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                })
                .unwrap();
        }
        let report_a = reconcile_edits_for_run(&storage, "run-a", &a).unwrap();
        assert_eq!(report_a.checked, 1);
        assert_eq!(report_a.applied, 1);
        let b_pending = storage
            .list_edit_journal_for_run("run-b", Some("intent"))
            .unwrap();
        assert_eq!(b_pending.len(), 1);
        let report_b = reconcile_edits_for_run(&storage, "run-b", &b).unwrap();
        assert_eq!(report_b.checked, 1);
        assert_eq!(report_b.not_applied, 1);
        assert_eq!(std::fs::read_to_string(a.join("main.rs")).unwrap(), "new-a");
        assert_eq!(std::fs::read_to_string(b.join("main.rs")).unwrap(), "old-b");
        let _ = std::fs::remove_dir_all(dir);
    }
}
