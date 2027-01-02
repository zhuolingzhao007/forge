use super::*;
use rusqlite::{params, OptionalExtension};

impl Storage {
    pub fn insert_tool_call(&self, call: &ToolCallRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tool_calls(id, session_id, run_id, invocation_id, tool_call_id, name, arguments_json, result_json, success, duration_ms, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                call.id,
                call.session_id,
                call.run_id,
                call.invocation_id,
                call.tool_call_id,
                call.name,
                call.arguments_json,
                call.result_json,
                call.success as i64,
                call.duration_ms,
                call.created_at
            ],
        )?;
        Ok(())
    }

    /// Updates a persisted tool call after an explicit retry, keeping its id/position/arguments.
    pub fn update_tool_call_result(
        &self,
        id: &str,
        result_json: &str,
        success: bool,
        duration_ms: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE tool_calls SET result_json=?2, success=?3, duration_ms=?4 WHERE id=?1",
            params![id, result_json, success as i64, duration_ms],
        )?;
        Ok(changed > 0)
    }

    pub fn insert_verification_result(
        &self,
        record: &VerificationResultRecord,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO verification_results(id, project_id, run_id, outcome, executed_level, plan_json, result_json, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                record.id,
                record.project_id,
                record.run_id,
                record.outcome,
                record.executed_level,
                record.plan_json,
                record.result_json,
                record.created_at
            ],
        )?;
        Ok(())
    }
    pub fn upsert_agent_session(&self, session: &AgentSessionRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO agent_sessions(id, project_id, run_id, workspace_root, session_file, model_provider, model_id, created_at, updated_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)\n             ON CONFLICT(id) DO UPDATE SET run_id=excluded.run_id, workspace_root=excluded.workspace_root, session_file=excluded.session_file, model_provider=excluded.model_provider, model_id=excluded.model_id, updated_at=excluded.updated_at",
            params![
                session.id, session.project_id, session.run_id, session.workspace_root,
                session.session_file, session.model_provider, session.model_id,
                session.created_at, session.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_agent_session(&self, id: &str) -> Result<Option<AgentSessionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, run_id, workspace_root, session_file, model_provider, model_id, created_at, updated_at\n             FROM agent_sessions WHERE id=?1",
            params![id],
            |row| {
                Ok(AgentSessionRecord {
                    id: row.get(0)?,
                    project_id: row.get(1)?,
                    run_id: row.get(2)?,
                    workspace_root: row.get(3)?,
                    session_file: row.get(4)?,
                    model_provider: row.get(5)?,
                    model_id: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                })
            },
        ).optional().map_err(Into::into)
    }

    pub fn list_agent_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<AgentSessionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, project_id, run_id, workspace_root, session_file, model_provider, model_id, created_at, updated_at\n             FROM agent_sessions ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let mapped = stmt.query_map(params![limit as i64], |row| {
            Ok(AgentSessionRecord {
                id: row.get(0)?,
                project_id: row.get(1)?,
                run_id: row.get(2)?,
                workspace_root: row.get(3)?,
                session_file: row.get(4)?,
                model_provider: row.get(5)?,
                model_id: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn latest_plan_revision(
        &self,
        run_id: &str,
    ) -> Result<Option<(i64, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT revision, proposal_json FROM plan_revisions WHERE run_id=?1 ORDER BY revision DESC LIMIT 1",
            params![run_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn next_plan_revision(&self, run_id: &str) -> Result<i64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let rev: Option<i64> = conn.query_row(
            "SELECT MAX(revision) FROM plan_revisions WHERE run_id=?1",
            params![run_id],
            |row| row.get(0),
        )?;
        Ok(rev.unwrap_or(0) + 1)
    }

    pub fn insert_plan_revision(
        &self,
        run_id: &str,
        revision: i64,
        proposal_json: &str,
        graph_json: &str,
        fingerprint: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO plan_revisions(run_id, revision, proposal_json, graph_json, fingerprint, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![run_id, revision, proposal_json, graph_json, fingerprint, now_millis()],
        )?;
        Ok(())
    }

    pub fn insert_checkpoint(&self, cp: &CheckpointRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO checkpoints(id, run_id, attempt_id, task_id, workspace_path, file_hash, result_fingerprint, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![cp.id, cp.run_id, cp.attempt_id, cp.task_id, cp.workspace_path, cp.file_hash, cp.result_fingerprint, cp.created_at],
        )?;
        Ok(())
    }

    pub fn insert_edit_intent(&self, rec: &EditJournalRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO edit_journal(id, run_id, session_id, tool, path, workspace_root, before_hash, after_hash, status, created_at, updated_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![rec.id, rec.run_id, rec.session_id, rec.tool, rec.path, rec.workspace_root, rec.before_hash, rec.after_hash, rec.status, rec.created_at, rec.updated_at],
        )?;
        Ok(())
    }

    pub fn update_edit_status(&self, id: &str, status: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE edit_journal SET status=?2, updated_at=?3 WHERE id=?1",
            params![id, status, now_millis()],
        )?;
        Ok(())
    }

    /// Update only while the row is still an unresolved intent; returns false
    /// when another reconciler already classified it.
    pub fn update_edit_status_if_intent(
        &self,
        id: &str,
        status: &str,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE edit_journal SET status=?2, updated_at=?3 WHERE id=?1 AND status='intent'",
            params![id, status, now_millis()],
        )?;
        Ok(changed > 0)
    }

    pub fn list_edit_journal(
        &self,
        status: Option<&str>,
    ) -> Result<Vec<EditJournalRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        let mapper = |row: &rusqlite::Row<'_>| {
            Ok(EditJournalRecord {
                id: row.get(0)?,
                run_id: row.get(1)?,
                session_id: row.get(2)?,
                tool: row.get(3)?,
                path: row.get(4)?,
                workspace_root: row.get(5)?,
                before_hash: row.get(6)?,
                after_hash: row.get(7)?,
                status: row.get(8)?,
                created_at: row.get(9)?,
                updated_at: row.get(10)?,
            })
        };
        if let Some(status) = status {
            let mut stmt = conn.prepare("SELECT id, run_id, session_id, tool, path, workspace_root, before_hash, after_hash, status, created_at, updated_at FROM edit_journal WHERE status=?1 ORDER BY created_at")?;
            for r in stmt.query_map(params![status], mapper)? {
                rows.push(r?);
            }
        } else {
            let mut stmt = conn.prepare("SELECT id, run_id, session_id, tool, path, workspace_root, before_hash, after_hash, status, created_at, updated_at FROM edit_journal ORDER BY created_at")?;
            for r in stmt.query_map([], mapper)? {
                rows.push(r?);
            }
        }
        Ok(rows)
    }

    pub fn list_edit_journal_for_run(
        &self,
        run_id: &str,
        status: Option<&str>,
    ) -> Result<Vec<EditJournalRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        let mapper = |row: &rusqlite::Row<'_>| {
            Ok(EditJournalRecord {
                id: row.get(0)?,
                run_id: row.get(1)?,
                session_id: row.get(2)?,
                tool: row.get(3)?,
                path: row.get(4)?,
                workspace_root: row.get(5)?,
                before_hash: row.get(6)?,
                after_hash: row.get(7)?,
                status: row.get(8)?,
                created_at: row.get(9)?,
                updated_at: row.get(10)?,
            })
        };
        if let Some(status) = status {
            let mut stmt = conn.prepare("SELECT id, run_id, session_id, tool, path, workspace_root, before_hash, after_hash, status, created_at, updated_at FROM edit_journal WHERE run_id=?1 AND status=?2 ORDER BY created_at")?;
            for r in stmt.query_map(params![run_id, status], mapper)? {
                rows.push(r?);
            }
        } else {
            let mut stmt = conn.prepare("SELECT id, run_id, session_id, tool, path, workspace_root, before_hash, after_hash, status, created_at, updated_at FROM edit_journal WHERE run_id=?1 ORDER BY created_at")?;
            for r in stmt.query_map(params![run_id], mapper)? {
                rows.push(r?);
            }
        }
        Ok(rows)
    }

    pub fn insert_evaluation_run(&self, rec: &EvaluationRunRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO evaluation_runs(id, fixture_id, variant_id, success, duration_ms, result_json, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![rec.id, rec.fixture_id, rec.variant_id, rec.success as i64, rec.duration_ms, rec.result_json, rec.created_at],
        )?;
        Ok(())
    }

    pub fn upsert_mission(&self, m: &MissionRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO legacy_missions(id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, remaining_budget_json, created_at, updated_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,'{}',?8,?9)\n             ON CONFLICT(id) DO UPDATE SET objective=excluded.objective, status=excluded.status, milestones_json=excluded.milestones_json, decisions_json=excluded.decisions_json, unresolved_json=excluded.unresolved_json, updated_at=excluded.updated_at",
            params![m.id, m.project_id, m.objective, m.status, m.milestones_json, m.decisions_json, m.unresolved_json, m.created_at, m.updated_at],
        )?;
        Ok(())
    }

    pub fn get_mission(&self, id: &str) -> Result<Option<MissionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, created_at, updated_at FROM legacy_missions WHERE id=?1",
            params![id],
            |row| Ok(MissionRecord {
                id: row.get(0)?, project_id: row.get(1)?, objective: row.get(2)?, status: row.get(3)?,
                milestones_json: row.get(4)?, decisions_json: row.get(5)?, unresolved_json: row.get(6)?,
                created_at: row.get(7)?, updated_at: row.get(8)?,
            }),
        ).optional().map_err(Into::into)
    }

    pub fn list_missions(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MissionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare("SELECT id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, created_at, updated_at FROM legacy_missions WHERE project_id=?1 ORDER BY updated_at DESC LIMIT ?2")?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_mission)?;
            for r in mapped {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare("SELECT id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, created_at, updated_at FROM legacy_missions ORDER BY updated_at DESC LIMIT ?1")?;
            let mapped = stmt.query_map(params![limit as i64], map_mission)?;
            for r in mapped {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn insert_handoff(&self, h: &HandoffRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO legacy_mission_handoffs(id, mission_id, run_id, completed_json, remaining_json, decisions_json, contracts_json, evidence_json, workspace_revision, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![h.id, h.mission_id, h.run_id, h.completed_json, h.remaining_json, h.decisions_json, h.contracts_json, h.evidence_json, h.workspace_revision, h.created_at],
        )?;
        Ok(())
    }

    pub fn latest_handoff(&self, mission_id: &str) -> Result<Option<HandoffRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, mission_id, run_id, completed_json, remaining_json, decisions_json, contracts_json, evidence_json, workspace_revision, created_at\n             FROM legacy_mission_handoffs WHERE mission_id=?1 ORDER BY created_at DESC LIMIT 1",
            params![mission_id],
            |row| Ok(HandoffRecord {
                id: row.get(0)?, mission_id: row.get(1)?, run_id: row.get(2)?, completed_json: row.get(3)?,
                remaining_json: row.get(4)?, decisions_json: row.get(5)?, contracts_json: row.get(6)?,
                evidence_json: row.get(7)?, workspace_revision: row.get(8)?, created_at: row.get(9)?,
            }),
        ).optional().map_err(Into::into)
    }

    pub fn optimize(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch("PRAGMA optimize;")?;
        Ok(())
    }

    pub fn insert_span(&self, span: &SpanRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO execution_spans(id, run_id, task_id, attempt_id, parent_id, kind, started_at_ms, finished_at_ms, attributes_json)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![span.id, span.run_id, span.task_id, span.attempt_id, span.parent_id, span.kind, span.started_at_ms as i64, span.finished_at_ms.map(|v| v as i64), span.attributes_json],
        )?;
        Ok(())
    }

    pub fn list_spans(&self, run_id: &str) -> Result<Vec<SpanRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, run_id, task_id, attempt_id, parent_id, kind, started_at_ms, finished_at_ms, attributes_json\n             FROM execution_spans WHERE run_id=?1 ORDER BY started_at_ms, id",
        )?;
        let mapped = stmt.query_map(params![run_id], |row| {
            Ok(SpanRecord {
                id: row.get(0)?,
                run_id: row.get(1)?,
                task_id: row.get(2)?,
                attempt_id: row.get(3)?,
                parent_id: row.get(4)?,
                kind: row.get(5)?,
                started_at_ms: row.get::<_, i64>(6)? as u64,
                finished_at_ms: row.get::<_, Option<i64>>(7)?.map(|v| v as u64),
                attributes_json: row.get(8)?,
            })
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn count_evaluation_runs_before(&self, cutoff_ms: i64) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap();
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM evaluation_runs WHERE created_at < ?1",
            params![cutoff_ms],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    pub fn delete_evaluation_runs_before(&self, cutoff_ms: i64) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute(
            "DELETE FROM evaluation_runs WHERE created_at < ?1",
            params![cutoff_ms],
        )?)
    }

    pub fn list_tool_calls(&self, run_id: &str) -> Result<Vec<ToolCallRecord>, StorageError> {
        self.query_tool_calls("WHERE run_id=?1 ORDER BY created_at", params![run_id])
    }

    pub fn tool_calls_for_session(&self, session_id: &str) -> Result<Vec<ToolCallRecord>, StorageError> {
        self.query_tool_calls(
            "WHERE session_id=?1 ORDER BY created_at LIMIT 500",
            params![session_id],
        )
    }

    pub fn tool_call_result_json(&self, run_id: &str, tool_call_id: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT result_json FROM tool_calls WHERE run_id=?1 AND tool_call_id=?2 ORDER BY created_at DESC LIMIT 1",
            params![run_id, tool_call_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(Into::into)
    }

    fn query_tool_calls(
        &self,
        clause: &str,
        params_val: impl rusqlite::Params,
    ) -> Result<Vec<ToolCallRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT id, session_id, run_id, invocation_id, tool_call_id, name, arguments_json, result_json, success, duration_ms, created_at FROM tool_calls {clause}"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params_val, |row| {
            Ok(ToolCallRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                run_id: row.get(2)?,
                invocation_id: row.get(3)?,
                tool_call_id: row.get(4)?,
                name: row.get(5)?,
                arguments_json: row.get(6)?,
                result_json: row.get(7)?,
                success: row.get::<_, i64>(8)? != 0,
                duration_ms: row.get(9)?,
                created_at: row.get(10)?,
            })
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_verification_results(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT outcome, executed_level, result_json FROM verification_results WHERE run_id=?1 ORDER BY created_at",
        )?;
        let mapped = stmt.query_map(params![run_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }
}

