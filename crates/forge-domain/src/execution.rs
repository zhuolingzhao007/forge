//! Immutable execution manifests: pin every moving part of a run so observed
//! performance can be explained and compared later.

use crate::ids::{AgentId, RunId, SnapshotId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentRevisionRef {
    pub agent_id: AgentId,
    pub revision: u64,
    #[serde(default)]
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelIdentity {
    pub provider: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkillRevisionRef {
    pub skill_id: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnowledgeRevisionRef {
    pub knowledge_id: String,
    #[serde(default)]
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolRevisionRef {
    pub name: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderRevision {
    pub provider_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub version: String,
}

/// A frozen snapshot of everything that influenced a run. Optional fields left
/// as `None` mean the value was unavailable (never fabricated); `unavailable`
/// lists the reasons explicitly.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecutionManifest {
    pub run_id: RunId,
    #[serde(default)]
    pub agent: Option<AgentRevisionRef>,
    #[serde(default)]
    pub agents: Vec<AgentRevisionRef>,
    #[serde(default)]
    pub model: Option<ModelIdentity>,
    #[serde(default)]
    pub skills: Vec<SkillRevisionRef>,
    #[serde(default)]
    pub knowledge: Vec<KnowledgeRevisionRef>,
    #[serde(default)]
    pub tools: Vec<ToolRevisionRef>,
    #[serde(default)]
    pub providers: Vec<ProviderRevision>,
    #[serde(default)]
    pub project_snapshot: Option<SnapshotId>,
    #[serde(default)]
    pub policy_fingerprint: String,
    #[serde(default)]
    pub context_manifest: Option<String>,
    #[serde(default)]
    pub pi_sdk_version: Option<String>,
    #[serde(default)]
    pub forge_version: String,
    #[serde(default)]
    pub environment: Value,
    #[serde(default)]
    pub unavailable: Vec<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub fingerprint: String,
}

pub fn execution_manifest_fingerprint(manifest: &ExecutionManifest) -> String {
    let mut blank = manifest.clone();
    blank.fingerprint.clear();
    let canonical = serde_json::to_string(&blank).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()
}

/// Durable cursor for a run that can be resumed after a process restart or a
/// runtime generation switch.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunResumeState {
    pub run_id: String,
    /// `run` for a single-agent run, `team` for a team plan run.
    pub kind: String,
    pub generation: u64,
    pub runtime_bundle_id: Option<String>,
    pub phase: String,
    pub session_id: Option<String>,
    pub workspace_root: String,
    pub workspace_snapshot_id: Option<String>,
    pub plan_revision: u64,
    pub last_event_seq: i64,
    pub resume_payload_json: String,
    /// active | resuming | paused | completed | failed | cancelled
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Append-only checkpoint recorded at a safe execution boundary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunCheckpoint {
    pub id: String,
    pub run_id: String,
    pub sequence: i64,
    pub phase: String,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub snapshot_id: Option<String>,
    pub payload_json: String,
    pub created_at: i64,
}

/// Identifies one execution owner. A delegated write must recheck it at commit time.
#[derive(Debug, Clone)]
pub struct RunFence {
    pub run_id: String,
    pub owner: String,
    pub generation: u64,
}

/// Cross-process execution lease with generation fencing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunLease {
    pub run_id: String,
    pub owner: String,
    pub pid: Option<i64>,
    pub generation: u64,
    pub heartbeat_at: i64,
    pub expires_at: i64,
    pub created_at: i64,
}

impl ExecutionManifest {
    pub fn new(run_id: RunId, forge_version: impl Into<String>) -> Self {
        Self {
            run_id,
            agent: None,
            agents: Vec::new(),
            model: None,
            skills: Vec::new(),
            knowledge: Vec::new(),
            tools: Vec::new(),
            providers: Vec::new(),
            project_snapshot: None,
            policy_fingerprint: String::new(),
            context_manifest: None,
            pi_sdk_version: None,
            forge_version: forge_version.into(),
            environment: serde_json::json!({}),
            unavailable: Vec::new(),
            created_at: crate::now_millis(),
            fingerprint: String::new(),
        }
    }

    pub fn seal(mut self) -> Self {
        self.fingerprint = execution_manifest_fingerprint(&self);
        self
    }
}
