//! Execution manifest persistence and policy fingerprinting (Phase A01).

use forge_domain::*;
use forge_store::Storage;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct ExecutionManifestService {
    storage: Arc<Storage>,
}

impl ExecutionManifestService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    /// Freeze and persist a manifest. If `fingerprint` is empty it is computed
    /// from the canonical manifest body; non-empty values are preserved.
    pub fn record(&self, manifest: ExecutionManifest) -> Result<ExecutionManifest, ForgeError> {
        let sealed = if manifest.fingerprint.is_empty() { manifest.seal() } else { manifest };
        self.storage.upsert_execution_manifest(&sealed)?;
        Ok(sealed)
    }

    pub fn get(&self, run_id: &str) -> Result<Option<ExecutionManifest>, ForgeError> {
        Ok(self.storage.get_execution_manifest(run_id)?)
    }

    pub fn list(&self, limit: usize) -> Result<Vec<ExecutionManifest>, ForgeError> {
        Ok(self.storage.list_execution_manifests(limit)?)
    }
}

/// Deterministic fingerprint for a policy/environment description.
pub fn policy_fingerprint(value: &Value) -> String {
    let canonical = serde_json::to_string(value).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()
}
