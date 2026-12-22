//! Layered task context pack: stable system prefix is kept separate from the
//! per-task dynamic suffix, and task context is layered into must/should/optional
//! sections under a token budget.
use crate::context::estimate_tokens;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContextPack {
    pub objective: String,
    #[serde(default)]
    pub acceptance: Vec<String>,
    #[serde(default)]
    pub owned_files: Vec<String>,
    #[serde(default)]
    pub contracts: Vec<String>,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub handoffs: Vec<String>,
    #[serde(default)]
    pub verification: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl ContextPack {
    pub fn new(objective: impl Into<String>) -> Self {
        Self { objective: objective.into(), ..Default::default() }
    }

    fn must_blocks(&self) -> Vec<String> {
        let mut blocks = Vec::new();
        blocks.push(format!("## Objective\n{}", self.objective.trim()));
        if !self.owned_files.is_empty() {
            blocks.push(format!("## Owned write scope\nOnly modify files matching: {}", self.owned_files.join(", ")));
        } else {
            blocks.push("## Owned write scope\n(no writes allowed)".to_string());
        }
        if !self.contracts.is_empty() {
            blocks.push(format!("## Contracts\n{}", self.contracts.join("\n")));
        }
        if !self.verification.is_empty() {
            blocks.push(format!("## Verification\nRun and report: {}", self.verification.join("; ")));
        }
        blocks
    }

    fn optional_blocks(&self) -> Vec<(u8, String)> {
        let mut blocks = Vec::new();
        if !self.skills.is_empty() {
            blocks.push((1, format!("## Skills\n{}", self.skills.join("\n\n"))));
        }
        if !self.acceptance.is_empty() {
            blocks.push((2, format!("## Acceptance criteria\n- {}", self.acceptance.join("\n- "))));
        }
        if !self.facts.is_empty() {
            blocks.push((3, format!("## Verified facts (reuse; re-verify if files changed)\n- {}", self.facts.join("\n- "))));
        }
        if !self.handoffs.is_empty() {
            blocks.push((4, format!("## Upstream handoffs (reference data; verify before relying)\n{}", self.handoffs.join("\n"))));
        }
        if !self.references.is_empty() {
            blocks.push((5, format!("## Read-only references\nUse read_reference: {}", self.references.join(", "))));
        }
        if !self.notes.is_empty() {
            blocks.push((6, format!("## Notes\n{}", self.notes.join("\n"))));
        }
        blocks
    }

    /// Render must-have sections unconditionally and add optional sections in priority
    /// order while they fit the token budget.
    pub fn render_with_budget(&self, budget_tokens: usize) -> String {
        let mut parts = self.must_blocks();
        let mut used = parts.iter().map(|p| estimate_tokens(p)).sum::<usize>();
        let mut optional = self.optional_blocks();
        optional.sort_by_key(|(priority, _)| *priority);
        for (_, block) in optional {
            let cost = estimate_tokens(&block) + 1;
            if used + cost <= budget_tokens {
                parts.push(block);
                used += cost;
            }
        }
        let mut rendered = parts.join("\n\n");
        if budget_tokens > 0 && estimate_tokens(&rendered) > budget_tokens {
            let max_chars = budget_tokens.saturating_mul(3);
            rendered = rendered.chars().take(max_chars).collect();
            rendered.push_str("\n…(context truncated to budget)");
        }
        rendered
    }

    pub fn render(&self) -> String {
        self.render_with_budget(4000)
    }
}

/// Build the stable system prompt prefix shared by all workers in a run (role, rules,
/// skills, project knowledge). Task-specific context belongs in the dynamic prompt so
/// provider prompt caching can reuse this prefix.
pub fn stable_system_prefix(role: &str, rules: &[String], skills: &[(String, String)], knowledge: &str) -> String {
    let mut out = role.trim().to_string();
    if !rules.is_empty() {
        out.push_str("\n\nRules:\n");
        for rule in rules {
            out.push_str(&format!("- {}\n", rule.trim()));
        }
    }
    for (id, content) in skills {
        out.push_str(&format!("\n\nSkill {id}:\n{}", content.trim()));
    }
    if !knowledge.trim().is_empty() {
        out.push_str(knowledge);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ContextPack {
        ContextPack {
            objective: "Add city panel".into(),
            acceptance: vec!["AC-1 panel shows governor".into(), "AC-2 orders apply".into()],
            owned_files: vec!["src/screens/CityPanel.tsx".into()],
            contracts: vec!["api v1 (frozen): CityDto { id, name, governor }".into()],
            facts: vec!["baye_data.json is 285KB single-line JSON; use query_json".into()],
            references: vec!["legacy: .ref/swift-legacy".into()],
            handoffs: vec!["[completed] t1: added CityDto".into()],
            verification: vec!["nsh check".into()],
            skills: vec!["model-check: state the property first".into()],
            notes: vec!["Do not touch unrelated screens".into()],
        }
    }

    #[test]
    fn renders_must_sections_and_layers_optional_context() {
        let pack = sample();
        let full = pack.render_with_budget(4000);
        assert!(full.contains("## Objective"));
        assert!(full.contains("Only modify files matching"));
        assert!(full.contains("CityDto"));
        assert!(full.contains("AC-1"));
        assert!(full.contains("Verified facts"));
        assert!(full.contains("nsh check"));
        assert!(full.contains("## Skills"));
        assert!(full.contains("model-check"));

        let tight = pack.render_with_budget(90);
        assert!(tight.contains("## Objective"));
        assert!(tight.contains("## Owned write scope"));
        assert!(tight.contains("## Contracts"));
        assert!(tight.contains("## Verification"));
        assert!(tight.contains("## Skills"));
        assert!(!tight.contains("## Notes"), "lowest-priority notes should be dropped first");
        assert!(estimate_tokens(&tight) <= 180, "tight pack stays near budget: {}", estimate_tokens(&tight));
    }

    #[test]
    fn stable_prefix_excludes_task_specific_context() {
        let prefix = stable_system_prefix(
            "You are Forge worker. Implement only the assigned task.",
            &["Use edit_file/write_file for source changes".into()],
            &[("implement-feature".into(), "Keep changes minimal".into())],
            "\nProject knowledge: use the theme tokens.",
        );
        assert!(prefix.contains("You are Forge worker"));
        assert!(prefix.contains("Use edit_file/write_file"));
        assert!(prefix.contains("Skill implement-feature"));
        assert!(prefix.contains("Project knowledge"));
        assert!(!prefix.contains("CityPanel"));
        let prefix2 = stable_system_prefix(
            "You are Forge worker. Implement only the assigned task.",
            &["Use edit_file/write_file for source changes".into()],
            &[("implement-feature".into(), "Keep changes minimal".into())],
            "\nProject knowledge: use the theme tokens.",
        );
        assert_eq!(prefix, prefix2);
    }
}
