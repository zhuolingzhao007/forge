use forge_domain::*;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use thiserror::Error;

mod agents;
mod agent_lanes;
pub use agent_lanes::AgentChatLane;
mod artifacts;
mod collaboration;
mod context_mode;
pub use context_mode::{ContextChunkRecord, ContextSourceRecord, ContextStats};
mod conversations;
mod evolution;
mod execution_store;
mod fabric;
mod index_store;
pub use index_store::IndexUpdate;
mod knowledge_store;
mod lab;
mod layers;
mod migrations;
mod mission_changes;
pub use mission_changes::MissionChange;
mod mission_learning_store;
mod mission_merge;
pub use mission_merge::{MergeFile, MergeVersion, MissionMerge, WorkspaceMerge};
mod mission_store;
mod project_delete;
mod projects;
pub use mission_learning_store::{CalibrationRow, PlaybookRecord, TriggerRecord};
mod resume;
pub use resume::{RunPauseOutcome, RunPauseResult};
mod run_missions;
mod runs_store;
mod teams;
pub use mission_store::*;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    InvalidValue(String),
    #[error("项目目录已被替换，请重新定位原项目或将此目录作为新项目打开")]
    ProjectReplaced,
    #[error("mission {0} changed while applying command")]
    MissionConflict(String),
}

const MIGRATIONS: &[(&str, &str)] = &[
    (
        "0001_initial",
        include_str!("../../../migrations/0001_initial.sql"),
    ),
    (
        "0002_tasks",
        include_str!("../../../migrations/0002_tasks.sql"),
    ),
    (
        "0003_verification",
        include_str!("../../../migrations/0003_verification.sql"),
    ),
    (
        "0004_knowledge_cache",
        include_str!("../../../migrations/0004_knowledge_cache.sql"),
    ),
    (
        "0005_sessions",
        include_str!("../../../migrations/0005_sessions.sql"),
    ),
    (
        "0007_execution_plans",
        include_str!("../../../migrations/0007_execution_plans.sql"),
    ),
    (
        "0008_knowledge_deps",
        include_str!("../../../migrations/0008_knowledge_deps.sql"),
    ),
    (
        "0009_observability",
        include_str!("../../../migrations/0009_observability.sql"),
    ),
    (
        "0010_missions",
        include_str!("../../../migrations/0010_missions.sql"),
    ),
    (
        "0011_project_index",
        include_str!("../../../migrations/0011_project_index.sql"),
    ),
    (
        "0012_agents",
        include_str!("../../../migrations/0012_agents.sql"),
    ),
    (
        "0013_conversations",
        include_str!("../../../migrations/0013_conversations.sql"),
    ),
    (
        "0014_artifacts",
        include_str!("../../../migrations/0014_artifacts.sql"),
    ),
    (
        "0015_teams",
        include_str!("../../../migrations/0015_teams.sql"),
    ),
    (
        "0016_team_collab",
        include_str!("../../../migrations/0016_team_collab.sql"),
    ),
    (
        "0017_fabric_foundation",
        include_str!("../../../migrations/0017_fabric_foundation.sql"),
    ),
    (
        "0018_virtual_workspace",
        include_str!("../../../migrations/0018_virtual_workspace.sql"),
    ),
    (
        "0019_evolution",
        include_str!("../../../migrations/0019_evolution.sql"),
    ),
    ("0020_lab", include_str!("../../../migrations/0020_lab.sql")),
    (
        "0021_run_threads",
        include_str!("../../../migrations/0021_run_threads.sql"),
    ),
    (
        "0022_context_mode",
        include_str!("../../../migrations/0022_context_mode.sql"),
    ),
    (
        "0023_run_resume",
        include_str!("../../../migrations/0023_run_resume.sql"),
    ),
    (
        "0024_team_tasks",
        include_str!("../../../migrations/0024_team_tasks.sql"),
    ),
    (
        "0025_evolution_evidence",
        include_str!("../../../migrations/0025_evolution_evidence.sql"),
    ),
    (
        "0026_knowledge_memory",
        include_str!("../../../migrations/0026_knowledge_memory.sql"),
    ),
    (
        "0027_memory_layer",
        include_str!("../../../migrations/0027_memory_layer.sql"),
    ),
    (
        "0028_mission_kernel",
        include_str!("../../../migrations/0028_mission_kernel.sql"),
    ),
    (
        "0029_mission_learning",
        include_str!("../../../migrations/0029_mission_learning.sql"),
    ),
    (
        "0030_mission_trace",
        include_str!("../../../migrations/0030_mission_trace.sql"),
    ),
    (
        "0031_edit_journal_workspace",
        include_str!("../../../migrations/0031_edit_journal_workspace.sql"),
    ),
    (
        "0032_mission_projection_pk",
        include_str!("../../../migrations/0032_mission_projection_pk.sql"),
    ),
    (
        "0033_opportunity_project_scope",
        include_str!("../../../migrations/0033_opportunity_project_scope.sql"),
    ),
    (
        "0034_mission_leases",
        include_str!("../../../migrations/0034_mission_leases.sql"),
    ),
    (
        "0035_mission_merges",
        include_str!("../../../migrations/0035_mission_merges.sql"),
    ),
    (
        "0036_project_workspaces",
        include_str!("../../../migrations/0036_project_workspaces.sql"),
    ),
    (
        "0037_run_missions",
        include_str!("../../../migrations/0037_run_missions.sql"),
    ),
    (
        "0038_project_archive",
        include_str!("../../../migrations/0038_project_archive.sql"),
    ),
    (
        "0039_context_fts",
        include_str!("../../../migrations/0039_context_fts.sql"),
    ),
    (
        "0040_agent_chat_lanes",
        include_str!("../../../migrations/0040_agent_chat_lanes.sql"),
    ),
];

