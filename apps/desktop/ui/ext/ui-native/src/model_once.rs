//! One-shot, tool-less model prompt shared by desktop planners/curators.

use crate::now_ms;
use crate::host_runtime::tokio_rt;
use crate::ui_settings::{load_models, load_ui_settings, valid_thinking_level};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let spec = crate::services::agent_session::SessionSpec {
        session_id: format!("session-once-{}-{}", now_ms(), seq),
        workspace_id: "workspace-local".into(),
        cwd: data_dir.to_string_lossy().into_owned(),
        system_prompt: system_prompt.into(),
        model: model.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
        thinking_level: Some(thinking_level),
        skills: vec![],
        tools: vec![],
        custom_tools: vec![],
        persistence: None,
    };
    let invocation_id = format!("invocation-once-{}-{}", now_ms(), seq);
    let run = crate::services::agent_session::run_prompt_session(
        data_dir,
        spec,
        &invocation_id,
        user_prompt,
        Vec::new(),
        Duration::from_secs(timeout_secs),
        |_, _, _| crate::services::agent_session::LoopControl::Continue,
        |_| None,
    )
    .await?;
    Ok(run.text)
}

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Resolves the model for a one-shot desktop action (Git AI, evolution insights):
/// explicit `model`/`modelRef` (`provider::id` or `{provider, id}`), then the
/// remembered `ui-settings.json` model, then the first configured model.
pub(crate) fn resolve_action_model(data_dir: &Path, params: &Value) -> Option<(String, String)> {
    if let Some(obj) = params.get("model").filter(|v| v.is_object()) {
        let provider = obj
            .get("provider")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let (Some(provider), Some(id)) = (provider, id) {
            return Some((provider.to_string(), id.to_string()));
        }
    }
    let raw = str_param(params, "model")
        .or_else(|| str_param(params, "modelRef"))
        .filter(|s| *s != "auto")
        .map(str::to_string)
        .or_else(|| {
            load_ui_settings(data_dir)
                .model
                .filter(|m| !m.is_empty() && m != "auto")
        });
    if let Some(raw) = raw {
        if let Some((provider, id)) = raw.split_once("::") {
            let provider = provider.trim();
            let id = id.trim();
            if !provider.is_empty() && !id.is_empty() {
                return Some((provider.to_string(), id.to_string()));
            }
        }
    }
    let (models, _) = load_models(data_dir);
    models.first().map(|m| (m.provider.clone(), m.id.clone()))
}

/// Thinking level for a one-shot action: explicit `thinkingLevel`, then the
/// remembered setting, then `default`.
pub(crate) fn resolve_action_thinking(data_dir: &Path, params: &Value, default: &str) -> String {
    str_param(params, "thinkingLevel")
        .filter(|v| valid_thinking_level(v))
        .map(str::to_string)
        .or_else(|| {
            load_ui_settings(data_dir)
                .thinking_level
                .filter(|v| valid_thinking_level(v))
        })
        .unwrap_or_else(|| default.to_string())
}

/// Runs a one-shot tool-less prompt from a blocking route handler by spawning
/// it on the shared tokio runtime and waiting for the reply.
pub(crate) fn prompt_once_blocking(
    data_dir: &Path,
    system_prompt: &str,
    user_prompt: &str,
    model: Option<(String, String)>,
    thinking_level: String,
    timeout_secs: u64,
) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let data_dir = data_dir.to_path_buf();
    let system_prompt = system_prompt.to_string();
    let user_prompt = user_prompt.to_string();
    tokio_rt().spawn(async move {
        let result = prompt_model_once(
            &data_dir,
            &system_prompt,
            &user_prompt,
            model,
            thinking_level,
            timeout_secs,
        )
        .await;
        let _ = tx.send(result);
    });
    rx.recv().map_err(|e| format!("模型任务中断: {e}"))?
}
