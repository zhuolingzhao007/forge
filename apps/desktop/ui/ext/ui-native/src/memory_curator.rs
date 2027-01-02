//! Offline memory curator: asks a model to merge/rewrite active experiences
//! into a concise, sectioned playbook. The result becomes a playbook proposal
//! (approval still happens in the Evolution Center).

use crate::{model_once, truncate_chars};
use crate::host_runtime::tokio_rt;
use crate::ui_settings::{load_ui_settings, valid_thinking_level};
use serde_json::{Value, json};
use std::path::Path;
use forge_domain::{Experience, KnowledgeItem, PlaybookRevision};

const CURATOR_SYSTEM_PROMPT: &str = r#"You maintain a compact engineering playbook for a coding-agent project. Given the active experiences, project knowledge and the current playbook, merge duplicates, rewrite vague or long rules into short imperative Chinese instructions (one sentence each), keep every distinct constraint, and group them under Markdown sections (## heading + "- " bullets). Return ONLY a JSON object: {"title": "<short title>", "content": "<markdown>"} with no prose or code fences. Do not invent rules that the inputs do not support; content must stay under 6000 characters."#;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CuratedPlaybook {
    pub title: String,
    pub content: String,
}

fn extract_json_object(text: &str) -> Option<String> {
    let mut trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        trimmed = rest;
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        trimmed = rest;
    }
    let trimmed = trimmed.trim_end_matches("```").trim();
    if trimmed.starts_with('{') {
        return Some(trimmed.to_string());
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(trimmed[start..=end].to_string())
}

pub(crate) fn parse_curated_playbook(text: &str) -> Result<CuratedPlaybook, String> {
    let json_text = extract_json_object(text).ok_or("model returned no JSON object")?;
    let value: Value = serde_json::from_str(&json_text).map_err(|e| format!("invalid JSON: {e}"))?;
    let title = value.get("title").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    let content = value.get("content").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    if title.is_empty() {
        return Err("curated playbook title is empty".into());
    }
    if content.is_empty() {
        return Err("curated playbook content is empty".into());
    }
    if content.chars().count() > 6000 {
        return Err("curated playbook content exceeds 6000 characters".into());
    }
    Ok(CuratedPlaybook {
        title: truncate_chars(title, 120),
        content: content.to_string(),
    })
}

fn thinking_level_for(data_dir: &Path) -> String {
    let settings = load_ui_settings(data_dir);
    settings
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn curate_with_model(
    data_dir: &Path,
    project_id: &str,
    experiences: &[Experience],
    knowledge: &[KnowledgeItem],
    current: Option<&PlaybookRevision>,
    model: Option<(String, String)>,
    thinking_level: Option<String>,
) -> Result<CuratedPlaybook, String> {
    let payload = json!({
        "project_id": project_id,
        "current_playbook": current.map(|revision| revision.content.clone()),
        "experiences": experiences.iter().map(|exp| json!({
            "id": exp.id,
            "title": exp.title,
            "rule": exp.rule,
            "confidence": exp.confidence,
            "occurrences": exp.occurrences,
            "policy": exp.policy,
        })).collect::<Vec<_>>(),
        "knowledge": knowledge.iter().map(|item| json!({
            "kind": item.kind,
            "title": item.title,
            "content": item.content,
        })).collect::<Vec<_>>(),
    });
    let thinking = thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| thinking_level_for(data_dir));
    let message = format!("Inputs:\n{}", serde_json::to_string(&payload).map_err(|e| e.to_string())?);
    let (tx, rx) = std::sync::mpsc::channel::<Result<CuratedPlaybook, String>>();
    let data_dir_c = data_dir.to_path_buf();
    tokio_rt().spawn(async move {
        let result = async {
            let text = model_once::prompt_model_once(
                &data_dir_c,
                CURATOR_SYSTEM_PROMPT,
                &message,
                model,
                thinking,
                120,
            )
            .await?;
            parse_curated_playbook(&text)
        }
        .await;
        let _ = tx.send(result);
    });
    rx.recv().map_err(|e| e.to_string())?
}

#[cfg(test)]
#[path = "memory_curator_tests.rs"]
mod tests;
