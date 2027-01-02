use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::Duration;

use forge_protocol::runtime::PromptImage;
pub(crate) use forge_runtime::session::{LoopControl, SessionSpec};
use forge_runtime::session::{SessionRunState, run_prompt_turn};
use serde_json::Value;

use crate::host_runtime::shared_runtime;

/// Prompts and manual compaction share Pi's persisted session across desktop instances.
/// Keep the lock outside the session directory so it cannot look like saved history.
pub(crate) fn acquire_session_lease(data_dir: &Path, thread_id: &str) -> Result<File, String> {
    if !crate::tasks::is_safe_id(thread_id) {
        return Err("invalid threadId".into());
    }
    let dir = data_dir.join("session-locks");
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{thread_id}.lock")))
        .map_err(|err| err.to_string())?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err("会话正在执行中，请等待完成后再操作".into()),
        Err(TryLockError::Error(err)) => Err(err.to_string()),
    }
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

#[cfg(test)]
#[test]
fn prompt_and_compaction_exclude_each_other_until_session_closes() {
    let dir = std::env::temp_dir().join(format!("forge-session-lock-{}", crate::now_ms()));
    let first = acquire_session_lease(&dir, "thread").unwrap();
    assert!(acquire_session_lease(&dir, "thread").is_err());
    assert!(acquire_session_lease(&dir, "other").is_ok());
    drop(first);
    // A child forked by a concurrent test holds the lock until it execs.
    while acquire_session_lease(&dir, "thread").is_err() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
