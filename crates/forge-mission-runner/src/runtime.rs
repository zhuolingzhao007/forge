//! Shared Pi runtime prompt pump, usage span recording, and warm session lifecycle.

use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_protocol::runtime::{ModelRef, PromptImage, SessionCreateParams, SessionPersistence};
use forge_runtime::PiRuntime;
use forge_store::Storage;
use serde_json::Value;

use crate::event_field;

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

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
    pub fn accumulate(&mut self, params: &Value) {
        let obj = params.get("usage").unwrap_or(params);
        let u = |k: &str| obj.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
        let input = u("input");
        let output = u("output");
        let cache_read = u("cacheRead");
        let cache_write = u("cacheWrite");
        let total = u("totalTokens");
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

pub fn record_usage_span(storage: &Storage, run_id: &str, task_id: Option<&str>, params: &Value) {
    let Some(timing) = params.get("timing").filter(|v| v.is_object()) else {
        return;
    };
    let started = timing
        .get("startedAt")
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| forge_domain::now_millis().max(0) as u64);
    let duration = timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
    forge_observability::record_model_span(
        storage,
        run_id,
        task_id,
        started,
        duration,
        timing.clone(),
    );
}

/// True when a model error is a transient provider rate-limit/outage/TTFT stall that warrants
/// failing over to a fallback model before surfacing an error to the user.
pub fn is_retryable_provider_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    [
        "429",
        "rate limit",
        "rate_limit",
        "exceeds frequency limit",
        "too many requests",
        "overloaded",
        "502",
        "503",
        "529",
        "service unavailable",
        "first token timeout",
        "out of its allowance",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// Discovers configured alternate fast models from `<data_dir>/pi/models.json` for automatic
/// failover when the primary model hits 429 or stalls. Never reads `auth.json` or API keys.
pub fn discover_fallback_models(data_dir: &std::path::Path, primary: Option<&ModelRef>) -> Vec<ModelRef> {
    let path = data_dir.join("pi/models.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(providers) = root.get("providers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut candidates: Vec<(u8, ModelRef)> = Vec::new();
    let preferred_ids = [
        "mistral/deepseek-v4-1-flash-1017",
        "workbuddy-ai/deepseek-v4.1-flash",
        "workbuddy/deepseek-v4.1-flash",
        "dia/claude-haiku-5-5",
    ];
    for (prov_name, prov_val) in providers {
        let Some(models) = prov_val.get("models").and_then(Value::as_array) else {
            continue;
        };
        for m in models {
            let Some(id) = m.get("id").and_then(Value::as_str) else {
                continue;
            };
            if let Some(p) = primary {
                if p.provider == *prov_name && p.id == id {
                    continue;
                }
            }
            if let Some(rank) = preferred_ids.iter().position(|want| *want == id) {
                candidates.push((
                    rank as u8,
                    ModelRef {
                        provider: prov_name.clone(),
                        id: id.to_string(),
                    },
                ));
            }
        }
    }
    candidates.sort_by_key(|(rank, _)| *rank);
    candidates.into_iter().map(|(_, m)| m).take(3).collect()
}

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

#[derive(Debug)]
pub struct SessionRunState {
    pub text: String,
    pub usage: TokenUsage,
    pub failure: Option<String>,
}

impl SessionRunState {
    fn new() -> Self {
        Self {
            text: String::new(),
            usage: TokenUsage::default(),
            failure: None,
        }
    }
}

/// Runs one prompt turn on a new (`create_spec = Some`) or warm (`create_spec = None`) Pi session
/// using a dedicated per-session `mpsc` event stream (zero broadcast lag drops).
#[allow(clippy::too_many_arguments)]
pub async fn run_prompt_turn<F, T, S>(
    runtime: Arc<PiRuntime>,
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
    if let Some(spec) = create_spec {
        if let Err(err) = runtime.create_session(spec.into_params()).await {
            return Err(err.to_string());
        }
    }
    let mut rx = runtime.subscribe_session(session_id);
    let started = Instant::now();
    let mut saw_first_activity = false;
    let first_token_deadline = Duration::from_secs(45).min(timeout);
    let mut state = SessionRunState::new();
    let mut last_tick = Instant::now();
    let mut result: Result<(), String> = Ok(());

    match runtime
        .prompt_with_images(session_id, invocation_id, prompt, images)
        .await
    {
        Ok(accepted) if accepted.accepted => loop {
            if started.elapsed() > timeout {
                result = Err(format!("session timed out after {}s", timeout.as_secs()));
                break;
            }
            if !saw_first_activity && started.elapsed() > first_token_deadline {
                result = Err(format!(
                    "first token timeout ({}s without response)",
                    first_token_deadline.as_secs()
                ));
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
                Ok(Some(e)) => e,
                Ok(None) => {
                    result = Err("runtime event stream closed".into());
                    break;
                }
            };
            let params = &event.params;
            if event_field(params, "sessionId") != session_id
                || event_field(params, "invocationId") != invocation_id
            {
                continue;
            }
            saw_first_activity = true;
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
                "agent.usage" => state.usage.accumulate(params),
                "agent.completed" => break,
                "agent.aborted" => {
                    state.failure = Some("agent aborted".into());
                    break;
                }
                "agent.failed" => {
                    let err = event_field(params, "error");
                    state.failure = Some(if err.is_empty() {
                        "agent failed".into()
                    } else {
                        err.to_string()
                    });
                    break;
                }
                _ => {}
            }
        },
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
            let message =
                format!("failed to close session {session_id}: {err} (runtime={health})");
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

/// Runs a prompt turn with automatic failover to `fallback_models` when the primary model fails
/// with a transient 429 / rate-limit / first-token timeout before any irreversible edits occur.
#[allow(clippy::too_many_arguments)]
pub async fn run_prompt_turn_with_failover<F, T, S, N>(
    runtime: Arc<PiRuntime>,
    session_id: &str,
    create_spec: Option<SessionSpec>,
    fallback_models: &[ModelRef],
    invocation_id: &str,
    prompt: &str,
    images: Vec<PromptImage>,
    timeout: Duration,
    keep_open_on_success: bool,
    mut on_event: F,
    mut on_tick: T,
    mut poll_steer: S,
    mut on_failover: N,
) -> Result<SessionRunState, String>
where
    F: FnMut(&str, &Value, &mut SessionRunState) -> LoopControl,
    T: FnMut(&SessionRunState) -> Option<LoopControl>,
    S: FnMut(&SessionRunState) -> Vec<String>,
    N: FnMut(&ModelRef, &str),
{
    let first = run_prompt_turn(
        runtime.clone(),
        session_id,
        create_spec.clone(),
        invocation_id,
        prompt,
        images.clone(),
        timeout,
        keep_open_on_success,
        &mut on_event,
        &mut on_tick,
        &mut poll_steer,
    )
    .await;
    let Err(mut last_err) = first else {
        return first;
    };
    let Some(base_spec) = create_spec else {
        return Err(last_err);
    };
    if !is_retryable_provider_error(&last_err) || fallback_models.is_empty() {
        return Err(last_err);
    }
    for (idx, alt) in fallback_models.iter().take(2).enumerate() {
        on_failover(alt, &last_err);
        let mut alt_spec = base_spec.clone();
        alt_spec.model = Some(alt.clone());
        let alt_inv = format!("{invocation_id}-fb{}", idx + 1);
        match run_prompt_turn(
            runtime.clone(),
            session_id,
            Some(alt_spec),
            &alt_inv,
            prompt,
            images.clone(),
            timeout,
            keep_open_on_success,
            &mut on_event,
            &mut on_tick,
            &mut poll_steer,
        )
        .await
        {
            Ok(ok) => return Ok(ok),
            Err(err) => {
                let retryable = is_retryable_provider_error(&err);
                last_err = err;
                if !retryable {
                    break;
                }
            }
        }
    }
    Err(last_err)
}
