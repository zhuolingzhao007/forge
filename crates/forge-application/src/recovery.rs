use forge_domain::{now_millis, ForgeError, RunCheckpoint, RunLease, RunResumeState};

use forge_store::{NewEvent, Storage};

use std::collections::BTreeSet;

use std::path::{Path, PathBuf};

use std::sync::Arc;

mod guard;
mod ops;
mod reconcile;

#[allow(unused_imports)]
pub use reconcile::{ReconciliationReport, reconcile_edits, reconcile_edits_for_run};
#[allow(unused_imports)]
pub(crate) use reconcile::hash_text;
#[allow(unused_imports)]
pub use guard::RunLeaseGuard;
#[allow(unused_imports)]
pub use ops::ResumePlan;
#[allow(unused_imports)]
pub(crate) use ops::*;

/// Durable execution-state service: resume cursors, append-only checkpoints,
/// leases with generation fencing, and reconciliation before resume.
#[derive(Clone)]
pub struct RecoveryService {
    storage: Arc<Storage>,
    data_dir: PathBuf,
}

impl RecoveryService {
    pub fn new(storage: Arc<Storage>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            storage,
            data_dir: data_dir.into(),
        }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn get_state(&self, run_id: &str) -> Result<Option<RunResumeState>, ForgeError> {
        Ok(self.storage.get_run_resume_state(run_id)?)
    }

    pub fn list_states(&self, limit: usize) -> Result<Vec<RunResumeState>, ForgeError> {
        Ok(self.storage.list_run_resume_states(limit)?)
    }

    pub fn list_checkpoints(
        &self,
        run_id: &str,
        limit: usize,
    ) -> Result<Vec<RunCheckpoint>, ForgeError> {
        Ok(self.storage.list_run_checkpoints(run_id, limit)?)
    }

    pub fn latest_checkpoint(&self, run_id: &str) -> Result<Option<RunCheckpoint>, ForgeError> {
        Ok(self.storage.latest_run_checkpoint(run_id)?)
    }

    pub fn get_lease(&self, run_id: &str) -> Result<Option<RunLease>, ForgeError> {
        Ok(self.storage.get_run_lease(run_id)?)
    }

    pub fn list_leases(&self, limit: usize) -> Result<Vec<RunLease>, ForgeError> {
        Ok(self.storage.list_run_leases(limit)?)
    }
}

#[cfg(test)]
mod tests;
