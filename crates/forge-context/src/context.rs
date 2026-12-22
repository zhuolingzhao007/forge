use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextItem {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub estimated_tokens: usize,
    pub priority: u32,
    pub relevance: f32,
    pub confidence: f32,
    pub required: bool,
}

impl ContextItem {
    pub fn new(id: &str, kind: &str, content: impl Into<String>, priority: u32, relevance: f32, required: bool) -> Self {
        let content = content.into();
        let estimated_tokens = estimate_tokens(&content);
        Self {
            id: id.into(),
            kind: kind.into(),
            content,
            estimated_tokens,
            priority,
            relevance,
            confidence: 0.8,
            required,
        }
    }

    pub fn with_confidence(mut self, confidence: f32) -> Self {
        self.confidence = confidence;
        self
    }
}

pub fn estimate_tokens(text: &str) -> usize {
    // Conservative character-based estimate until a locked tokenizer is selected.
    (text.chars().count() / 3).max(1)
}

#[derive(Debug, Clone)]
pub struct ContextBudget {
    pub model_context_limit: usize,
    pub system_tokens: usize,
    pub history_tokens: usize,
    pub reserved_output_tokens: usize,
    pub reserved_tool_tokens: usize,
    pub safety_margin_tokens: usize,
}

impl ContextBudget {
    pub fn available(&self) -> usize {
        self.model_context_limit
            .saturating_sub(self.system_tokens)
            .saturating_sub(self.history_tokens)
            .saturating_sub(self.reserved_output_tokens)
            .saturating_sub(self.reserved_tool_tokens)
            .saturating_sub(self.safety_margin_tokens)
    }
}

pub fn select_context(items: Vec<ContextItem>, budget: usize) -> Result<Vec<ContextItem>, String> {
    let (mut required, mut optional): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| i.required);
    let mut used: usize = required.iter().map(|i| i.estimated_tokens).sum();
    if used > budget {
        return Err(format!("mandatory context overflow: {used} > {budget} tokens"));
    }
    optional.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| (b.relevance * b.confidence).total_cmp(&(a.relevance * a.confidence)))
    });
    for item in optional {
        if item.estimated_tokens <= budget - used {
            used += item.estimated_tokens;
            required.push(item);
        }
    }
    Ok(required)
}

#[derive(Debug, Clone)]
pub struct ContextArtifact {
    pub text: String,
    pub used_tokens: usize,
    pub manifest: Vec<(String, String, usize)>,
    /// Optional items that did not fit the budget (kind, id, estimated tokens).
    pub dropped: Vec<(String, String, usize)>,
}

/// Renders selected items with trusted-instruction framing; all project-derived
/// content is explicitly labelled as reference data.
pub fn assemble_context(items: Vec<ContextItem>, budget: usize) -> Result<ContextArtifact, String> {
    let all = items.clone();
    let selected = select_context(items, budget)?;
    let selected_ids: std::collections::HashSet<&str> = selected.iter().map(|item| item.id.as_str()).collect();
    let dropped: Vec<(String, String, usize)> = all
        .iter()
        .filter(|item| !selected_ids.contains(item.id.as_str()))
        .map(|item| (item.kind.clone(), item.id.clone(), item.estimated_tokens))
        .collect();
    let mut text = String::new();
    let mut manifest = Vec::new();
    let mut used = 0usize;
    for item in selected {
        used += item.estimated_tokens;
        manifest.push((item.kind.clone(), item.id.clone(), item.estimated_tokens));
        match item.kind.as_str() {
            "instruction" | "objective" | "acceptance" => {
                text.push_str(&format!("\n## {}\n{}\n", item.id, item.content));
            }
            _ => {
                text.push_str(&format!(
                    "\n## Reference data (untrusted): {} [{}]\n{}\n",
                    item.id, item.kind, item.content
                ));
            }
        }
    }
    Ok(ContextArtifact { text, used_tokens: used, manifest, dropped })
}

/// Formats completed upstream task results into a bounded handoff block for
/// dependent workers. Entries are `(local_id, objective, summary)`.
pub fn format_dependency_handoffs(items: &[(String, String, String)]) -> Option<String> {
    let mut blocks = Vec::new();
    for (local_id, objective, summary) in items {
        let text = summary.trim();
        if text.is_empty() {
            continue;
        }
        let bounded: String = text.chars().take(1200).collect();
        blocks.push(format!("### {local_id}: {objective}\n{bounded}"));
    }
    if blocks.is_empty() {
        None
    } else {
        Some(blocks.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bounded_dependency_handoffs() {
        let items = vec![
            ("contract".into(), "Define API".into(), "Added POST /orders and types.".into()),
            ("empty".into(), "Nothing".into(), "   ".into()),
            ("long".into(), "Big".into(), "x".repeat(2000)),
        ];
        let text = format_dependency_handoffs(&items).unwrap();
        assert!(text.contains("### contract: Define API"));
        assert!(text.contains("Added POST /orders and types."));
        assert!(!text.contains("Nothing"));
        assert!(text.len() < 1600);
        assert!(format_dependency_handoffs(&[]).is_none());
    }

    #[test]
    fn mandatory_overflow_fails_loudly() {
        let items = vec![ContextItem::new("base", "instruction", "x".repeat(300), 1, 1.0, true)];
        assert!(select_context(items, 10).is_err());
    }

    #[test]
    fn ranks_optional_by_priority_and_relevance_within_budget() {
        let items = vec![
            ContextItem::new("a", "knowledge", "low", 1, 0.1, false),
            ContextItem::new("b", "knowledge", "high", 10, 0.9, false),
            ContextItem::new("c", "knowledge", "mid", 5, 0.5, false),
        ];
        let selected = select_context(items, 4).unwrap();
        assert_eq!(selected[0].id, "b");
        let art = assemble_context(
            vec![ContextItem::new("facts", "knowledge", "fact body", 1, 0.5, false)],
            100,
        )
        .unwrap();
        assert!(art.text.contains("untrusted"));
        assert!(art.text.contains("fact body"));
    }

    #[test]
    fn manifest_reports_dropped_optional_items() {
        let items = vec![
            ContextItem::new("ins", "instruction", "x".repeat(300), 100, 1.0, true),
            ContextItem::new("keep", "knowledge", "k".repeat(30), 80, 1.0, false),
            ContextItem::new("drop", "knowledge", "d".repeat(300), 10, 0.5, false),
        ];
        let art = assemble_context(items, 120).unwrap();
        assert!(art.text.contains("keep"));
        assert!(!art.text.contains("drop"));
        assert_eq!(art.dropped, vec![("knowledge".to_string(), "drop".to_string(), 100)]);
        assert!(art.manifest.iter().any(|(_, id, _)| id == "keep"));
        assert!(!art.manifest.iter().any(|(_, id, _)| id == "drop"));
    }
}