impl forge_domain::VerificationStore for Storage {
    fn cache_get(&self, key: &str) -> Result<Option<(String, String)>, forge_domain::ForgeError> {
        Storage::cache_get(self, key)
            .map_err(|e| forge_domain::ForgeError::Storage(e.to_string()))
    }

    fn cache_put(&self, key: &str, outcome: &str, result_json: &str) -> Result<(), forge_domain::ForgeError> {
        Storage::cache_put(self, key, outcome, result_json)
            .map_err(|e| forge_domain::ForgeError::Storage(e.to_string()))
    }

    fn insert_verification(&self, record: &forge_domain::VerificationRecord) -> Result<(), forge_domain::ForgeError> {
        self.insert_verification_result(&VerificationResultRecord {
            id: record.id.clone(),
            project_id: record.project_id.clone(),
            run_id: record.run_id.clone(),
            outcome: record.outcome.clone(),
            executed_level: record.executed_level.clone(),
            plan_json: record.plan_json.clone(),
            result_json: record.result_json.clone(),
            created_at: record.created_at,
        })
        .map_err(|e| forge_domain::ForgeError::Storage(e.to_string()))
    }
}

impl forge_domain::ObservabilityStore for Storage {
    fn get_run(&self, run_id: &str) -> Result<Option<forge_domain::Run>, forge_domain::ForgeError> {
        Storage::get_run(self, run_id).map_err(forge_error)
    }

    fn list_spans(
        &self,
        run_id: &str,
    ) -> Result<Vec<forge_domain::SpanRecord>, forge_domain::ForgeError> {
        Storage::list_spans(self, run_id).map_err(forge_error)
    }

    fn list_tool_calls(
        &self,
        run_id: &str,
    ) -> Result<Vec<forge_domain::ToolCallRecord>, forge_domain::ForgeError> {
        Storage::list_tool_calls(self, run_id).map_err(forge_error)
    }

    fn list_verification_results(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String, String)>, forge_domain::ForgeError> {
        Storage::list_verification_results(self, run_id).map_err(forge_error)
    }

    fn list_task_ids_by_status(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, forge_domain::ForgeError> {
        Storage::list_task_ids_by_status(self, run_id).map_err(forge_error)
    }

    fn list_task_dependencies(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, forge_domain::ForgeError> {
        Storage::list_task_dependencies(self, run_id).map_err(forge_error)
    }

    fn insert_span(
        &self,
        span: &forge_domain::SpanRecord,
    ) -> Result<(), forge_domain::ForgeError> {
        Storage::insert_span(self, span).map_err(forge_error)
    }
}
