//! One-shot, tool-less model prompt shared by desktop planners/curators.

use super::*;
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
