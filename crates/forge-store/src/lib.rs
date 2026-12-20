use forge_domain::*;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use thiserror::Error;

mod agents;
mod artifacts;
mod collaboration;
mod conversations;
mod evolution;
mod fabric;
mod lab;
mod layers;
mod teams;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid stored value: {0}")]
    InvalidValue(String),
}

const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_initial", include_str!("../../../migrations/0001_initial.sql")),
    ("0002_tasks", include_str!("../../../migrations/0002_tasks.sql")),
    ("0003_verification", include_str!("../../../migrations/0003_verification.sql")),
    ("0004_knowledge_cache", include_str!("../../../migrations/0004_knowledge_cache.sql")),
    ("0005_sessions", include_str!("../../../migrations/0005_sessions.sql")),
    ("0007_execution_plans", include_str!("../../../migrations/0007_execution_plans.sql")),
    ("0008_knowledge_deps", include_str!("../../../migrations/0008_knowledge_deps.sql")),
    ("0009_observability", include_str!("../../../migrations/0009_observability.sql")),
    ("0010_missions", include_str!("../../../migrations/0010_missions.sql")),
    ("0011_project_index", include_str!("../../../migrations/0011_project_index.sql")),
    ("0012_agents", include_str!("../../../migrations/0012_agents.sql")),
    ("0013_conversations", include_str!("../../../migrations/0013_conversations.sql")),
    ("0014_artifacts", include_str!("../../../migrations/0014_artifacts.sql")),
    ("0015_teams", include_str!("../../../migrations/0015_teams.sql")),
    ("0016_team_collab", include_str!("../../../migrations/0016_team_collab.sql")),
    ("0017_fabric_foundation", include_str!("../../../migrations/0017_fabric_foundation.sql")),
    ("0018_virtual_workspace", include_str!("../../../migrations/0018_virtual_workspace.sql")),
    ("0019_evolution", include_str!("../../../migrations/0019_evolution.sql")),
    ("0020_lab", include_str!("../../../migrations/0020_lab.sql")),
];

