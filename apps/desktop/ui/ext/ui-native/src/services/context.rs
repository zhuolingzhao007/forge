use std::path::Path;

use forge_context::ContextItem;
use serde_json::Value;

/// Base context items shared by chat and mission workers: project instructions
/// (root + relevant nested AGENTS.md/CLAUDE.md), @mention references and repo map.
pub(crate) fn base_context_items(
    graph: &dyn forge_codegraph::CodeGraphProvider,
    root: &Path,
    prompt: &str,
    brief: &str,
    priority: u32,
) -> Vec<ContextItem> {
    let mut items: Vec<ContextItem> =
        crate::handlers::project_instruction_items_for(root, prompt, priority);
    if let Some(item) =
        crate::mentions::mention_items(graph, root, prompt, priority.saturating_add(3))
    {
        items.push(item);
    }
    if !brief.is_empty() {
        items.push(ContextItem::new(
            "project-overview",
            "reference",
            brief,
            priority.saturating_sub(5),
            0.8,
            false,
        ));
    } else if let Some(item) = crate::mentions::repo_map_item(root, priority.saturating_sub(5)) {
        items.push(item);
    }
    for (id, content) in forge_application::workspaces::task_evidence(graph, root, prompt) {
        items.push(ContextItem::new(
            &id,
            "reference",
            content,
            priority,
            0.9,
            false,
        ));
    }
    items
}

/// Rendered project context for prompt-based agents (mission planner/worker):
/// rules (relevance-selected), nested instruction index, repo map and attachments.
pub(crate) fn rendered_workspace_context(
    root: &Path,
    prompt_text: &str,
    relevant_paths: &[String],
    attachments: &[Value],
    max_rules_chars: usize,
) -> String {
    let mut relevant: Vec<String> = relevant_paths.to_vec();
    relevant.extend(crate::handlers::extract_relevant_paths(prompt_text));
    let rules = crate::handlers::workspace_instruction_files_for(root, &relevant);
    let mut ctx = String::new();
    if !rules.is_empty() {
        ctx.push_str("\n\n[Project rules]\n");
        for file in rules {
            ctx.push_str(&format!("--- {} ---\n{}\n", file.name, file.content));
            if ctx.chars().count() > max_rules_chars {
                break;
            }
        }
    }
    if let Some(index) = crate::handlers::nested_instruction_index(root) {
        ctx.push_str("\n\n[Nested instruction files index]\n");
        ctx.push_str(&index);
    }
    if let Some(map) = crate::mentions::repo_map_item(root, 80) {
        ctx.push_str("\n\n[Repository map]\n");
        ctx.push_str(&map.content);
    }
    if !attachments.is_empty() {
        ctx.push_str("\n\n[User attachments]\n");
        for a in attachments {
            if let Some(name) = a.get("name").and_then(|v| v.as_str()) {
                ctx.push_str(&format!(
                    "- {name} ({})\n",
                    a.get("mimeType").and_then(|v| v.as_str()).unwrap_or("")
                ));
                if let Some(t) = a.get("text").and_then(|v| v.as_str()) {
                    if !t.is_empty() {
                        ctx.push_str(t);
                        ctx.push('\n');
                    }
                }
            }
        }
    }
    ctx.chars().take(9000).collect()
}
