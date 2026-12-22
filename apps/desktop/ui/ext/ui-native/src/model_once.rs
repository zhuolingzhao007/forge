//! One-shot, tool-less model prompt shared by desktop planners/curators.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Run a single prompt through the shared Pi runtime with no tools and return
/// the concatenated assistant text. Used for evolution drafting and the memory
/// curator, where a structured JSON reply is expected.
pub(crate) async fn prompt_model_once(
    data_dir: &Path,
    system_prompt: &str,
    user_prompt: &str,
    model: Option<(String, String)>,
    thinking_level: String,
    timeout_secs: u64,
) -> Result<String, String> {
    let runtime = shared_runtime(data_dir).await?;
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let session_id = format!("session-once-{}-{}", now_ms(), seq);
    let invocation_id = format!("invocation-once-{}-{}", now_ms(), seq);
    runtime
        .create_session(forge_protocol::runtime::SessionCreateParams {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: data_dir.to_string_lossy().into_owned(),
            system_prompt: system_prompt.into(),
            model: model.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
            thinking_level: Some(thinking_level),
            skills: vec![],
            tools: vec![],
            persistence: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    let mut events = runtime.subscribe();
    let accepted = runtime
        .prompt_with_images(&session_id, &invocation_id, user_prompt, Vec::new())
        .await
        .map_err(|e| e.to_string())?;
    if !accepted.accepted {
        let _ = runtime.close_session(&session_id).await;
        return Err("runtime rejected prompt".into());
    }
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut text = String::new();
    let outcome: Result<(), String> = loop {
        if Instant::now() >= deadline {
            break Err(format!("model prompt timed out after {timeout_secs}s"));
        }
        let event = match tokio::time::timeout(Duration::from_millis(250), events.recv()).await {
            Err(_) => continue,
            Ok(Ok(event)) => event,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                break Err("runtime event stream closed".into())
            }
        };
        let params = &event.params;
        if event_field(params, "sessionId") != session_id
            || event_field(params, "invocationId") != invocation_id
        {
            continue;
        }
        match event.method.as_str() {
            "agent.textDelta" => text.push_str(event_field(params, "text")),
            "agent.completed" => break Ok(()),
            "agent.failed" => {
                let err = event_field(params, "error");
                break Err(format!(
                    "model failed: {}",
                    if err.is_empty() { "model error" } else { err }
                ));
            }
            "agent.aborted" => break Err("model prompt aborted".into()),
            _ => {}
        }
    };
    let _ = runtime.close_session(&session_id).await;
    outcome?;
    Ok(text)
}