pub struct Storage {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EventRecord {
    pub seq: i64,
    pub event_id: String,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
    pub event_type: String,
    pub payload_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewEvent {
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
    pub event_type: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AgentSessionRecord {
    pub id: String,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub workspace_root: String,
    pub session_file: Option<String>,
    pub model_provider: Option<String>,
    pub model_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CheckpointRecord {
    pub id: String,
    pub run_id: Option<String>,
    pub attempt_id: Option<String>,
    pub task_id: Option<String>,
    pub workspace_path: Option<String>,
    pub file_hash: Option<String>,
    pub result_fingerprint: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EditJournalRecord {
    pub id: String,
    pub run_id: Option<String>,
    pub session_id: Option<String>,
    pub tool: String,
    pub path: String,
    pub before_hash: Option<String>,
    pub after_hash: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EvaluationRunRecord {
    pub id: String,
    pub fixture_id: String,
    pub variant_id: String,
    pub success: bool,
    pub duration_ms: i64,
    pub result_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct IndexedFileRecord {
    pub project_id: String,
    pub relative_path: String,
    pub content_hash: String,
    pub size_bytes: i64,
    pub language: Option<String>,
    pub component_id: Option<String>,
    pub indexed_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ComponentRecord {
    pub project_id: String,
    pub id: String,
    pub name: String,
    pub root: String,
    pub language: Option<String>,
    pub manifest: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SymbolRecord {
    pub project_id: String,
    pub path: String,
    pub line: i64,
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MissionRecord {
    pub id: String,
    pub project_id: String,
    pub objective: String,
    pub status: String,
    pub milestones_json: String,
    pub decisions_json: String,
    pub unresolved_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HandoffRecord {
    pub id: String,
    pub mission_id: String,
    pub run_id: Option<String>,
    pub completed_json: String,
    pub remaining_json: String,
    pub decisions_json: String,
    pub contracts_json: String,
    pub evidence_json: String,
    pub workspace_revision: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SpanRecord {
    pub id: String,
    pub run_id: String,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
    pub parent_id: Option<String>,
    pub kind: String,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub attributes_json: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub session_id: String,
    pub run_id: Option<String>,
    pub invocation_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub name: String,
    pub arguments_json: String,
    pub result_json: String,
    pub success: bool,
    pub duration_ms: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct VerificationResultRecord {
    pub id: String,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub outcome: String,
    pub executed_level: String,
    pub plan_json: String,
    pub result_json: String,
    pub created_at: i64,
}

impl Storage {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        Self::init(conn, Some(path))
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn, None)
    }

    fn init(conn: Connection, path: Option<PathBuf>) -> Result<Self, StorageError> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        if path.is_some() {
            let _ = conn.pragma_update(None, "journal_mode", "WAL");
            // WAL + NORMAL keeps commits durable across app crashes while avoiding an fsync per write.
            let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        }
        let storage = Self { conn: Mutex::new(conn), path };
        storage.migrate()?;
        Ok(storage)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn migrate(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (\n                version TEXT PRIMARY KEY,\n                applied_at INTEGER NOT NULL\n            );",
        )?;
        for (version, sql) in MIGRATIONS {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT version FROM schema_migrations WHERE version = ?1",
                    params![version],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_some() {
                continue;
            }
            conn.execute_batch(sql)?;
            conn.execute(
                "INSERT INTO schema_migrations(version, applied_at) VALUES (?1, ?2)",
                params![version, now_millis()],
            )?;
        }
        Ok(())
    }

    pub fn applied_migrations(&self) -> Result<Vec<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn upsert_project(&self, project: &Project) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO projects(id, name, root, created_at, updated_at)\n             VALUES (?1, ?2, ?3, ?4, ?5)\n             ON CONFLICT(root) DO UPDATE SET name = excluded.name, updated_at = excluded.updated_at",
            params![project.id.as_str(), project.name, project.root, project.created_at, project.updated_at],
        )?;
        Ok(())
    }

    pub fn find_project_by_root(&self, root: &str) -> Result<Option<Project>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, name, root, created_at, updated_at FROM projects WHERE root = ?1",
            params![root],
            map_project,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, name, root, created_at, updated_at FROM projects ORDER BY updated_at DESC")?;
        let rows = stmt.query_map([], map_project)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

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
        tx.execute(
            "UPDATE runs SET status=?2, updated_at=?3 WHERE id=?1",
            params![run.id.as_str(), run.status.as_str(), run.updated_at],
        )?;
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
        tx.execute(
            "INSERT INTO runs(id, project_id, request, strategy, status, risk, base_revision, plan_revision, created_at, updated_at)\n             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                run.id.as_str(), run.project_id.as_str(), run.request, run.strategy.as_str(),
                run.status.as_str(), run.risk.as_str(), run.base_revision,
                run.plan_revision as i64, run.created_at, run.updated_at
            ],
        )?;
        tx.execute(
            "INSERT INTO events(event_id, project_id, run_id, event_type, payload_json, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                uuid::Uuid::new_v4().to_string(), run.project_id.to_string(), run.id.to_string(),
                "run.created", payload_json, now_millis()
            ],
        )?;
        tx.commit()?;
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

    pub fn list_runs(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<Run>, StorageError> {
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
        conn.execute("DELETE FROM task_dependencies WHERE task_id=?1", params![task.id.as_str()])?;
        for dep in &task.dependencies {
            conn.execute(
                "INSERT INTO task_dependencies(task_id, dependency_id) VALUES (?1, ?2)",
                params![task.id.as_str(), dep.as_str()],
            )?;
        }
        Ok(())
    }

    pub fn list_task_ids_by_status(&self, run_id: &str) -> Result<Vec<(String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, status FROM tasks WHERE run_id=?1 ORDER BY rowid")?;
        let rows = stmt.query_map(params![run_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Persisted task dependency edges for a run (`(task_id, dependency_id)`), used by
    /// critical-path analysis.
    pub fn list_task_dependencies(&self, run_id: &str) -> Result<Vec<(String, String)>, StorageError> {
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

    pub fn list_events(&self, run_id: Option<&str>, after_seq: i64, limit: usize) -> Result<Vec<EventRecord>, StorageError> {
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

    /// Read cursor + projects + runs inside one transaction so UI snapshots are consistent.
    pub fn read_snapshot(&self, run_limit: usize) -> Result<(i64, Vec<Project>, Vec<Run>), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let cursor: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| row.get(0))?;
        let mut projects = Vec::new();
        {
            let mut stmt = tx.prepare("SELECT id, name, root, created_at, updated_at FROM projects ORDER BY updated_at DESC")?;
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
        let seq: Option<i64> = conn.query_row("SELECT MAX(seq) FROM events", [], |row| row.get(0))?;
        Ok(seq.unwrap_or(0))
    }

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

    pub fn insert_verification_result(&self, record: &VerificationResultRecord) -> Result<(), StorageError> {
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

    pub fn list_agent_sessions(&self, limit: usize) -> Result<Vec<AgentSessionRecord>, StorageError> {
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

    pub fn latest_plan_revision(&self, run_id: &str) -> Result<Option<(i64, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT revision, proposal_json FROM plan_revisions WHERE run_id=?1 ORDER BY revision DESC LIMIT 1",
            params![run_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn add_knowledge_dependency(&self, knowledge_id: &str, path: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO knowledge_dependencies(knowledge_id, dependency_path, created_at) VALUES (?1,?2,?3)",
            params![knowledge_id, path, now_millis()],
        )?;
        Ok(())
    }

    pub fn invalidate_knowledge_for_path(&self, path: &str) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO knowledge_invalidations(knowledge_id, path, created_at)\n             SELECT knowledge_id, ?1, ?2 FROM knowledge_dependencies WHERE dependency_path=?1",
            params![path, now_millis()],
        )?;
        Ok(changed)
    }

    pub fn clear_knowledge_invalidation(&self, knowledge_id: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM knowledge_invalidations WHERE knowledge_id=?1", params![knowledge_id])? > 0)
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
            "INSERT INTO edit_journal(id, run_id, session_id, tool, path, before_hash, after_hash, status, created_at, updated_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![rec.id, rec.run_id, rec.session_id, rec.tool, rec.path, rec.before_hash, rec.after_hash, rec.status, rec.created_at, rec.updated_at],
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

    pub fn list_edit_journal(&self, status: Option<&str>) -> Result<Vec<EditJournalRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        let mapper = |row: &rusqlite::Row<'_>| {
            Ok(EditJournalRecord {
                id: row.get(0)?,
                run_id: row.get(1)?,
                session_id: row.get(2)?,
                tool: row.get(3)?,
                path: row.get(4)?,
                before_hash: row.get(5)?,
                after_hash: row.get(6)?,
                status: row.get(7)?,
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
            })
        };
        if let Some(status) = status {
            let mut stmt = conn.prepare("SELECT id, run_id, session_id, tool, path, before_hash, after_hash, status, created_at, updated_at FROM edit_journal WHERE status=?1 ORDER BY created_at")?;
            for r in stmt.query_map(params![status], mapper)? { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare("SELECT id, run_id, session_id, tool, path, before_hash, after_hash, status, created_at, updated_at FROM edit_journal ORDER BY created_at")?;
            for r in stmt.query_map([], mapper)? { rows.push(r?); }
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
            "INSERT INTO missions(id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, remaining_budget_json, created_at, updated_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,'{}',?8,?9)\n             ON CONFLICT(id) DO UPDATE SET objective=excluded.objective, status=excluded.status, milestones_json=excluded.milestones_json, decisions_json=excluded.decisions_json, unresolved_json=excluded.unresolved_json, updated_at=excluded.updated_at",
            params![m.id, m.project_id, m.objective, m.status, m.milestones_json, m.decisions_json, m.unresolved_json, m.created_at, m.updated_at],
        )?;
        Ok(())
    }

    pub fn get_mission(&self, id: &str) -> Result<Option<MissionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, created_at, updated_at FROM missions WHERE id=?1",
            params![id],
            |row| Ok(MissionRecord {
                id: row.get(0)?, project_id: row.get(1)?, objective: row.get(2)?, status: row.get(3)?,
                milestones_json: row.get(4)?, decisions_json: row.get(5)?, unresolved_json: row.get(6)?,
                created_at: row.get(7)?, updated_at: row.get(8)?,
            }),
        ).optional().map_err(Into::into)
    }

    pub fn list_missions(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<MissionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare("SELECT id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, created_at, updated_at FROM missions WHERE project_id=?1 ORDER BY updated_at DESC LIMIT ?2")?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_mission)?;
            for r in mapped { out.push(r?); }
        } else {
            let mut stmt = conn.prepare("SELECT id, project_id, objective, status, milestones_json, decisions_json, unresolved_json, created_at, updated_at FROM missions ORDER BY updated_at DESC LIMIT ?1")?;
            let mapped = stmt.query_map(params![limit as i64], map_mission)?;
            for r in mapped { out.push(r?); }
        }
        Ok(out)
    }

    pub fn insert_handoff(&self, h: &HandoffRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mission_handoffs(id, mission_id, run_id, completed_json, remaining_json, decisions_json, contracts_json, evidence_json, workspace_revision, created_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![h.id, h.mission_id, h.run_id, h.completed_json, h.remaining_json, h.decisions_json, h.contracts_json, h.evidence_json, h.workspace_revision, h.created_at],
        )?;
        Ok(())
    }

    pub fn latest_handoff(&self, mission_id: &str) -> Result<Option<HandoffRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, mission_id, run_id, completed_json, remaining_json, decisions_json, contracts_json, evidence_json, workspace_revision, created_at\n             FROM mission_handoffs WHERE mission_id=?1 ORDER BY created_at DESC LIMIT 1",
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

    pub fn list_indexed_files(&self, project_id: &str) -> Result<Vec<IndexedFileRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT project_id, relative_path, content_hash, size_bytes, language, component_id, indexed_at FROM indexed_files WHERE project_id=?1")?;
        let mapped = stmt.query_map(params![project_id], |row| Ok(IndexedFileRecord {
            project_id: row.get(0)?, relative_path: row.get(1)?, content_hash: row.get(2)?, size_bytes: row.get(3)?,
            language: row.get(4)?, component_id: row.get(5)?, indexed_at: row.get(6)?,
        }))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn upsert_indexed_file(&self, f: &IndexedFileRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO indexed_files(project_id, relative_path, content_hash, size_bytes, language, component_id, indexed_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7)\n             ON CONFLICT(project_id, relative_path) DO UPDATE SET content_hash=excluded.content_hash, size_bytes=excluded.size_bytes, language=excluded.language, component_id=excluded.component_id, indexed_at=excluded.indexed_at",
            params![f.project_id, f.relative_path, f.content_hash, f.size_bytes, f.language, f.component_id, f.indexed_at],
        )?;
        Ok(())
    }

    pub fn remove_indexed_file(&self, project_id: &str, relative_path: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM indexed_files WHERE project_id=?1 AND relative_path=?2", params![project_id, relative_path])?;
        conn.execute("DELETE FROM project_symbols WHERE project_id=?1 AND path=?2", params![project_id, relative_path])?;
        Ok(())
    }

    pub fn replace_components(&self, project_id: &str, components: &[ComponentRecord]) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM project_components WHERE project_id=?1", params![project_id])?;
        for c in components {
            conn.execute(
                "INSERT INTO project_components(project_id, id, name, root, language, manifest) VALUES (?1,?2,?3,?4,?5,?6)",
                params![project_id, c.id, c.name, c.root, c.language, c.manifest],
            )?;
        }
        Ok(())
    }

    pub fn list_components(&self, project_id: &str) -> Result<Vec<ComponentRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT project_id, id, name, root, language, manifest FROM project_components WHERE project_id=?1 ORDER BY id")?;
        let mapped = stmt.query_map(params![project_id], |row| Ok(ComponentRecord {
            project_id: row.get(0)?, id: row.get(1)?, name: row.get(2)?, root: row.get(3)?, language: row.get(4)?, manifest: row.get(5)?,
        }))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn replace_symbols_for_path(&self, project_id: &str, path: &str, symbols: &[SymbolRecord]) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM project_symbols WHERE project_id=?1 AND path=?2", params![project_id, path])?;
        for sym in symbols {
            conn.execute(
                "INSERT OR IGNORE INTO project_symbols(project_id, path, line, name, kind, container) VALUES (?1,?2,?3,?4,?5,?6)",
                params![project_id, sym.path, sym.line, sym.name, sym.kind, sym.container],
            )?;
        }
        Ok(())
    }

    pub fn search_symbols(&self, project_id: &str, query: &str, limit: usize) -> Result<Vec<SymbolRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT project_id, path, line, name, kind, container FROM project_symbols\n             WHERE project_id=?1 AND (name LIKE ?2 OR kind LIKE ?2) ORDER BY name LIMIT ?3",
        )?;
        let pattern = format!("%{query}%");
        let mapped = stmt.query_map(params![project_id, pattern, limit as i64], |row| Ok(SymbolRecord {
            project_id: row.get(0)?, path: row.get(1)?, line: row.get(2)?, name: row.get(3)?, kind: row.get(4)?, container: row.get(5)?,
        }))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_index_meta(&self, project_id: &str, root: &str, generation: i64, fingerprint: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO project_index_meta(project_id, root, generation, fingerprint, updated_at) VALUES (?1,?2,?3,?4,?5)\n             ON CONFLICT(project_id) DO UPDATE SET generation=excluded.generation, fingerprint=excluded.fingerprint, updated_at=excluded.updated_at",
            params![project_id, root, generation, fingerprint, now_millis()],
        )?;
        Ok(())
    }

    pub fn index_generation(&self, project_id: &str) -> Result<i64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let gen: Option<i64> = conn.query_row("SELECT generation FROM project_index_meta WHERE project_id=?1", params![project_id], |r| r.get(0)).optional()?;
        Ok(gen.unwrap_or(0))
    }

    pub fn count_evaluation_runs_before(&self, cutoff_ms: i64) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM evaluation_runs WHERE created_at < ?1", params![cutoff_ms], |r| r.get(0))?;
        Ok(n as usize)
    }

