//! LLM evolution planner: turns opportunity draft inputs into structured
//! proposal drafts using a single tool-less model session.

use crate::model_once;
use crate::host_runtime::tokio_rt;
use crate::ui_settings::{load_ui_settings, valid_thinking_level};
use serde_json::Value;
use std::path::Path;

use forge_domain::{ProposalDraft, ProposalDraftInput};
use std::collections::HashSet;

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
    let payload = serde_json::to_string(inputs).map_err(|e| e.to_string())?;
    let text = model_once::prompt_model_once(
        data_dir,
        PLANNER_SYSTEM_PROMPT,
        &format!("Opportunity groups to draft proposals for:\n{payload}"),
        model,
        thinking_level,
        120,
    )
    .await?;
    Ok(parse_drafts(&text, inputs))
}

#[cfg(test)]
#[path = "evolution_ai_tests.rs"]
mod tests;
