use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::RunnerHooks;

struct WarmTaskSession {
    session_id: String,
    workspace: PathBuf,
    model_key: String,
    parked_at: Instant,
}

static WARM_TASK_SESSIONS: LazyLock<Mutex<HashMap<(String, String), WarmTaskSession>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn pop_warm_session(
    mission_id: &str,
    task_id: &str,
    workspace: &Path,
    model_key: &str,
) -> Option<String> {
    let mut map = WARM_TASK_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let key = (mission_id.to_string(), task_id.to_string());
    let entry = map.remove(&key)?;
    if entry.workspace == workspace
        && entry.model_key == model_key
        && entry.parked_at.elapsed() < Duration::from_secs(240)
    {
        Some(entry.session_id)
    } else {
        None
    }
}

pub(super) fn park_warm_session(
    mission_id: &str,
    task_id: &str,
    session_id: String,
    workspace: PathBuf,
    model_key: String,
) -> Option<String> {
    let mut map = WARM_TASK_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let old = map.insert(
        (mission_id.to_string(), task_id.to_string()),
        WarmTaskSession {
            session_id,
            workspace,
            model_key,
            parked_at: Instant::now(),
        },
    );
    old.map(|o| o.session_id)
}

pub fn evict_warm_sessions_for_mission(
    hooks: Arc<dyn RunnerHooks>,
    data_dir: PathBuf,
    mission_id: &str,
) {
    let stale: Vec<String> = {
        let mut map = WARM_TASK_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<(String, String)> = map
            .keys()
            .filter(|(mid, _)| mid == mission_id)
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|k| map.remove(&k).map(|v| v.session_id))
            .collect()
    };
    if stale.is_empty() {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            let router = hooks.tool_router();
            let rt = hooks.runtime(&data_dir).await.ok();
            for sid in stale {
                router.unregister(&sid);
                if let Some(runtime) = &rt {
                    let _ = runtime.close_session(&sid).await;
                }
            }
        });
    }
}
