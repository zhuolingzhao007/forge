use super::*;
use rusqlite::{OptionalExtension, params};

fn map_resume_state(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunResumeState> {
    Ok(RunResumeState {
        run_id: row.get(0)?,
        kind: row.get(1)?,
        generation: row.get::<_, i64>(2)? as u64,
        runtime_bundle_id: row.get(3)?,
        phase: row.get(4)?,
        session_id: row.get(5)?,
        workspace_root: row.get(6)?,
        workspace_snapshot_id: row.get(7)?,
        plan_revision: row.get::<_, i64>(8)? as u64,
        last_event_seq: row.get(9)?,
        resume_payload_json: row.get(10)?,
        status: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

fn map_checkpoint(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunCheckpoint> {
    Ok(RunCheckpoint {
        id: row.get(0)?,
        run_id: row.get(1)?,
        sequence: row.get(2)?,
        phase: row.get(3)?,
        task_id: row.get(4)?,
        session_id: row.get(5)?,
        snapshot_id: row.get(6)?,
        payload_json: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn map_lease(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunLease> {
    Ok(RunLease {
        run_id: row.get(0)?,
        owner: row.get(1)?,
        pid: row.get(2)?,
        generation: row.get::<_, i64>(3)? as u64,
        heartbeat_at: row.get(4)?,
        expires_at: row.get(5)?,
        created_at: row.get(6)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPauseOutcome {
    Paused,
    AlreadyPaused,
    Terminal,
    Running,
    NeedsReview,
}

#[derive(Debug, Clone)]
pub struct RunPauseResult {
    pub outcome: RunPauseOutcome,
    pub run_status: String,
    pub lease: Option<RunLease>,
}

fn read_resume_state_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
) -> Result<Option<RunResumeState>, StorageError> {
    tx.query_row(
        "SELECT run_id, kind, generation, runtime_bundle_id, phase, session_id, workspace_root, workspace_snapshot_id, plan_revision, last_event_seq, resume_payload_json, status, created_at, updated_at\n         FROM run_resume_state WHERE run_id=?1",
        params![run_id],
        map_resume_state,
    )
    .optional()
    .map_err(Into::into)
}

fn read_lease_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
) -> Result<Option<RunLease>, StorageError> {
    tx.query_row(
        "SELECT run_id, owner, pid, generation, heartbeat_at, expires_at, created_at FROM run_leases WHERE run_id=?1",
        params![run_id],
        map_lease,
    )
    .optional()
    .map_err(Into::into)
}

fn latest_event_seq_tx(tx: &rusqlite::Transaction<'_>) -> Result<i64, StorageError> {
    let seq: Option<i64> = tx.query_row("SELECT MAX(seq) FROM events", [], |row| row.get(0))?;
    Ok(seq.unwrap_or(0))
}

fn insert_event_tx(
    tx: &rusqlite::Transaction<'_>,
    project_id: Option<&str>,
    run_id: &str,
    event_type: &str,
    payload_json: &str,
) -> Result<(), StorageError> {
    tx.execute(
        "INSERT INTO events(event_id, project_id, run_id, event_type, payload_json, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
        params![uuid::Uuid::new_v4().to_string(), project_id, run_id, event_type, payload_json, now_millis()],
    )?;
    Ok(())
}

fn insert_checkpoint_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
    phase: &str,
    task_id: Option<&str>,
    session_id: Option<&str>,
    snapshot_id: Option<&str>,
    payload_json: &str,
) -> Result<RunCheckpoint, StorageError> {
    let sequence: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sequence), 0) + 1 FROM run_checkpoints WHERE run_id=?1",
        params![run_id],
        |row| row.get(0),
    )?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_millis();
    tx.execute(
        "INSERT INTO run_checkpoints(id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, created_at)\n         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, now],
    )?;
    Ok(RunCheckpoint {
        id,
        run_id: run_id.to_string(),
        sequence,
        phase: phase.to_string(),
        task_id: task_id.map(|s| s.to_string()),
        session_id: session_id.map(|s| s.to_string()),
        snapshot_id: snapshot_id.map(|s| s.to_string()),
        payload_json: payload_json.to_string(),
        created_at: now,
    })
}

pub(super) fn verify_run_fence_tx(
    tx: &rusqlite::Transaction<'_>,
    run_id: &str,
    owner: &str,
    generation: u64,
    now: i64,
) -> Result<RunResumeState, StorageError> {
    let state = read_resume_state_tx(tx, run_id)?.ok_or_else(|| {
        StorageError::InvalidValue(format!("run {run_id} has no persisted resume state"))
    })?;
    if state.generation != generation {
        return Err(StorageError::InvalidValue(format!(
            "stale execution generation for run {run_id}: current={} writer={generation}",
            state.generation
        )));
    }
    let lease = read_lease_tx(tx, run_id)?
        .ok_or_else(|| StorageError::InvalidValue(format!("run {run_id} has no active lease")))?;
    if lease.owner != owner || lease.generation != generation || lease.expires_at <= now {
        return Err(StorageError::InvalidValue(format!(
            "run {run_id} lease is not held by writer {owner} generation {generation}"
        )));
    }
    Ok(state)
}

impl Storage {
    /// Publish the turn, thread binding, recovery cursor and lease together.
    pub fn start_run_execution(
        &self,
        run: &Run,
        thread_id: &str,
        session_id: &str,
        workspace: &str,
        payload: &serde_json::Value,
        owner: &str,
        ttl_ms: i64,
    ) -> Result<(), StorageError> {
        if run.status != RunStatus::Executing || thread_id.is_empty() || session_id.is_empty() {
            return Err(StorageError::InvalidValue("invalid new execution".into()));
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_millis();
        let occupied: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM run_leases l JOIN run_resume_state s ON s.run_id=l.run_id
             WHERE l.expires_at>?1 AND s.session_id=?2 AND s.status IN ('active','resuming'))",
            params![now, session_id],
            |row| row.get(0),
        )?;
        if occupied || crate::run_missions::unfinished(&tx, thread_id)? {
            return Err(StorageError::InvalidValue(
                "会话正在执行中，请等待完成后再发送".into(),
            ));
        }
        let id = run.id.as_str();
        let strategy = serde_json::json!({"strategy": run.strategy.as_str()});
        Self::insert_run_tx(&tx, run, Some(thread_id), &strategy.to_string())?;
        insert_event_tx(
            &tx,
            Some(run.project_id.as_str()),
            id,
            "run.executing",
            r#"{"status":"executing"}"#,
        )?;
        let checkpoint = insert_checkpoint_tx(
            &tx,
            id,
            "run.created",
            None,
            Some(session_id),
            None,
            r#"{"kind":"run","generation":1}"#,
        )?;
        let created = serde_json::json!({
            "kind": "run", "generation": 1, "snapshot_id": null, "checkpoint": checkpoint.sequence,
        });
        insert_event_tx(
            &tx,
            None,
            id,
            "run.resume_state_created",
            &created.to_string(),
        )?;
        let expires_at = now.saturating_add(ttl_ms.max(1));
        tx.execute(
            "INSERT INTO run_leases(run_id, owner, pid, generation, heartbeat_at, expires_at, created_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?5, ?4)",
            params![id, owner, std::process::id(), now, expires_at],
        )?;
        let acquired =
            serde_json::json!({"owner": owner, "generation": 1, "expires_at": expires_at});
        insert_event_tx(&tx, None, id, "run.lease_acquired", &acquired.to_string())?;
        tx.execute(
            "INSERT INTO run_resume_state(run_id, phase, session_id, workspace_root, plan_revision,
             last_event_seq, resume_payload_json, created_at, updated_at)
             VALUES (?1, 'created', ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                id,
                session_id,
                workspace,
                run.plan_revision,
                latest_event_seq_tx(&tx)?,
                payload.to_string(),
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_run_resume_state(&self, state: &RunResumeState) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO run_resume_state(run_id, kind, generation, runtime_bundle_id, phase, session_id, workspace_root, workspace_snapshot_id, plan_revision, last_event_seq, resume_payload_json, status, created_at, updated_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)\n             ON CONFLICT(run_id) DO UPDATE SET kind=excluded.kind, generation=excluded.generation, runtime_bundle_id=excluded.runtime_bundle_id, phase=excluded.phase, session_id=excluded.session_id, workspace_root=excluded.workspace_root, workspace_snapshot_id=excluded.workspace_snapshot_id, plan_revision=excluded.plan_revision, last_event_seq=excluded.last_event_seq, resume_payload_json=excluded.resume_payload_json, status=excluded.status, updated_at=excluded.updated_at",
            params![
                state.run_id,
                state.kind,
                state.generation as i64,
                state.runtime_bundle_id,
                state.phase,
                state.session_id,
                state.workspace_root,
                state.workspace_snapshot_id,
                state.plan_revision as i64,
                state.last_event_seq,
                state.resume_payload_json,
                state.status,
                state.created_at,
                state.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_run_resume_state(
        &self,
        run_id: &str,
    ) -> Result<Option<RunResumeState>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT run_id, kind, generation, runtime_bundle_id, phase, session_id, workspace_root, workspace_snapshot_id, plan_revision, last_event_seq, resume_payload_json, status, created_at, updated_at\n             FROM run_resume_state WHERE run_id=?1",
            params![run_id],
            map_resume_state,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_run_resume_states(
        &self,
        limit: usize,
    ) -> Result<Vec<RunResumeState>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT run_id, kind, generation, runtime_bundle_id, phase, session_id, workspace_root, workspace_snapshot_id, plan_revision, last_event_seq, resume_payload_json, status, created_at, updated_at\n             FROM run_resume_state ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], map_resume_state)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_run_resume_state(&self, run_id: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM run_resume_state WHERE run_id=?1",
            params![run_id],
        )?;
        Ok(())
    }

    /// Appends the next checkpoint in a transaction so sequence numbers stay
    /// monotonic even if multiple observers write around the same boundary.
    pub fn append_run_checkpoint(
        &self,
        run_id: &str,
        phase: &str,
        task_id: Option<&str>,
        session_id: Option<&str>,
        snapshot_id: Option<&str>,
        payload_json: &str,
    ) -> Result<RunCheckpoint, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let sequence: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM run_checkpoints WHERE run_id=?1",
            params![run_id],
            |row| row.get(0),
        )?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_millis();
        tx.execute(
            "INSERT INTO run_checkpoints(id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, now],
        )?;
        tx.commit()?;
        Ok(RunCheckpoint {
            id,
            run_id: run_id.to_string(),
            sequence,
            phase: phase.to_string(),
            task_id: task_id.map(|s| s.to_string()),
            session_id: session_id.map(|s| s.to_string()),
            snapshot_id: snapshot_id.map(|s| s.to_string()),
            payload_json: payload_json.to_string(),
            created_at: now,
        })
    }

    pub fn list_run_checkpoints(
        &self,
        run_id: &str,
        limit: usize,
    ) -> Result<Vec<RunCheckpoint>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, created_at\n             FROM run_checkpoints WHERE run_id=?1 ORDER BY sequence ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![run_id, limit as i64], map_checkpoint)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn latest_run_checkpoint(
        &self,
        run_id: &str,
    ) -> Result<Option<RunCheckpoint>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, created_at\n             FROM run_checkpoints WHERE run_id=?1 ORDER BY sequence DESC LIMIT 1",
            params![run_id],
            map_checkpoint,
        )
        .optional()
        .map_err(Into::into)
    }

    /// Acquires or renews the execution lease when it is free, expired, or
    /// already owned by `owner`. Returns `None` while another live owner holds it.
    pub fn acquire_run_lease(
        &self,
        run_id: &str,
        owner: &str,
        pid: Option<i64>,
        generation: u64,
        ttl_ms: i64,
    ) -> Result<Option<RunLease>, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = now_millis();
        let existing = tx
            .query_row(
                "SELECT run_id, owner, pid, generation, heartbeat_at, expires_at, created_at FROM run_leases WHERE run_id=?1",
                params![run_id],
                map_lease,
            )
            .optional()?;
        let allowed = match &existing {
            None => true,
            Some(lease) => lease.owner == owner || lease.expires_at <= now,
        };
        if !allowed {
            return Ok(None);
        }
        let created_at = existing.as_ref().map(|l| l.created_at).unwrap_or(now);
        let expires_at = now.saturating_add(ttl_ms.max(1));
        tx.execute(
            "INSERT INTO run_leases(run_id, owner, pid, generation, heartbeat_at, expires_at, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7)\n             ON CONFLICT(run_id) DO UPDATE SET owner=excluded.owner, pid=excluded.pid, generation=excluded.generation, heartbeat_at=excluded.heartbeat_at, expires_at=excluded.expires_at",
            params![run_id, owner, pid, generation as i64, now, expires_at, created_at],
        )?;
        tx.commit()?;
        Ok(Some(RunLease {
            run_id: run_id.to_string(),
            owner: owner.to_string(),
            pid,
            generation,
            heartbeat_at: now,
            expires_at,
            created_at,
        }))
    }

    /// Updates the generation on a lease already owned by `owner`.
    pub fn update_run_lease_generation(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE run_leases SET generation=?3 WHERE run_id=?1 AND owner=?2",
            params![run_id, owner, generation as i64],
        )?;
        Ok(changed > 0)
    }

    pub fn renew_run_lease(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        ttl_ms: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let now = now_millis();
        let expires_at = now.saturating_add(ttl_ms.max(1));
        let changed = conn.execute(
            "UPDATE run_leases SET heartbeat_at=?4, expires_at=?5 WHERE run_id=?1 AND owner=?2 AND generation=?3 AND expires_at > ?6",
            params![run_id, owner, generation as i64, now, expires_at, now],
        )?;
        Ok(changed > 0)
    }

    pub fn release_run_lease(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "DELETE FROM run_leases WHERE run_id=?1 AND owner=?2 AND generation=?3",
            params![run_id, owner, generation as i64],
        )?;
        Ok(changed > 0)
    }

    pub fn release_run_lease_any(&self, run_id: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute("DELETE FROM run_leases WHERE run_id=?1", params![run_id])?;
        Ok(changed > 0)
    }

    pub fn get_run_lease(&self, run_id: &str) -> Result<Option<RunLease>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT run_id, owner, pid, generation, heartbeat_at, expires_at, created_at FROM run_leases WHERE run_id=?1",
            params![run_id],
            map_lease,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_run_leases(&self, limit: usize) -> Result<Vec<RunLease>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT run_id, owner, pid, generation, heartbeat_at, expires_at, created_at FROM run_leases ORDER BY expires_at ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], map_lease)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Atomically re-check the run/state, acquire the target lease, bump the
    /// generation and persist both lease and resume state in one transaction.
    pub fn begin_run_resume(
        &self,
        run_id: &str,
        owner: &str,
        pid: Option<i64>,
        ttl_ms: i64,
    ) -> Result<Option<(RunResumeState, RunLease)>, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let run_status: Option<String> = tx
            .query_row(
                "SELECT status FROM runs WHERE id=?1",
                params![run_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(status) = run_status else {
            return Err(StorageError::InvalidValue(format!(
                "run not found: {run_id}"
            )));
        };
        if RunStatus::parse(&status)
            .map(|s| s.is_terminal())
            .unwrap_or(false)
        {
            return Err(StorageError::InvalidValue(format!(
                "run {run_id} is already terminal (status={status})"
            )));
        }
        let state = read_resume_state_tx(&tx, run_id)?.ok_or_else(|| {
            StorageError::InvalidValue(format!(
                "run {run_id} has no persisted resume state; cannot resume automatically"
            ))
        })?;
        let now = now_millis();
        let existing = read_lease_tx(&tx, run_id)?;
        let allowed = match &existing {
            None => true,
            Some(lease) => lease.owner == owner || lease.expires_at <= now,
        };
        if !allowed {
            return Ok(None);
        }
        let generation = state.generation + 1;
        let created_at = existing.as_ref().map(|l| l.created_at).unwrap_or(now);
        let expires_at = now.saturating_add(ttl_ms.max(1));
        tx.execute(
            "INSERT INTO run_leases(run_id, owner, pid, generation, heartbeat_at, expires_at, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7)\n             ON CONFLICT(run_id) DO UPDATE SET owner=excluded.owner, pid=excluded.pid, generation=excluded.generation, heartbeat_at=excluded.heartbeat_at, expires_at=excluded.expires_at",
            params![run_id, owner, pid, generation as i64, now, expires_at, created_at],
        )?;
        let event_seq = latest_event_seq_tx(&tx)?;
        let changed = tx.execute(
            "UPDATE run_resume_state SET generation=?2, phase='recovering', status='resuming', last_event_seq=?3, updated_at=?4\n             WHERE run_id=?1 AND generation=?5",
            params![run_id, generation as i64, event_seq, now, state.generation as i64],
        )?;
        if changed != 1 {
            return Err(StorageError::InvalidValue(format!(
                "failed to fence resumed execution generation for run {run_id}"
            )));
        }
        tx.commit()?;
        let mut next = state;
        next.generation = generation;
        next.phase = "recovering".to_string();
        next.status = "resuming".to_string();
        next.last_event_seq = event_seq;
        next.updated_at = now;
        Ok(Some((
            next,
            RunLease {
                run_id: run_id.to_string(),
                owner: owner.to_string(),
                pid,
                generation,
                heartbeat_at: now,
                expires_at,
                created_at,
            },
        )))
    }

    /// Fenced checkpoint: verify the caller still owns the live lease and
    /// generation, then append checkpoint, update cursor and event atomically.
    pub fn checkpoint_run_fenced(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        phase: &str,
        task_id: Option<&str>,
        session_id: Option<&str>,
        snapshot_id: Option<&str>,
        payload_json: &str,
    ) -> Result<RunCheckpoint, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = now_millis();
        let state = verify_run_fence_tx(&tx, run_id, owner, generation, now)?;
        let checkpoint = insert_checkpoint_tx(
            &tx,
            run_id,
            phase,
            task_id,
            session_id.or(state.session_id.as_deref()),
            snapshot_id.or(state.workspace_snapshot_id.as_deref()),
            payload_json,
        )?;
        let payload_value = serde_json::from_str::<serde_json::Value>(payload_json)
            .unwrap_or(serde_json::Value::Null);
        insert_event_tx(
            &tx,
            None,
            run_id,
            "run.checkpoint",
            &serde_json::json!({
                "phase": phase,
                "sequence": checkpoint.sequence,
                "task_id": task_id,
                "generation": generation,
                "payload": payload_value,
            })
            .to_string(),
        )?;
        let event_seq = latest_event_seq_tx(&tx)?;
        let changed = tx.execute(
            "UPDATE run_resume_state\n             SET phase=?2, session_id=COALESCE(?3, session_id), workspace_snapshot_id=COALESCE(?4, workspace_snapshot_id), last_event_seq=?5, updated_at=?6\n             WHERE run_id=?1 AND generation=?7",
            params![run_id, phase, session_id, snapshot_id, event_seq, now, generation as i64],
        )?;
        if changed != 1 {
            return Err(StorageError::InvalidValue(format!(
                "failed to update resume cursor for run {run_id} generation {generation}"
            )));
        }
        tx.commit()?;
        Ok(checkpoint)
    }

    /// Fenced terminal commit. The caller must still own the generation/lease.
    pub fn finish_run_fenced(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        status: &str,
        phase: &str,
        payload_json: &str,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = now_millis();
        let state = verify_run_fence_tx(&tx, run_id, owner, generation, now)?;
        let checkpoint = insert_checkpoint_tx(
            &tx,
            run_id,
            phase,
            None,
            state.session_id.as_deref(),
            state.workspace_snapshot_id.as_deref(),
            payload_json,
        )?;
        insert_event_tx(
            &tx,
            None,
            run_id,
            "run.resume_finished",
            &serde_json::json!({
                "status": status,
                "phase": phase,
                "generation": generation,
                "checkpoint": checkpoint.sequence,
            })
            .to_string(),
        )?;
        let event_seq = latest_event_seq_tx(&tx)?;
        let changed = tx.execute(
            "UPDATE run_resume_state SET phase=?2, status=?3, last_event_seq=?4, updated_at=?5\n             WHERE run_id=?1 AND generation=?6",
            params![run_id, phase, status, event_seq, now, generation as i64],
        )?;
        if changed != 1 {
            return Err(StorageError::InvalidValue(format!(
                "failed to finish resume state for run {run_id} generation {generation}"
            )));
        }
        tx.commit()?;
        Ok(())
    }

    /// Commit one run's answer, terminal status/event, final checkpoint and
    /// resume state in a single transaction. Idempotent for the same terminal
    /// status; a conflicting terminal status is an explicit error.
    pub fn commit_run_completion_fenced(
        &self,
        run_id: &str,
        owner: &str,
        generation: u64,
        status: &str,
        phase: &str,
        transcript_payload_json: &str,
        run_event_type: &str,
        run_event_payload_json: &str,
        finish_payload_json: &str,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT status, project_id FROM runs WHERE id=?1",
                params![run_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((current_status, project_id)) = row else {
            return Err(StorageError::InvalidValue(format!(
                "run not found: {run_id}"
            )));
        };
        let state = read_resume_state_tx(&tx, run_id)?.ok_or_else(|| {
            StorageError::InvalidValue(format!("run {run_id} has no persisted resume state"))
        })?;
        if state.generation != generation {
            return Err(StorageError::InvalidValue(format!(
                "stale execution generation for run {run_id}: current={} writer={generation}",
                state.generation
            )));
        }
        if RunStatus::parse(&current_status)
            .map(|s| s.is_terminal())
            .unwrap_or(false)
        {
            if current_status == status && state.status == status {
                return Ok(());
            }
            return Err(StorageError::InvalidValue(format!(
                "conflicting terminal status for run {run_id}: current={current_status} requested={status}"
            )));
        }
        let now = now_millis();
        verify_run_fence_tx(&tx, run_id, owner, generation, now)?;
        insert_event_tx(
            &tx,
            Some(&project_id),
            run_id,
            "agent.transcript",
            transcript_payload_json,
        )?;
        tx.execute(
            "UPDATE runs SET status=?2, updated_at=?3 WHERE id=?1",
            params![run_id, status, now],
        )?;
        insert_event_tx(
            &tx,
            Some(&project_id),
            run_id,
            run_event_type,
            run_event_payload_json,
        )?;
        let checkpoint = insert_checkpoint_tx(
            &tx,
            run_id,
            phase,
            None,
            state.session_id.as_deref(),
            state.workspace_snapshot_id.as_deref(),
            finish_payload_json,
        )?;
        let mut finish_value = serde_json::from_str::<serde_json::Value>(finish_payload_json)
            .unwrap_or(serde_json::Value::Null);
        if let Some(obj) = finish_value.as_object_mut() {
            obj.insert("status".into(), serde_json::json!(status));
            obj.insert("phase".into(), serde_json::json!(phase));
            obj.insert("generation".into(), serde_json::json!(generation));
            obj.insert("checkpoint".into(), serde_json::json!(checkpoint.sequence));
        }
        insert_event_tx(
            &tx,
            Some(&project_id),
            run_id,
            "run.resume_finished",
            &finish_value.to_string(),
        )?;
        let event_seq = latest_event_seq_tx(&tx)?;
        let changed = tx.execute(
            "UPDATE run_resume_state SET phase=?2, status=?3, last_event_seq=?4, updated_at=?5\n             WHERE run_id=?1 AND generation=?6",
            params![run_id, phase, status, event_seq, now, generation as i64],
        )?;
        if changed != 1 {
            return Err(StorageError::InvalidValue(format!(
                "failed to commit completion for run {run_id} generation {generation}"
            )));
        }
        tx.commit()?;
        Ok(())
    }

    /// Explicit pause: never touches a live lease. The run transition, pause
    /// checkpoint/event and expiry-only lease cleanup happen in one transaction.
    pub fn pause_run_atomic(&self, run_id: &str) -> Result<RunPauseResult, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT status, project_id FROM runs WHERE id=?1",
                params![run_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((status, project_id)) = row else {
            return Err(StorageError::InvalidValue(format!(
                "run not found: {run_id}"
            )));
        };
        let now = now_millis();
        let lease = read_lease_tx(&tx, run_id)?;
        let parsed = RunStatus::parse(&status);
        if parsed.map(|s| s.is_terminal()).unwrap_or(false) {
            return Ok(RunPauseResult {
                outcome: RunPauseOutcome::Terminal,
                run_status: status,
                lease,
            });
        }
        if status == "paused" {
            return Ok(RunPauseResult {
                outcome: RunPauseOutcome::AlreadyPaused,
                run_status: status,
                lease,
            });
        }
        if let Some(l) = &lease {
            if l.expires_at > now {
                return Ok(RunPauseResult {
                    outcome: RunPauseOutcome::Running,
                    run_status: status,
                    lease,
                });
            }
        }
        let Some(mut state) = read_resume_state_tx(&tx, run_id)? else {
            return Ok(RunPauseResult {
                outcome: RunPauseOutcome::NeedsReview,
                run_status: status,
                lease,
            });
        };
        let checkpoint = insert_checkpoint_tx(
            &tx,
            run_id,
            "paused",
            None,
            state.session_id.as_deref(),
            state.workspace_snapshot_id.as_deref(),
            &serde_json::json!({"reason": "marked_paused"}).to_string(),
        )?;
        let updated = tx.execute(
            "UPDATE runs SET status='paused', updated_at=?2 WHERE id=?1 AND status NOT IN ('completed','failed','cancelled','paused')",
            params![run_id, now],
        )?;
        if updated != 1 {
            return Ok(RunPauseResult {
                outcome: RunPauseOutcome::Running,
                run_status: status,
                lease,
            });
        }
        insert_event_tx(
            &tx,
            Some(&project_id),
            run_id,
            "run.paused",
            &serde_json::json!({"status": "paused"}).to_string(),
        )?;
        insert_event_tx(
            &tx,
            Some(&project_id),
            run_id,
            "run.resume_paused",
            &serde_json::json!({"reason": "marked_paused", "checkpoint": checkpoint.sequence})
                .to_string(),
        )?;
        let event_seq = latest_event_seq_tx(&tx)?;
        state.phase = "paused".to_string();
        state.status = "paused".to_string();
        state.last_event_seq = event_seq;
        state.updated_at = now;
        let changed = tx.execute(
            "UPDATE run_resume_state SET phase='paused', status='paused', last_event_seq=?2, updated_at=?3 WHERE run_id=?1 AND generation=?4",
            params![run_id, event_seq, now, state.generation as i64],
        )?;
        if changed != 1 {
            return Err(StorageError::InvalidValue(format!(
                "failed to pause resume state for run {run_id}"
            )));
        }
        if let Some(l) = &lease {
            tx.execute(
                "DELETE FROM run_leases WHERE run_id=?1 AND owner=?2 AND generation=?3 AND expires_at <= ?4",
                params![run_id, l.owner, l.generation as i64, now],
            )?;
        }
        tx.commit()?;
        Ok(RunPauseResult {
            outcome: RunPauseOutcome::Paused,
            run_status: "paused".to_string(),
            lease,
        })
    }
}

#[cfg(test)]
#[path = "resume_tests.rs"]
mod tests;