    pub fn delete_evaluation_runs_before(&self, cutoff_ms: i64) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM evaluation_runs WHERE created_at < ?1", params![cutoff_ms])?)
    }

    pub fn list_tool_calls(&self, run_id: &str) -> Result<Vec<ToolCallRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, session_id, run_id, invocation_id, tool_call_id, name, arguments_json, result_json, success, duration_ms, created_at
             FROM tool_calls WHERE run_id=?1 ORDER BY created_at",
        )?;
        let mapped = stmt.query_map(params![run_id], |row| {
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

    pub fn list_verification_results(&self, run_id: &str) -> Result<Vec<(String, String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT outcome, executed_level, result_json FROM verification_results WHERE run_id=?1 ORDER BY created_at",
        )?;
        let mapped = stmt.query_map(params![run_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn cache_get(&self, key: &str) -> Result<Option<(String, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT outcome, result_json FROM verification_cache WHERE cache_key=?1",
            params![key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn cache_put(&self, key: &str, outcome: &str, result_json: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO verification_cache(cache_key, outcome, result_json, created_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(cache_key) DO UPDATE SET outcome=excluded.outcome, result_json=excluded.result_json, created_at=excluded.created_at",
            params![key, outcome, result_json, now_millis()],
        )?;
        Ok(())
    }

    pub fn insert_knowledge(&self, item: &KnowledgeItem) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO knowledge_items(id, project_id, kind, title, content, source, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, title=excluded.title, content=excluded.content, source=excluded.source, updated_at=excluded.updated_at",
            params![item.id, item.project_id, item.kind, item.title, item.content, item.source, item.created_at, item.updated_at],
        )?;
        Ok(())
    }

    pub fn list_knowledge(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<KnowledgeItem>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, kind, title, content, source, created_at, updated_at FROM knowledge_items
                 WHERE project_id=?1 OR project_id IS NULL ORDER BY updated_at DESC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_knowledge)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, kind, title, content, source, created_at, updated_at FROM knowledge_items
                 ORDER BY updated_at DESC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit as i64], map_knowledge)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }

    pub fn insert_experience(&self, exp: &Experience) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO experiences(id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                exp.id, exp.title, exp.rule, exp.scope_json, exp.status.as_str(), exp.evidence_json,
                exp.occurrences as i64, exp.confidence as f64, exp.created_at, exp.last_applied_at
            ],
        )?;
        Ok(())
    }

    pub fn find_experience_by_title(&self, title: &str) -> Result<Option<Experience>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at FROM experiences WHERE title=?1",
            params![title],
            map_experience,
        ).optional().map_err(Into::into)
    }

    pub fn bump_experience(&self, id: &str, evidence_json: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE experiences SET occurrences = occurrences + 1, evidence_json = ?2 WHERE id = ?1",
            params![id, evidence_json],
        )?;
        Ok(())
    }

    pub fn get_experience(&self, id: &str) -> Result<Option<Experience>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at FROM experiences WHERE id=?1",
            params![id],
            map_experience,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn mark_experience_applied(&self, id: &str, at: i64) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET last_applied_at=?2 WHERE id=?1",
            params![id, at],
        )?;
        Ok(changed > 0)
    }

    pub fn update_experience_feedback(&self, id: &str, status: ExperienceStatus, confidence: f32) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET status=?2, confidence=?3 WHERE id=?1",
            params![id, status.as_str(), confidence as f64],
        )?;
        Ok(changed > 0)
    }

    pub fn set_experience_status(&self, id: &str, status: ExperienceStatus) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET status=?2 WHERE id=?1",
            params![id, status.as_str()],
        )?;
        Ok(changed > 0)
    }

    pub fn list_experiences(&self, status: Option<ExperienceStatus>, limit: usize) -> Result<Vec<Experience>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(status) = status {
            let mut stmt = conn.prepare(
                "SELECT id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at
                 FROM experiences WHERE status=?1 ORDER BY confidence DESC, occurrences DESC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![status.as_str(), limit as i64], map_experience)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at
                 FROM experiences ORDER BY confidence DESC, occurrences DESC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit as i64], map_experience)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }

    pub fn insert_measurement(&self, m: &Measurement) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO measurements(id, project_id, key, value, unit, revision, measured_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![m.id, m.project_id, m.key, m.value, m.unit, m.revision, m.measured_at],
        )?;
        Ok(())
    }

    pub fn list_measurements(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<Measurement>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, key, value, unit, revision, measured_at FROM measurements WHERE project_id=?1 ORDER BY measured_at DESC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_measurement)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, key, value, unit, revision, measured_at FROM measurements ORDER BY measured_at DESC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit as i64], map_measurement)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }

}

