//! Forge Lab objects: isolated candidate workspaces/build slots and versioned
//! runtime bundles (stable binary + Pi runtime + protocol metadata).

use crate::ids::{LabCandidateId, RuntimeBundleId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LabCandidate {
    pub id: LabCandidateId,
    pub project_id: Option<String>,
    pub base_snapshot_id: String,
    pub layer_id: Option<String>,
    pub slot_path: String,
    /// created | materialized | built | failed | evaluated | promoted | rejected
    pub status: String,
    #[serde(default)]
    pub manifest: Value,
    #[serde(default)]
    pub build_log_blob: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RuntimeBundle {
    pub id: RuntimeBundleId,
    pub candidate_id: Option<String>,
    pub target_id: String,
    pub revision: u64,
    pub label: String,
    pub version: String,
    #[serde(default)]
    pub manifest: Value,
    pub manifest_hash: String,
    /// candidate | active | retired
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub const RUNTIME_BUNDLE_TARGET_KIND: &str = "runtime_bundle";