pub struct Storage {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
    mission_notifier: std::sync::OnceLock<Box<dyn Fn(MissionChange) + Send + Sync>>,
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
    #[serde(default)]
    pub workspace_root: Option<String>,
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
        migrations::configure(&conn, path.is_some())?;
        let storage = Self {
            conn: Mutex::new(conn),
            path,
            mission_notifier: Default::default(),
        };
        storage.migrate()?;
        Ok(storage)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn migrate(&self) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        // Acquire the writer lock before checking the registry. Another process
        // may be opening and upgrading the same database concurrently.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (\n                version TEXT PRIMARY KEY,\n                applied_at INTEGER NOT NULL\n            );",
        )?;
        for (version, sql) in MIGRATIONS {
            let exists: Option<String> = tx
                .query_row(
                    "SELECT version FROM schema_migrations WHERE version = ?1",
                    params![version],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_some() {
                continue;
            }
            migrations::apply(&tx, version, sql)?;
            tx.execute(
                "INSERT INTO schema_migrations(version, applied_at) VALUES (?1, ?2)",
                params![version, now_millis()],
            )?;
        }
        tx.commit()?;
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
            "INSERT INTO projects(id, name, root, created_at, updated_at)\n             VALUES (?1, ?2, ?3, ?4, ?5)\n             ON CONFLICT(root) DO UPDATE SET name = excluded.name, updated_at = excluded.updated_at, archived_at = NULL",
            params![project.id.as_str(), project.name, project.root, project.created_at, project.updated_at],
        )?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, root, created_at, updated_at FROM projects WHERE archived_at IS NULL ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], map_project)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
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

    pub fn cache_put(
        &self,
        key: &str,
        outcome: &str,
        result_json: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO verification_cache(cache_key, outcome, result_json, created_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(cache_key) DO UPDATE SET outcome=excluded.outcome, result_json=excluded.result_json, created_at=excluded.created_at",
            params![key, outcome, result_json, now_millis()],
        )?;
        Ok(())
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
    let strategy =
        ExecutionStrategy::parse(&strategy).ok_or_else(|| invalid("strategy", &strategy))?;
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
#[path = "lib_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "projects_tests.rs"]
mod projects_tests;

impl From<StorageError> for ForgeError {
    fn from(err: StorageError) -> Self {
        ForgeError::Storage(err.to_string())
    }
}

fn map_mission(row: &rusqlite::Row<'_>) -> rusqlite::Result<MissionRecord> {
    Ok(MissionRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        objective: row.get(2)?,
        status: row.get(3)?,
        milestones_json: row.get(4)?,
        decisions_json: row.get(5)?,
        unresolved_json: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}
