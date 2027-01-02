use super::*;
use rusqlite::{OptionalExtension, params};

impl Storage {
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
}