fn map_project(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get::<_, String>(0)?.into(),
        name: row.get(1)?,
        root: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn map_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let strategy: String = row.get(3)?;
    let status: String = row.get(4)?;
    let risk: String = row.get(5)?;
    let invalid = |field: &str, value: &str| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid {field}: {value}"),
            )),
        )
    };
    let strategy = ExecutionStrategy::parse(&strategy).ok_or_else(|| invalid("strategy", &strategy))?;
    let status = RunStatus::parse(&status).ok_or_else(|| invalid("status", &status))?;
    let risk = RiskLevel::parse(&risk).ok_or_else(|| invalid("risk", &risk))?;
    Ok(Run {
        id: row.get::<_, String>(0)?.into(),
        project_id: row.get::<_, String>(1)?.into(),
        request: row.get(2)?,
        strategy,
        status,
        risk,
        base_revision: row.get(6)?,
        plan_revision: row.get::<_, i64>(7)? as u64,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn map_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<EventRecord> {
    Ok(EventRecord {
        seq: row.get(0)?,
        event_id: row.get(1)?,
        project_id: row.get(2)?,
        run_id: row.get(3)?,
        task_id: row.get(4)?,
        attempt_id: row.get(5)?,
        event_type: row.get(6)?,
        payload_json: row.get(7)?,
        created_at: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_project() -> Project {
        Project {
            id: ProjectId::new(),
            name: "demo".into(),
            root: "/tmp/demo".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        }
    }

    #[test]
    fn migrations_apply_once_and_roundtrip_run_and_events() {
        let storage = Storage::open_in_memory().unwrap();
        assert_eq!(storage.applied_migrations().unwrap().len(), 19);
        let project = sample_project();
        storage.upsert_project(&project).unwrap();
        let run = Run {
            id: RunId::new(),
            project_id: project.id.clone(),
            request: "fix bug".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Executing,
            risk: RiskLevel::Low,
            base_revision: Some("abc".into()),
            plan_revision: 0,
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.insert_run(&run).unwrap();
        let seq = storage
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "run.created".into(),
                payload_json: "{}".into(),
            })
            .unwrap();
        assert!(seq > 0);
        let loaded = storage.get_run(run.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.status, RunStatus::Executing);
        let events = storage.list_events(Some(run.id.as_str()), 0, 10).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "run.created");
    }

    #[test]
    fn agent_session_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let record = AgentSessionRecord {
            id: "sess-1".into(),
            project_id: Some("p".into()),
            run_id: Some("r".into()),
            workspace_root: "/tmp/p".into(),
            session_file: Some("/tmp/p/sessions/sess-1/0.jsonl".into()),
            model_provider: Some("magpie".into()),
            model_id: Some("free".into()),
            created_at: 1,
            updated_at: 1,
        };
        storage.upsert_agent_session(&record).unwrap();
        let loaded = storage.get_agent_session("sess-1").unwrap().unwrap();
        assert_eq!(loaded.workspace_root, "/tmp/p");
        assert_eq!(storage.list_agent_sessions(5).unwrap().len(), 1);
    }

    #[test]
    fn foreign_keys_reject_unknown_project() {
        let storage = Storage::open_in_memory().unwrap();
        let run = Run {
            id: RunId::new(),
            project_id: ProjectId::from("missing"),
            request: "x".into(),
            strategy: ExecutionStrategy::Direct,
            status: RunStatus::Created,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: 0,
            updated_at: 0,
        };
        assert!(storage.insert_run(&run).is_err());
    }
}

fn map_knowledge(row: &rusqlite::Row<'_>) -> rusqlite::Result<KnowledgeItem> {
    Ok(KnowledgeItem {
        id: row.get(0)?,
        project_id: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        content: row.get(4)?,
        source: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn map_experience(row: &rusqlite::Row<'_>) -> rusqlite::Result<Experience> {
    let status_raw: String = row.get(4)?;
    let status = ExperienceStatus::parse(&status_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid experience status: {status_raw}"))),
        )
    })?;
    Ok(Experience {
        id: row.get(0)?,
        title: row.get(1)?,
        rule: row.get(2)?,
        scope_json: row.get(3)?,
        status,
        evidence_json: row.get(5)?,
        occurrences: row.get::<_, i64>(6)? as u32,
        confidence: row.get::<_, f64>(7)? as f32,
        created_at: row.get(8)?,
        last_applied_at: row.get(9)?,
    })
}

fn map_measurement(row: &rusqlite::Row<'_>) -> rusqlite::Result<Measurement> {
    Ok(Measurement {
        id: row.get(0)?,
        project_id: row.get(1)?,
        key: row.get(2)?,
        value: row.get(3)?,
        unit: row.get(4)?,
        revision: row.get(5)?,
        measured_at: row.get(6)?,
    })
}


impl From<StorageError> for ForgeError {
    fn from(err: StorageError) -> Self {
        ForgeError::Storage(err.to_string())
    }
}

fn map_mission(row: &rusqlite::Row<'_>) -> rusqlite::Result<MissionRecord> {
    Ok(MissionRecord {
        id: row.get(0)?, project_id: row.get(1)?, objective: row.get(2)?, status: row.get(3)?,
        milestones_json: row.get(4)?, decisions_json: row.get(5)?, unresolved_json: row.get(6)?,
        created_at: row.get(7)?, updated_at: row.get(8)?,
    })
}
