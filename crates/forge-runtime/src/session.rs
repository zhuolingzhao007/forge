//! Pi session creation, event delivery and cleanup shared by desktop and Mission.

use std::time::{Duration, Instant};

use forge_protocol::runtime::{
    CustomToolSchema, ModelRef, PromptImage, SessionCreateParams, SessionPersistence,
};
use serde_json::Value;

use crate::PiRuntime;

#[derive(Clone)]
pub struct SessionSpec {
    pub session_id: String,
    pub workspace_id: String,
    pub cwd: String,
    pub system_prompt: String,
    pub model: Option<ModelRef>,
    pub thinking_level: Option<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub custom_tools: Vec<CustomToolSchema>,
    pub persistence: Option<SessionPersistence>,
}

impl SessionSpec {
    pub fn into_params(self) -> SessionCreateParams {
        SessionCreateParams {
            session_id: self.session_id,
            workspace_id: self.workspace_id,
            cwd: self.cwd,
            system_prompt: self.system_prompt,
            model: self.model,
            thinking_level: self.thinking_level,
            skills: self.skills,
            tools: self.tools,
            custom_tools: self.custom_tools,
            persistence: self.persistence,
        }
    }
}

#[derive(Debug)]
pub enum LoopControl {
    Continue,
    Break,
    Fail(String),
}

#[derive(Debug, Default)]
pub struct SessionRunState {
    pub text: String,
    pub usage: TokenUsage,
    pub failure: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total: u64,
    pub cost_usd: f64,
}

impl TokenUsage {
    pub fn total_tokens(&self) -> u64 {
        if self.total > 0 {
            self.total
        } else {
            self.input + self.output + self.cache_read + self.cache_write
        }
    }

    pub fn accumulate(&mut self, params: &Value) {
        let obj = params.get("usage").unwrap_or(params);
        let count = |key: &str| {
            let value = &obj[key];
            value
                .as_u64()
                .or_else(|| value.as_f64().map(|n| n.max(0.0) as u64))
                .unwrap_or(0)
        };
        let input = count("input");
        let output = count("output");
        let cache_read = count("cacheRead");
        let cache_write = count("cacheWrite");
        let total = count("totalTokens");
        let cost = obj
            .get("cost")
            .map(|c| {
                c.get("total")
                    .and_then(|t| t.as_f64())
                    .unwrap_or_else(|| c.as_f64().unwrap_or(0.0))
            })
            .or_else(|| obj.get("costUsd").and_then(|v| v.as_f64()))
            .unwrap_or(0.0);
        self.input += input;
        self.output += output;
        self.cache_read += cache_read;
        self.cache_write += cache_write;
        self.total += if total > 0 {
            total
        } else {
            input + output + cache_read + cache_write
        };
        self.cost_usd += cost;
    }
}

/// Pass no create spec to reuse a warm session. The callback sees each matching event
/// before text, usage and terminal state are applied. A failed turn always closes the session.
#[allow(clippy::too_many_arguments)]
pub async fn run_prompt_turn<F, T, S>(
    runtime: &PiRuntime,
    session_id: &str,
    create_spec: Option<SessionSpec>,
    invocation_id: &str,
    prompt: &str,
    images: Vec<PromptImage>,
    timeout: Duration,
    mut first_event_timeout: Option<Duration>,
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
    if let Some(spec) = create_spec {
        runtime
            .create_session(spec.into_params())
            .await
            .map_err(|err| err.to_string())?;
    }
    let mut rx = runtime.subscribe_session(session_id);
    let started = Instant::now();
    let mut state = SessionRunState::default();
    let mut last_tick = started;
    let mut result = match runtime
        .prompt_with_images(session_id, invocation_id, prompt, images)
        .await
    {
        Ok(accepted) if accepted.accepted => loop {
            let elapsed = started.elapsed();
            if elapsed > timeout {
                break Err(format!("session timed out after {}s", timeout.as_secs()));
            }
            if let Some(limit) = first_event_timeout.filter(|limit| elapsed > *limit) {
                break Err(format!(
                    "first token timeout ({}s without response)",
                    limit.as_secs()
                ));
            }
            if last_tick.elapsed() >= Duration::from_millis(800) {
                last_tick = Instant::now();
                for message in poll_steer(&state) {
                    if let Err(err) = runtime.steer(session_id, &message).await {
                        eprintln!("[forge] session.steer failed for {session_id}: {err}");
                    }
                }
                match on_tick(&state) {
                    Some(LoopControl::Break) => break Ok(()),
                    Some(LoopControl::Fail(err)) => break Err(err),
                    _ => {}
                }
            }
            let event = match tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
                Err(_) => continue,
                Ok(Some(event)) => event,
                Ok(None) => break Err("runtime event stream closed".into()),
            };
            let params = &event.params;
            let field = |key: &str| params.get(key).and_then(Value::as_str).unwrap_or("");
            if field("sessionId") != session_id || field("invocationId") != invocation_id {
                continue;
            }
            first_event_timeout = None;
            match on_event(event.method.as_str(), params, &mut state) {
                LoopControl::Continue => {}
                LoopControl::Break => break Ok(()),
                LoopControl::Fail(err) => break Err(err),
            }
            match event.method.as_str() {
                "agent.textDelta" => state.text.push_str(field("text")),
                "agent.usage" => state.usage.accumulate(params),
                "agent.completed" => break Ok(()),
                "agent.aborted" => {
                    state.failure = Some("agent aborted".into());
                    break Ok(());
                }
                "agent.failed" => {
                    let err = field("error");
                    state.failure = Some(if err.is_empty() {
                        "agent failed".into()
                    } else {
                        err.to_string()
                    });
                    break Ok(());
                }
                _ => {}
            }
        },
        Ok(_) => Err("runtime rejected prompt".into()),
        Err(err) => Err(err.to_string()),
    };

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
