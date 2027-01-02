//! Mission model failover, first-event timeout and usage span recording.

use std::sync::Arc;
use std::time::Duration;

use forge_domain::ObservabilityStore;
use forge_protocol::runtime::{ModelRef, PromptImage};
pub use forge_runtime::session::{LoopControl, SessionRunState, SessionSpec, TokenUsage};
use forge_runtime::PiRuntime;
use serde_json::Value;

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

pub fn record_usage_span(
    storage: &dyn ObservabilityStore,
    run_id: &str,
    task_id: Option<&str>,
    params: &Value,
) {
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

/// Mission retries stalls on another provider, so silence has its own deadline.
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
    on_event: F,
    on_tick: T,
    poll_steer: S,
) -> Result<SessionRunState, String>
where
    F: FnMut(&str, &Value, &mut SessionRunState) -> LoopControl,
    T: FnMut(&SessionRunState) -> Option<LoopControl>,
    S: FnMut(&SessionRunState) -> Vec<String>,
{
    forge_runtime::session::run_prompt_turn(
        &runtime,
        session_id,
        create_spec,
        invocation_id,
        prompt,
        images,
        timeout,
        Some(Duration::from_secs(45).min(timeout)),
        keep_open_on_success,
        on_event,
        on_tick,
        poll_steer,
    )
    .await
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
