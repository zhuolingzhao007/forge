//! Mission lifecycle facade. Private modules own persistence, reads and execution rules.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use forge_application::Forge;
use forge_store::{MissionLease, Storage};

mod commands;
mod creation;
mod forks;
mod merges;
mod projections;
mod queries;
mod views;

pub use projections::{projections_from_state, row_from_state};
pub use views::{event_json, mission_summary};

pub const MISSION_LEASE_TTL_MS: i64 = 30_000;

static NEXT_MISSION_ID: AtomicU64 = AtomicU64::new(1);

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn lock_for(id: &str) -> Arc<Mutex<()>> {
    let mut map = LOCKS.lock().unwrap();
    map.entry(id.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn new_mission_id() -> String {
    let n = NEXT_MISSION_ID.fetch_add(1, Ordering::SeqCst);
    format!(
        "mission-{:x}-{:x}-{:x}",
        crate::now_ms(),
        std::process::id(),
        n
    )
}

pub struct MissionService {
    forge: Arc<Forge>,
    lease: Option<MissionLease>,
}

impl Drop for MissionService {
    fn drop(&mut self) {
        if let Some(lease) = &self.lease {
            let _ = self.storage().release_mission_lease(lease);
        }
    }
}

impl MissionService {
    pub fn new(forge: &Arc<Forge>) -> Self {
        Self {
            forge: forge.clone(),
            lease: None,
        }
    }

    /// Bind all worker reads and writes to a single execution generation.
    pub fn claim(forge: &Arc<Forge>, id: &str) -> Result<Option<Self>, String> {
        let Some(lease) = forge
            .storage
            .acquire_mission_lease(id, MISSION_LEASE_TTL_MS)
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let interrupted = lease.interrupted;
        let mut service = Self {
            forge: forge.clone(),
            lease: Some(lease),
        };
        if interrupted {
            match service.recover_interrupted(id) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(error) => {
                    // Preserve the interrupted marker for the next recovery pass.
                    service.lease.take();
                    return Err(error);
                }
            }
        }
        Ok(Some(service))
    }

    pub fn renew(&self) -> Result<bool, String> {
        let lease = self
            .lease
            .as_ref()
            .ok_or("mission has no execution lease")?;
        self.storage()
            .renew_mission_lease(lease, MISSION_LEASE_TTL_MS)
            .map_err(|e| e.to_string())
    }

    pub fn check_execution(&self, id: &str) -> Result<(), String> {
        let lease = self
            .lease
            .as_ref()
            .ok_or("mission has no execution lease")?;
        self.storage()
            .check_mission_lease(id, lease)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn forge(&self) -> &Arc<Forge> {
        &self.forge
    }

    pub(crate) fn storage(&self) -> &Storage {
        self.forge.storage.as_ref()
    }
}
