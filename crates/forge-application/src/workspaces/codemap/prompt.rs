//! Prompt evidence and JSON response parsing for explicit AI module responsibility summaries.

use std::collections::HashSet;

use forge_protocol::graph::{CodeMapNodeKind, CodeMapResponse, CodeMapSummaryItem};

use super::prompt_limits::MAX_AI_SUMMARY_NODES;

pub fn build_summary_prompt(map: &CodeMapResponse) -> String {
    let mut lines = vec![
        "Project module map snapshot. Write one concise Chinese responsibility sentence (<=36 chars) per module_id, based only on the given evidence."
            .to_string(),
        "Output a JSON array ONLY, no markdown fences, shape: [{\"module_id\":\"...\",\"summary\":\"...\"}]."
            .to_string(),
    ];
    let mut count = 0usize;
    for node in &map.nodes {
        if node.kind == CodeMapNodeKind::File || count >= MAX_AI_SUMMARY_NODES {
            continue;
        }
        count += 1;
        let offline = node.summary.as_deref().unwrap_or("");
        let tops = node
            .top_files
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let mut line = format!(
            "- module_id={} | label={} | path={}",
            node.id, node.label, node.path
        );
        if !offline.is_empty() {
            line.push_str(&format!(" | offline_hint={offline}"));
        }
        if !tops.is_empty() {
            line.push_str(&format!(" | key_files={tops}"));
        }
        lines.push(line);
    }
    lines.join("\n")
}

pub fn parse_summary_items(
    raw: &str,
    allowed_ids: &HashSet<String>,
) -> Result<Vec<CodeMapSummaryItem>, String> {
    let start = raw.find('[').ok_or("模型未返回有效的模块摘要 JSON")?;
    let end = raw.rfind(']').ok_or("模型未返回有效的模块摘要 JSON")?;
    if end <= start {
        return Err("模型未返回有效的模块摘要 JSON".into());
    }
    let items: Vec<CodeMapSummaryItem> = serde_json::from_str(&raw[start..=end])
        .map_err(|e| format!("模块摘要 JSON 解析失败: {e}"))?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let summary = item.summary.trim();
        if summary.is_empty() || !allowed_ids.contains(&item.module_id) {
            continue;
        }
        if !seen.insert(item.module_id.clone()) {
            continue;
        }
        out.push(CodeMapSummaryItem {
            module_id: item.module_id,
            summary: summary.chars().take(160).collect(),
        });
    }
    Ok(out)
}
