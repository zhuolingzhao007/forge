//! Transaction-scoped cascade deletion of a project's own records.
//!
//! Collect `rowid`s of all project-owned rows into TEMP tables while the database
//! is untouched (so subqueries never observe half-deleted parents), delete by those
//! rowid sets under `PRAGMA defer_foreign_keys = ON`, drop the TEMP tables, then
//! verify `PRAGMA foreign_key_check` returns zero rows before committing.
//! On-disk project folders are never touched.

use super::StorageError;
use rusqlite::Transaction;

/// Every non-`projects` table carrying `project_id`. Verified by a unit test against
/// `PRAGMA table_info` of all migrated tables so new project-scoped tables must register here.
pub(super) const DIRECT_PROJECT_TABLES: &[&str] = &[
    "agent_chat_lanes",
    "agent_sessions",
    "conversations",
    "events",
    "fabric_snapshots",
    "improvement_opportunities",
    "indexed_files",
    "knowledge_items",
    "lab_candidates",
    "legacy_missions",
    "measurements",
    "memory_playbooks",
    "mission_playbooks",
    "mission_triggers",
    "missions",
    "project_components",
    "project_dependencies",
    "project_index_meta",
    "project_symbols",
    "runs",
    "team_instances",
    "verification_results",
    "workspace_layers",
    "workspaces",
];

/// (table, WHERE condition using `?1` for project_id) for child rows without `project_id`.
/// Conditions reference business tables only and are evaluated before any DELETE runs.
pub(super) const CHILD_TABLE_FILTERS: &[(&str, &str)] = &[
    ("tool_calls", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("approvals", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("plan_revisions", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("checkpoints", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("run_checkpoints", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("run_resume_state", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("run_leases", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("edit_journal", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("execution_spans", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("execution_manifests", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("observations", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("tasks", "run_id IN (SELECT id FROM runs WHERE project_id=?1)"),
    ("attempts", "task_id IN (SELECT id FROM tasks WHERE run_id IN (SELECT id FROM runs WHERE project_id=?1))"),
    (
        "task_dependencies",
        "task_id IN (SELECT id FROM tasks WHERE run_id IN (SELECT id FROM runs WHERE project_id=?1)) OR dependency_id IN (SELECT id FROM tasks WHERE run_id IN (SELECT id FROM runs WHERE project_id=?1))",
    ),
    (
        "run_missions",
        "mission_id IN (SELECT id FROM missions WHERE project_id=?1) OR run_id IN (SELECT id FROM runs WHERE project_id=?1)",
    ),
    ("mission_leases", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("mission_merges", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("mission_events", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("mission_snapshots", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("mission_attempt_trace", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("p_stages", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("p_tasks", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("p_attempts", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("p_gates", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    ("p_inbox", "mission_id IN (SELECT id FROM missions WHERE project_id=?1)"),
    (
        "legacy_mission_handoffs",
        "mission_id IN (SELECT id FROM legacy_missions WHERE project_id=?1) OR run_id IN (SELECT id FROM runs WHERE project_id=?1)",
    ),
    ("messages", "conversation_id IN (SELECT id FROM conversations WHERE project_id=?1)"),
    (
        "message_attachments",
        "message_id IN (SELECT id FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE project_id=?1))",
    ),
    ("conversation_participants", "conversation_id IN (SELECT id FROM conversations WHERE project_id=?1)"),
    ("evolution_proposals", "opportunity_id IN (SELECT id FROM improvement_opportunities WHERE project_id=?1)"),
    (
        "evolution_experiments",
        "proposal_id IN (SELECT id FROM evolution_proposals WHERE opportunity_id IN (SELECT id FROM improvement_opportunities WHERE project_id=?1))",
    ),
    (
        "evolution_samples",
        "experiment_id IN (SELECT id FROM evolution_experiments WHERE proposal_id IN (SELECT id FROM evolution_proposals WHERE opportunity_id IN (SELECT id FROM improvement_opportunities WHERE project_id=?1)))",
    ),
    (
        "opportunity_observations",
        "opportunity_id IN (SELECT id FROM improvement_opportunities WHERE project_id=?1) OR observation_id IN (SELECT id FROM observations WHERE run_id IN (SELECT id FROM runs WHERE project_id=?1))",
    ),
    ("runtime_bundles", "candidate_id IN (SELECT id FROM lab_candidates WHERE project_id=?1)"),
    ("knowledge_dependencies", "knowledge_id IN (SELECT id FROM knowledge_items WHERE project_id=?1)"),
    ("knowledge_invalidations", "knowledge_id IN (SELECT id FROM knowledge_items WHERE project_id=?1)"),
    ("context_chunks", "scope IN (SELECT root FROM projects WHERE id=?1)"),
    ("context_sources", "scope IN (SELECT root FROM projects WHERE id=?1)"),
];

fn table_names() -> Vec<&'static str> {
    DIRECT_PROJECT_TABLES
        .iter()
        .copied()
        .chain(CHILD_TABLE_FILTERS.iter().map(|(t, _)| *t))
        .collect()
}

/// Executes the cascade inside `tx` (including the final `PRAGMA foreign_key_check` guard).
/// The caller commits or rolls back. Returns the number of deleted `runs` rows.
pub(super) fn cascade_project_in_tx(
    tx: &Transaction<'_>,
    project_id: &str,
) -> Result<usize, StorageError> {
    // TEMP DDL participates in the transaction, so an error rollback also discards TEMP tables.
    tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;

    for table in DIRECT_PROJECT_TABLES {
        tx.execute(
            &format!(
                "CREATE TEMP TABLE temp_del_{table} AS SELECT rowid AS rid FROM {table} WHERE project_id=?1"
            ),
            [project_id],
        )?;
    }
    for (table, filter) in CHILD_TABLE_FILTERS {
        tx.execute(
            &format!("CREATE TEMP TABLE temp_del_{table} AS SELECT rowid AS rid FROM {table} WHERE {filter}"),
            [project_id],
        )?;
    }

    let runs_deleted: i64 =
        tx.query_row("SELECT COUNT(*) FROM temp_del_runs", [], |row| row.get(0))?;

    for table in table_names() {
        tx.execute(
            &format!("DELETE FROM {table} WHERE rowid IN (SELECT rid FROM temp_del_{table})"),
            [],
        )?;
    }
    tx.execute("DELETE FROM projects WHERE id=?1", [project_id])?;

    // Drop TEMP tables before committing so the shared connection stays clean.
    for table in table_names() {
        tx.execute(&format!("DROP TABLE temp_del_{table}"), [])?;
    }

    let violation: Option<String> = {
        let mut stmt = tx.prepare("PRAGMA foreign_key_check")?;
        let mut rows = stmt.query([])?;
        match rows.next()? {
            Some(row) => {
                let table: String = row.get(0)?;
                let parent: String = row.get(2)?;
                Some(format!("{table} -> {parent}"))
            }
            None => None,
        }
    };
    if let Some(detail) = violation {
        return Err(StorageError::InvalidValue(format!(
            "项目关联数据清理不完整，已取消删除 ({detail})"
        )));
    }

    Ok(runs_deleted.max(0) as usize)
}
