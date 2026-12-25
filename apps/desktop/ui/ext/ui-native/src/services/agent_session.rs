use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use forge_protocol::runtime::{ModelRef, PromptImage, SessionCreateParams, SessionPersistence};
use serde_json::Value;

use crate::ui_live::TokenUsage;
use crate::{accumulate_usage, event_field, shared_runtime};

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

/// Everything needed to create one Pi SDK session, independent of chat/mission role.
pub(crate) struct SessionSpec {
    pub session_id: String,
    pub workspace_id: String,
    pub cwd: String,
    pub system_prompt: String,
    pub model: Option<ModelRef>,
    pub thinking_level: Option<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub persistence: Option<SessionPersistence>,
}

impl SessionSpec {
    pub(crate) fn into_params(self) -> SessionCreateParams {
        SessionCreateParams {
            session_id: self.session_id,
            workspace_id: self.workspace_id,
            cwd: self.cwd,
            system_prompt: self.system_prompt,
            model: self.model,
            thinking_level: self.thinking_level,
            skills: self.skills,
            tools: self.tools,
            persistence: self.persistence,
        }
    }
}

#[derive(Debug)]
pub(crate) enum LoopControl {
    Continue,
    Break,
    Fail(String),
}

pub(crate) struct SessionRunState {
    pub text: String,
    pub usage: TokenUsage,
    pub failure: Option<String>,
}

impl SessionRunState {
    fn new() -> Self {
        Self { text: String::new(), usage: TokenUsage::default(), failure: None }
    }
}

/// Runs one prompt on the shared Pi runtime and pumps its event stream.
///
/// Shared by Mission planner/worker and one-shot model prompts. `on_event` sees
/// every session event before the default handling (text/usage/completion), and
/// `on_tick` runs periodically to observe cancellation/timeout conditions.
pub(crate) async fn run_prompt_session<F, T>(
    data_dir: &Path,
    spec: SessionSpec,
    invocation_id: &str,
    prompt: &str,
    images: Vec<PromptImage>,
    timeout: Duration,
    mut on_event: F,
    mut on_tick: T,
) -> Result<SessionRunState, String>
where
    F: FnMut(&str, &Value, &mut SessionRunState) -> LoopControl,
    T: FnMut(&SessionRunState) -> Option<LoopControl>,
{
    run_prompt_session_with_steer(
        data_dir, spec, invocation_id, prompt, images, timeout, on_event, on_tick, |_| Vec::new(),
    )
    .await
}

pub(crate) async fn run_prompt_session_with_steer<F, T, S>(
    data_dir: &Path,
    spec: SessionSpec,
    invocation_id: &str,
    prompt: &str,
    images: Vec<PromptImage>,
    timeout: Duration,
    on_event: F,
    on_tick: T,
    poll_steer: S,
) -> Result<SessionRunState, String>
where
    F: FnMut(&str, &Value, &mut SessionRunState) -> LoopControl,
    T: FnMut(&SessionRunState) -> Option<LoopControl>,
    S: FnMut(&SessionRunState) -> Vec<String>,
{
    let session_id = spec.session_id.clone();
    run_prompt_turn(
        data_dir,
        &session_id,
        Some(spec),
        invocation_id,
        prompt,
        images,
        timeout,
        false,
        on_event,
        on_tick,
        poll_steer,
    )
    .await
}

/// Runs one prompt turn on either a brand-new Pi session (`create_spec = Some(...)`) or an
/// already-open warm Pi session (`create_spec = None`), preserving KV cache across verification
/// retries. When `keep_open_on_success` is true, the caller owns closing the session via
/// `close_runtime_session` on success; errors/aborts still close it automatically.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_prompt_turn<F, T, S>(
    data_dir: &Path,
    session_id: &str,
    create_spec: Option<SessionSpec>,
    invocation_id: &str,
    prompt: &str,
    images: Vec<PromptImage>,
    timeout: Duration,
    keep_open_on_success: bool,
    mut on_event: F,
    mut on_tick: T,
    mut poll_steer: S,
) -> Result<SessionRunState, String>
where
    F: FnMut(&str, &Value, &mut SessionRunState) -> LoopControl,
    T: FnMut(&SessionRunState) -> Option<LoopControl>,
    S: FnMut(&SessionRunState) -> Vec<String>,
{
    let runtime = shared_runtime(data_dir).await?;
    if let Some(spec) = create_spec {
        if let Err(err) = runtime.create_session(spec.into_params()).await {
            return Err(err.to_string());
        }
    }
    let mut rx = runtime.subscribe();
    let started = Instant::now();
    let mut state = SessionRunState::new();
    let mut last_tick = Instant::now();
    let mut result: Result<(), String> = Ok(());
    match runtime
        .prompt_with_images(session_id, invocation_id, prompt, images)
        .await
    {
        Ok(accepted) if accepted.accepted => {
            loop {
                if started.elapsed() > timeout {
                    result = Err(format!("session timed out after {}s", timeout.as_secs()));
                    break;
                }
                if last_tick.elapsed() >= Duration::from_millis(800) {
                    last_tick = Instant::now();
                    for message in poll_steer(&state) {
                        if let Err(err) = runtime.steer(session_id, &message).await {
                            eprintln!("[forge] session.steer failed for {session_id}: {err}");
                        }
                    }
                    if let Some(control) = on_tick(&state) {
                        match control {
                            LoopControl::Continue => {}
                            LoopControl::Break => break,
                            LoopControl::Fail(err) => {
                                result = Err(err);
                                break;
                            }
                        }
                    }
                }
                let event = match tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
                    Err(_) => continue,
                    Ok(Ok(e)) => e,
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                        result = Err("runtime event stream closed".into());
                        break;
                    }
                };
                let params = &event.params;
                if event_field(params, "sessionId") != session_id || event_field(params, "invocationId") != invocation_id {
                    continue;
                }
                match on_event(event.method.as_str(), params, &mut state) {
                    LoopControl::Continue => {}
                    LoopControl::Break => break,
                    LoopControl::Fail(err) => {
                        result = Err(err);
                        break;
                    }
                }
                match event.method.as_str() {
                    "agent.textDelta" => state.text.push_str(event_field(params, "text")),
                    "agent.usage" => accumulate_usage(&mut state.usage, params),
                    "agent.completed" => break,
                    "agent.aborted" => {
                        state.failure = Some("agent aborted".into());
                        break;
                    }
                    "agent.failed" => {
                        let err = event_field(params, "error");
                        state.failure = Some(if err.is_empty() { "agent failed".into() } else { err.to_string() });
                        break;
                    }
                    _ => {}
                }
            }
        }
        Ok(_) => {
            result = Err("runtime rejected prompt".into());
        }
        Err(err) => {
            result = Err(err.to_string());
        }
    }
    let failed = result.is_err() || state.failure.is_some();
    if failed {
        let _ = runtime.abort(session_id).await;
    }
    if failed || !keep_open_on_success {
        if let Err(err) = runtime.close_session(session_id).await {
            let health = if runtime.health().await.is_ok() {
                "healthy"
            } else {
                "unhealthy"
            };
            let message = format!("failed to close session {session_id}: {err} (runtime={health})");
            eprintln!("[forge] {message}");
            if result.is_ok() {
                result = Err(message);
            }
        }
    }
    if let Some(err) = state.failure {
        return Err(err);
    }
    result?;
    Ok(state)
}

pub(crate) async fn close_runtime_session(data_dir: &Path, session_id: &str) {
    if let Ok(runtime) = shared_runtime(data_dir).await {
        let _ = runtime.close_session(session_id).await;
    }
}
