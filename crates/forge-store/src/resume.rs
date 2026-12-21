use super::*;
use rusqlite::{params, OptionalExtension};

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

impl Storage {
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

    pub fn get_run_resume_state(&self, run_id: &str) -> Result<Option<RunResumeState>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT run_id, kind, generation, runtime_bundle_id, phase, session_id, workspace_root, workspace_snapshot_id, plan_revision, last_event_seq, resume_payload_json, status, created_at, updated_at\n             FROM run_resume_state WHERE run_id=?1",
            params![run_id],
            map_resume_state,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_run_resume_states(&self, limit: usize) -> Result<Vec<RunResumeState>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT run_id, kind, generation, runtime_bundle_id, phase, session_id, workspace_root, workspace_snapshot_id, plan_revision, last_event_seq, resume_payload_json, status, created_at, updated_at\n             FROM run_resume_state ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], map_resume_state)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_run_resume_state(&self, run_id: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM run_resume_state WHERE run_id=?1", params![run_id])?;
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

    pub fn list_run_checkpoints(&self, run_id: &str, limit: usize) -> Result<Vec<RunCheckpoint>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, run_id, sequence, phase, task_id, session_id, snapshot_id, payload_json, created_at\n             FROM run_checkpoints WHERE run_id=?1 ORDER BY sequence ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![run_id, limit as i64], map_checkpoint)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn latest_run_checkpoint(&self, run_id: &str) -> Result<Option<RunCheckpoint>, StorageError> {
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
    pub fn update_run_lease_generation(&self, run_id: &str, owner: &str, generation: u64) -> Result<bool, StorageError> {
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
            "UPDATE run_leases SET heartbeat_at=?4, expires_at=?5 WHERE run_id=?1 AND owner=?2 AND generation=?3",
            params![run_id, owner, generation as i64, now, expires_at],
        )?;
        Ok(changed > 0)
    }

    pub fn release_run_lease(&self, run_id: &str, owner: &str, generation: u64) -> Result<bool, StorageError> {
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
}

#[cfg(test)]
#[path = "resume_tests.rs"]
mod tests;
