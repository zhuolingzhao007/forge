use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum AppCommand {
    OpenProject { path: String },
    CreateRun { project_id: String, request: String },
    CancelRun { run_id: String },
    RecoverRun { run_id: String },
    ResumeRun { run_id: String },
    ResolveApproval { approval_id: String, approve: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandEnvelope {
    pub command_id: String,
    pub client_id: String,
    #[serde(default)]
    pub expected_revision: Option<u64>,
    pub command: AppCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandReceipt {
    pub command_id: String,
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub id: String,
    pub name: String,
    pub root: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDto {
    pub id: String,
    pub project_id: String,
    pub request: String,
    pub strategy: String,
    pub status: String,
    pub risk: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDto {
    pub seq: i64,
    pub event_type: String,
    pub payload: Value,
    pub created_at: i64,
}

/// Snapshot cursor + data must be read in one SQLite read transaction by the store.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub cursor: i64,
    pub projects: Vec<ProjectDto>,
    pub runs: Vec<RunDto>,
}
