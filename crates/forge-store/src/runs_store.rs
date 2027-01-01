use super::*;
use rusqlite::{params, OptionalExtension};

impl Storage {
    pub fn insert_run(&self, run: &Run) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO runs(id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at)\n             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                run.id.as_str(),
                run.project_id.as_str(),
                run.request,
                run.strategy.as_str(),
                run.status.as_str(),
                run.risk.as_str(),
                run.base_revision,
                run.plan_revision as i64,
                run.created_at,
                run.updated_at
            ],
        )?;
        Ok(())
    }

    /// State transition + durable event in one SQLite transaction.
    pub fn transition_run_with_event(
        &self,
        run: &Run,
        event_type: &str,
        payload_json: &str,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "UPDATE runs SET status=?2, updated_at=?3 WHERE id=?1
             AND NOT EXISTS (SELECT 1 FROM run_leases WHERE run_id=?1 AND expires_at>?4)",
            params![
                run.id.as_str(),
                run.status.as_str(),
                run.updated_at,
                now_millis()
            ],
        )?;
        if changed != 1 {
            return Err(StorageError::InvalidValue(format!(
                "run {} is missing or controlled by a live execution",
                run.id
            )));
        }
        tx.execute(
            "INSERT INTO events(event_id, project_id, run_id, event_type, payload_json, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                uuid::Uuid::new_v4().to_string(),
                run.project_id.to_string(),
                run.id.to_string(),
                event_type,
                payload_json,
                now_millis()
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn insert_run_with_event(&self, run: &Run, payload_json: &str) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::insert_run_tx(&tx, run, None, payload_json)?;
        tx.commit()?;
        Ok(())
    }

    pub(super) fn insert_run_tx(
        tx: &rusqlite::Transaction<'_>,
        run: &Run,
        thread_id: Option<&str>,
        payload_json: &str,
    ) -> Result<(), StorageError> {
        tx.execute(
            "INSERT INTO runs(id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at, thread_id)\n             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                run.id.as_str(), run.project_id.as_str(), run.request, run.strategy.as_str(),
                run.status.as_str(), run.risk.as_str(), run.base_revision,
                run.plan_revision as i64, run.created_at, run.updated_at, thread_id
            ],
        )?;
        tx.execute(
            "INSERT INTO events(event_id, project_id, run_id, event_type, payload_json, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                uuid::Uuid::new_v4().to_string(), run.project_id.to_string(), run.id.to_string(),
                "run.created", payload_json, now_millis()
            ],
        )?;
        Ok(())
    }

    pub fn update_run(&self, run: &Run) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE runs SET request=?2, strategy=?3, status=?4, risk=?5, base_revision=?6, plan_revision=?7, updated_at=?8 WHERE id=?1",
            params![
                run.id.as_str(),
                run.request,
                run.strategy.as_str(),
                run.status.as_str(),
                run.risk.as_str(),
                run.base_revision,
                run.plan_revision as i64,
                run.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_run(&self, id: &str) -> Result<Option<Run>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at FROM runs WHERE id=?1",
            params![id],
            map_run,
        )
        .optional()
        .map_err(Into::into)
    }

    /// Effective conversation thread id for a run (stored thread_id, falling back to the run id).
    pub fn get_run_thread_id(&self, id: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(thread_id, id) FROM runs WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_runs(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Run>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        let sql = if project_id.is_some() {
            "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at FROM runs WHERE project_id=?1 ORDER BY created_at DESC LIMIT ?2"
        } else {
            "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at FROM runs ORDER BY created_at DESC LIMIT ?1"
        };
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(sql)?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_run)?;
            for r in mapped {
                rows.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(sql)?;
            let mapped = stmt.query_map(params![limit as i64], map_run)?;
            for r in mapped {
                rows.push(r?);
            }
        }
        Ok(rows)
    }

    /// Runs with their effective task/thread id (`thread_id` falls back to the run id).
    pub fn list_runs_with_thread(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(Run, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let sql = if project_id.is_some() {
            "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at, COALESCE(thread_id, id) FROM runs WHERE project_id=?1 ORDER BY created_at DESC LIMIT ?2"
        } else {
            "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at, COALESCE(thread_id, id) FROM runs ORDER BY created_at DESC LIMIT ?1"
        };
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(Run, String)> {
            Ok((map_run(row)?, row.get(10)?))
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = if let Some(pid) = project_id {
            stmt.query_map(params![pid, limit as i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            stmt.query_map(params![limit as i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        Ok(rows)
    }

    /// Recent runs across all projects, with their effective thread id and project
    /// name. One query avoids the per-project N+1 scan used by the sidebar.
    pub fn list_recent_runs_with_project(
        &self,
        limit: usize,
    ) -> Result<Vec<(Run, String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT r.id, r.project_id, r.request, r.strategy, r.status, r.risk, r.base_revision, r.plan_revision, r.created_at, r.updated_at, COALESCE(r.thread_id, r.id), p.name
             FROM runs r JOIN projects p ON p.id = r.project_id
             ORDER BY r.created_at DESC, r.id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok((map_run(row)?, row.get(10)?, row.get(11)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Runs belonging to one task/conversation thread. Uses the thread index
    /// instead of loading recent runs and filtering in memory.
    pub fn list_runs_for_task(
        &self,
        task_id: &str,
        limit: usize,
    ) -> Result<Vec<(Run, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at, COALESCE(thread_id, id)
             FROM runs WHERE id=?1 OR thread_id=?1
             ORDER BY created_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![task_id, limit as i64], |row| {
                Ok((map_run(row)?, row.get(10)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Associates a run with its conversation thread (a task groups runs sharing a thread).
    pub fn set_run_thread_id(&self, run_id: &str, thread_id: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE runs SET thread_id=?2 WHERE id=?1",
            params![run_id, thread_id],
        )?;
        Ok(())
    }

    /// Deletes runs and every row owned by them in one transaction.
    pub fn delete_runs(&self, ids: &[String]) -> Result<usize, StorageError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut deleted = 0;
        // A later run may consume an earlier turn's plan. Remove all links before any plans.
        let mut deleted_missions = false;
        for id in ids {
            deleted_missions |= crate::run_missions::delete_owned(&tx, id)?;
        }
        for id in ids {
            tx.execute(
                "DELETE FROM task_dependencies WHERE task_id IN (SELECT id FROM tasks WHERE run_id=?1) OR dependency_id IN (SELECT id FROM tasks WHERE run_id=?1)",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM attempts WHERE task_id IN (SELECT id FROM tasks WHERE run_id=?1)",
                params![id],
            )?;
            for sql in [
                "DELETE FROM tasks WHERE run_id=?1",
                "DELETE FROM tool_calls WHERE run_id=?1",
                "DELETE FROM verification_results WHERE run_id=?1",
                "DELETE FROM approvals WHERE run_id=?1",
                "DELETE FROM agent_sessions WHERE run_id=?1",
                "DELETE FROM plan_revisions WHERE run_id=?1",
                "DELETE FROM checkpoints WHERE run_id=?1",
                "DELETE FROM run_checkpoints WHERE run_id=?1",
                "DELETE FROM run_resume_state WHERE run_id=?1",
                "DELETE FROM run_leases WHERE run_id=?1",
                "DELETE FROM edit_journal WHERE run_id=?1",
                "DELETE FROM execution_spans WHERE run_id=?1",
                "DELETE FROM legacy_mission_handoffs WHERE run_id=?1",
                "DELETE FROM execution_manifests WHERE run_id=?1",
                "DELETE FROM opportunity_observations WHERE observation_id IN (SELECT id FROM observations WHERE run_id=?1)",
                "DELETE FROM observations WHERE run_id=?1",
                "DELETE FROM events WHERE run_id=?1",
            ] {
                tx.execute(sql, params![id])?;
            }
            deleted += tx.execute("DELETE FROM runs WHERE id=?1", params![id])?;
        }
        tx.commit()?;
        drop(conn);
        if deleted_missions {
            self.notify_mission_change(MissionChange::State);
        }
        Ok(deleted)
    }

    pub fn save_task(&self, task: &Task) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        let config = serde_json::json!({
            "scope": task.scope,
            "skills": task.skills,
            "isolation": task.isolation,
            "risk": task.risk,
            "acceptance": task.acceptance,
        });
        conn.execute(
            "INSERT INTO tasks(id, run_id, objective, kind, status, profile, config_json, revision, created_at, updated_at)\n             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)\n             ON CONFLICT(id) DO UPDATE SET objective=excluded.objective, kind=excluded.kind, status=excluded.status, profile=excluded.profile, config_json=excluded.config_json, revision=excluded.revision, updated_at=excluded.updated_at",
            params![
                task.id.as_str(),
                task.run_id.as_str(),
                task.objective,
                task.kind.as_str(),
                task.status.as_str(),
                task.profile,
                config.to_string(),
                task.revision as i64,
                now_millis()
            ],
        )?;
        conn.execute(
            "DELETE FROM task_dependencies WHERE task_id=?1",
            params![task.id.as_str()],
        )?;
        for dep in &task.dependencies {
            conn.execute(
                "INSERT INTO task_dependencies(task_id, dependency_id) VALUES (?1, ?2)",
                params![task.id.as_str(), dep.as_str()],
            )?;
        }
        Ok(())
    }

    /// Version-conditioned terminal update: only succeeds if the stored task is
    /// still at `expected_revision`. Returns false when another writer won.
    pub fn save_task_if_revision(
        &self,
        task: &Task,
        expected_revision: u64,
    ) -> Result<bool, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let config = serde_json::json!({
            "scope": task.scope,
            "skills": task.skills,
            "isolation": task.isolation,
            "risk": task.risk,
            "acceptance": task.acceptance,
        });
        let changed = tx.execute(
            "UPDATE tasks SET objective=?2, kind=?3, status=?4, profile=?5, config_json=?6, revision=?7, updated_at=?8\n             WHERE id=?1 AND revision=?9",
            params![
                task.id.as_str(),
                task.objective,
                task.kind.as_str(),
                task.status.as_str(),
                task.profile,
                config.to_string(),
                task.revision as i64,
                now_millis(),
                expected_revision as i64
            ],
        )?;
        if changed == 0 {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM task_dependencies WHERE task_id=?1",
            params![task.id.as_str()],
        )?;
        for dep in &task.dependencies {
            tx.execute(
                "INSERT INTO task_dependencies(task_id, dependency_id) VALUES (?1, ?2)",
                params![task.id.as_str(), dep.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn list_task_ids_by_status(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT id, status FROM tasks WHERE run_id=?1 ORDER BY rowid")?;
        let rows = stmt.query_map(params![run_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Persisted task dependency edges for a run (`(task_id, dependency_id)`), used by
    /// critical-path analysis.
    pub fn list_task_dependencies(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT d.task_id, d.dependency_id FROM task_dependencies d JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1 ORDER BY d.task_id, d.dependency_id",
        )?;
        let rows = stmt.query_map(params![run_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_attempt(&self, attempt: &Attempt) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO attempts(id, task_id, attempt_number, session_id, workspace_id, status, input_revision, result_json, started_at, finished_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                attempt.id.as_str(),
                attempt.task_id.as_str(),
                attempt.number as i64,
                attempt.session_id.as_ref().map(|s| s.as_str()),
                attempt.workspace_id.as_ref().map(|s| s.as_str()),
                attempt.status.as_str(),
                attempt.input_revision,
                attempt.result_json,
                attempt.started_at,
                attempt.finished_at
            ],
        )?;
        Ok(())
    }

    pub fn append_event(&self, event: NewEvent) -> Result<i64, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO events(event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                uuid::Uuid::new_v4().to_string(),
                event.project_id,
                event.run_id,
                event.task_id,
                event.attempt_id,
                event.event_type,
                event.payload_json,
                now_millis()
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_events(
        &self,
        run_id: Option<&str>,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(run_id) = run_id {
            let mut stmt = conn.prepare(
                "SELECT seq, event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at\n                 FROM events WHERE run_id=?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
            )?;
            let mapped = stmt.query_map(params![run_id, after_seq, limit as i64], map_event)?;
            for r in mapped {
                rows.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT seq, event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at\n                 FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![after_seq, limit as i64], map_event)?;
            for r in mapped {
                rows.push(r?);
            }
        }
        Ok(rows)
    }

    /// Read the run status, its latest transcript and any compaction markers
    /// that follow it inside one read transaction. This keeps conversation
    /// reconstruction correct even when the run has far more than 500 events.
    pub fn run_detail_transcript(
        &self,
        run_id: &str,
    ) -> Result<(Option<Run>, Option<EventRecord>, Vec<EventRecord>), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let run = tx
            .query_row(
                "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at\n                 FROM runs WHERE id=?1",
                params![run_id],
                map_run,
            )
            .optional()?;
        let transcript = tx
            .query_row(
                "SELECT seq, event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at\n                 FROM events WHERE run_id=?1 AND event_type='agent.transcript'\n                 ORDER BY seq DESC LIMIT 1",
                params![run_id],
                map_event,
            )
            .optional()?;
        let mut compactions = Vec::new();
        if let Some(transcript) = &transcript {
            let mut stmt = tx.prepare(
                "SELECT seq, event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at\n                 FROM events WHERE run_id=?1 AND event_type='thread.compacted' AND seq > ?2\n                 ORDER BY seq ASC",
            )?;
            let rows = stmt.query_map(params![run_id, transcript.seq], map_event)?;
            for row in rows {
                compactions.push(row?);
            }
        } else {
            let mut stmt = tx.prepare(
                "SELECT seq, event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at\n                 FROM events WHERE run_id=?1 AND event_type='thread.compacted'\n                 ORDER BY seq ASC",
            )?;
            let rows = stmt.query_map(params![run_id], map_event)?;
            for row in rows {
                compactions.push(row?);
            }
        }
        tx.commit()?;
        Ok((run, transcript, compactions))
    }

    /// Most recent event of `event_type`, optionally scoped to a project.
    pub fn latest_event_by_type(
        &self,
        project_id: Option<&str>,
        event_type: &str,
    ) -> Result<Option<EventRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT seq, event_id, project_id, run_id, task_id, attempt_id, event_type, payload_json, created_at
             FROM events WHERE event_type=?1 AND (?2 IS NULL OR project_id=?2)
             ORDER BY seq DESC LIMIT 1",
            params![event_type, project_id],
            map_event,
        )
        .optional()
        .map_err(Into::into)
    }

    /// Read cursor + projects + runs inside one transaction so UI snapshots are consistent.
    pub fn read_snapshot(
        &self,
        run_limit: usize,
    ) -> Result<(i64, Vec<Project>, Vec<Run>), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let cursor: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
            row.get(0)
        })?;
        let mut projects = Vec::new();
        {
            let mut stmt = tx.prepare("SELECT id, name, root, created_at, updated_at FROM projects WHERE archived_at IS NULL ORDER BY updated_at DESC")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                projects.push(map_project(row)?);
            }
        }
        let mut runs = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at\n                 FROM runs ORDER BY created_at DESC LIMIT ?1",
            )?;
            let mut rows = stmt.query(params![run_limit as i64])?;
            while let Some(row) = rows.next()? {
                runs.push(map_run(row)?);
            }
        }
        tx.commit()?;
        Ok((cursor, projects, runs))
    }

    pub fn latest_event_seq(&self) -> Result<i64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let seq: Option<i64> =
            conn.query_row("SELECT MAX(seq) FROM events", [], |row| row.get(0))?;
        Ok(seq.unwrap_or(0))
    }
}

#[cfg(test)]
#[path = "runs_store_tests.rs"]
mod tests;
