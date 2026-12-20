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
