//! LLM evolution planner: turns opportunity draft inputs into structured
//! proposal drafts using a single tool-less model session.

use super::*;

use forge_domain::{ProposalDraft, ProposalDraftInput};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const PLANNER_SYSTEM_PROMPT: &str = r#"You are Forge's evolution planner. You receive aggregated execution observations (waste signals) from a local coding agent. Draft concrete, reviewable improvement proposals and return ONLY a JSON array (no prose, no code fences). Each element must be an object:
{
  "observation_kind": "<must exactly match one of the input observation_kind values>",
  "target_kind": "knowledge" | "skill" | "agent" | "team" | "context_policy",
  "title": "<short Chinese title, <= 60 chars>",
  "rule": "<concrete actionable Chinese instruction, one paragraph>",
  "hypothesis": "<why this helps, cite the occurrence counts>",
  "skill_id": "<optional skill id: a-z0-9_-; only for skill>",
  "content": "<optional SKILL.md content; only for skill>",
  "mutation": <optional object; agent: {"kind":"set_instructions","instructions":"..."} or {"kind":"set_context_policy","max_initial_tokens":N} or {"kind":"enable_skill","skill":"..."}; team: {"kind":"set_max_concurrency","max_active_agents":N} or {"kind":"set_coordination","mode":"..."}>,
  "config": <optional object; context_policy: {"max_total_tokens": number between 3000 and 6000}>,
  "risk": "low" | "medium" | "high"
}
Rules:
- Exactly one draft per input observation_kind; never invent new kinds.
- Prefer "knowledge" for repeated commands/diagnostics, "context_policy" for repeated file reads / excessive context / excessive model requests, "skill" for repeated successful strategies or user corrections, "agent" only when an instruction or skill change clearly fits (target_id omitted means builtin:general).
- Keep rules specific and testable instead of generic advice. Never propose widening tool permissions or bypassing approvals."#;

fn extract_json_array(text: &str) -> Option<String> {
    let mut trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        trimmed = rest;
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        trimmed = rest;
    }
    let trimmed = trimmed.trim_end_matches("```").trim();
    if trimmed.starts_with('[') {
        return Some(trimmed.to_string());
    }
    let start = trimmed.find('[')?;
    let end = trimmed.rfind(']')?;
    if end <= start {
        return None;
    }
    Some(trimmed[start..=end].to_string())
}

pub(crate) fn parse_drafts(text: &str, inputs: &[ProposalDraftInput]) -> Vec<ProposalDraft> {
    let Some(json_text) = extract_json_array(text) else {
        return Vec::new();
    };
    let parsed: Vec<ProposalDraft> = serde_json::from_str::<Vec<ProposalDraft>>(&json_text)
        .or_else(|_| {
            serde_json::from_str::<Value>(&json_text).and_then(|value| {
                let arr = value
                    .get("drafts")
                    .or_else(|| value.get("proposals"))
                    .cloned()
                    .ok_or_else(|| serde_json::Error::io(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "missing drafts array",
                    )))?;
                serde_json::from_value::<Vec<ProposalDraft>>(arr)
            })
        })
        .unwrap_or_default();
    let allowed: HashSet<&str> = inputs.iter().map(|i| i.observation_kind.as_str()).collect();
    let mut seen = HashSet::new();
    parsed
        .into_iter()
        .filter(|d| allowed.contains(d.observation_kind.trim()))
        .filter(|d| seen.insert(d.observation_kind.trim().to_string()))
        .map(|mut d| {
            d.observation_kind = d.observation_kind.trim().to_string();
            d.generated_by = Some("llm".into());
            d
        })
        .collect()
}

fn thinking_level_for(data_dir: &Path) -> String {
    let settings = load_ui_settings(data_dir);
    settings
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into())
}

/// Run one model session to draft proposals for `inputs`. Blocking; called
/// from the sync `ForgeApi` route handler. Returns `Ok(Vec::new())` when the
/// model returned no parseable drafts so the caller can fall back to rules.
pub(crate) fn draft_proposals_with_model(
    data_dir: &Path,
    inputs: &[ProposalDraftInput],
    model: Option<(String, String)>,
    thinking_level: Option<String>,
) -> Result<Vec<ProposalDraft>, String> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    let data_dir_c = data_dir.to_path_buf();
    let inputs_c = inputs.to_vec();
    let thinking_level = thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| thinking_level_for(&data_dir_c));
    let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<ProposalDraft>, String>>();
    tokio_rt().spawn(async move {
        let result = draft_worker(&data_dir_c, &inputs_c, model, thinking_level).await;
        let _ = tx.send(result);
    });
    rx.recv().map_err(|e| e.to_string())?
}

async fn draft_worker(
    data_dir: &Path,
    inputs: &[ProposalDraftInput],
    model: Option<(String, String)>,
    thinking_level: String,
) -> Result<Vec<ProposalDraft>, String> {
    let runtime = shared_runtime(data_dir).await?;
    let session_id = format!("session-evo-{}", now_ms());
    let invocation_id = format!("invocation-evo-{}", now_ms());
    let payload = serde_json::to_string(inputs).map_err(|e| e.to_string())?;
    let created = runtime
        .create_session(forge_protocol::runtime::SessionCreateParams {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: data_dir.to_string_lossy().into_owned(),
            system_prompt: PLANNER_SYSTEM_PROMPT.into(),
            model: model.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
            thinking_level: Some(thinking_level),
            skills: vec![],
            tools: vec![],
            persistence: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    let _ = created;
    let mut events = runtime.subscribe();
    let accepted = runtime
        .prompt_with_images(
            &session_id,
            &invocation_id,
            &format!("Opportunity groups to draft proposals for:\n{payload}"),
            Vec::new(),
        )
        .await
        .map_err(|e| e.to_string())?;
    if !accepted.accepted {
        let _ = runtime.close_session(&session_id).await;
        return Err("runtime rejected evolution planner prompt".into());
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut text = String::new();
    let outcome: Result<(), String> = loop {
        if Instant::now() >= deadline {
            break Err("evolution planner timed out after 120s".into());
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
                    "evolution planner model failed: {}",
                    if err.is_empty() { "model error" } else { err }
                ));
            }
            "agent.aborted" => break Err("evolution planner aborted".into()),
            _ => {}
        }
    };
    let _ = runtime.close_session(&session_id).await;
    outcome?;
    Ok(parse_drafts(&text, inputs))
}

#[cfg(test)]
#[path = "evolution_ai_tests.rs"]
mod tests;
