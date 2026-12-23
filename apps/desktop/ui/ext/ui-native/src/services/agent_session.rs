use std::path::Path;
use std::time::{Duration, Instant};

use forge_protocol::runtime::{ModelRef, PromptImage, SessionCreateParams, SessionPersistence};
use serde_json::Value;

use crate::ui_live::TokenUsage;
use crate::{accumulate_usage, event_field, shared_runtime};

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
    let runtime = shared_runtime(data_dir).await?;
    let session_id = spec.session_id.clone();
    runtime.create_session(spec.into_params()).await.map_err(|e| e.to_string())?;
    let mut rx = runtime.subscribe();
    let accepted = runtime
        .prompt_with_images(&session_id, invocation_id, prompt, images)
        .await
        .map_err(|e| e.to_string())?;
    if !accepted.accepted {
        let _ = runtime.close_session(&session_id).await;
        return Err("runtime rejected prompt".into());
    }
    let started = Instant::now();
    let mut state = SessionRunState::new();
    let mut last_tick = Instant::now();
    let mut result: Result<(), String> = Ok(());
    loop {
        if started.elapsed() > timeout {
            let _ = runtime.abort(&session_id).await;
            result = Err(format!("session timed out after {}s", timeout.as_secs()));
            break;
        }
        if last_tick.elapsed() >= Duration::from_millis(800) {
            last_tick = Instant::now();
            if let Some(control) = on_tick(&state) {
                match control {
                    LoopControl::Continue => {}
                    LoopControl::Break => break,
                    LoopControl::Fail(err) => {
                        let _ = runtime.abort(&session_id).await;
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
                let _ = runtime.abort(&session_id).await;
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
    let _ = runtime.close_session(&session_id).await;
    if let Some(err) = state.failure {
        return Err(err);
    }
    result?;
    Ok(state)
}
