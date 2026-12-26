use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use forge_protocol::runtime::PromptImage;
pub(crate) use forge_runtime::session::{LoopControl, SessionSpec};
use forge_runtime::session::{run_prompt_turn, SessionRunState};
use serde_json::Value;

use crate::shared_runtime;

static SESSION_LEASES: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_SESSION_LEASE: AtomicU64 = AtomicU64::new(1);

/// Exclusive occupancy of one Pi session. Released only after the runtime
/// session is closed and persistence is finished (or on guard drop).
pub(crate) struct SessionLease {
    key: String,
    token: u64,
    released: bool,
}

impl SessionLease {
    pub(crate) fn release(&mut self) {
        if self.released {
            return;
        }
        if let Ok(mut leases) = SESSION_LEASES.lock() {
            if leases.get(&self.key).copied() == Some(self.token) {
                leases.remove(&self.key);
            }
        }
        self.released = true;
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        self.release();
    }
}

pub(crate) fn acquire_session_lease(data_dir: &Path, session_id: &str) -> Result<SessionLease, String> {
    let root = data_dir.canonicalize().unwrap_or_else(|_| data_dir.to_path_buf());
    let key = format!("{}::{}", root.display(), session_id);
    let mut leases = SESSION_LEASES
        .lock()
        .map_err(|_| "session lease registry poisoned".to_string())?;
    if leases.contains_key(&key) {
        return Err("会话正在执行中，请等待完成后再发送".into());
    }
    let token = NEXT_SESSION_LEASE.fetch_add(1, Ordering::SeqCst);
    leases.insert(key.clone(), token);
    Ok(SessionLease { key, token, released: false })
}

/// Desktop prompts use the shared Pi process and wait up to the full turn timeout.
pub(crate) async fn run_prompt_session<F, T>(
    data_dir: &Path,
    spec: SessionSpec,
    invocation_id: &str,
    prompt: &str,
    images: Vec<PromptImage>,
    timeout: Duration,
    on_event: F,
    on_tick: T,
) -> Result<SessionRunState, String>
where
    F: FnMut(&str, &Value, &mut SessionRunState) -> LoopControl,
    T: FnMut(&SessionRunState) -> Option<LoopControl>,
{
    let runtime = shared_runtime(data_dir).await?;
    let session_id = spec.session_id.clone();
    run_prompt_turn(
        &runtime,
        &session_id,
        Some(spec),
        invocation_id,
        prompt,
        images,
        timeout,
        None,
        false,
        on_event,
        on_tick,
        |_| Vec::new(),
    )
    .await
}
