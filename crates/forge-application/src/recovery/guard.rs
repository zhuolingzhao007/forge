use super::*;

/// Owns a run lease and releases it on drop. Also carries the generation used
/// for fencing stale writers after a resume.
pub struct RunLeaseGuard {
    storage: Arc<Storage>,
    run_id: String,
    owner: String,
    generation: u64,
    released: bool,
}

impl RunLeaseGuard {
    pub(crate) fn new(storage: Arc<Storage>, run_id: String, owner: String, generation: u64) -> Self {
        Self {
            storage,
            run_id,
            owner,
            generation,
            released: false,
        }
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn release(&mut self) {
        if !self.released {
            let _ = self
                .storage
                .release_run_lease(&self.run_id, &self.owner, self.generation);
            self.released = true;
        }
    }
}

impl Drop for RunLeaseGuard {
    fn drop(&mut self) {
        self.release();
    }
}
