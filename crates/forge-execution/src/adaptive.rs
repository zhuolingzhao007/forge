use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Chat,
    Direct,
    Focused,
    Planned,
    Team,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionRecommendation {
    pub mode: ExecutionMode,
    pub max_agents: u16,
    pub requires_plan: bool,
    pub requires_review: bool,
    pub rationale: Vec<String>,
}

/// Heuristic-only assessment; no extra model call. User/project overrides always win.
pub fn assess(prompt: &str, changed_files: usize, high_risk: bool) -> ExecutionRecommendation {
    let lower = prompt.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["解释", "说明一下", "what does", "explain"]) && changed_files == 0 {
        return ExecutionRecommendation {
            mode: ExecutionMode::Chat,
            max_agents: 1,
            requires_plan: false,
            requires_review: false,
            rationale: vec!["question/explanation request".into()],
        };
    }
    let parallel_signals = has(&["frontend", "backend", "mobile", "前端", "后端", "移动端", "parallel", "并行", "多个模块", "multi-module"]);
    let planned_signals = has(&["refactor", "重构", "migrate", "迁移", "架构", "contract", "契约"]);
    let trivial = changed_files <= 1 && has(&["文案", "typo", "rename", "按钮", "label", "注释"]);
    if trivial && !high_risk {
        return ExecutionRecommendation {
            mode: ExecutionMode::Direct,
            max_agents: 1,
            requires_plan: false,
            requires_review: false,
            rationale: vec!["small single-file change".into()],
        };
    }
    if parallel_signals || changed_files >= 4 {
        return ExecutionRecommendation {
            mode: ExecutionMode::Team,
            max_agents: 3,
            requires_plan: true,
            requires_review: high_risk,
            rationale: vec!["independent units / cross-component request".into()],
        };
    }
    if planned_signals || high_risk || changed_files >= 2 {
        return ExecutionRecommendation {
            mode: ExecutionMode::Planned,
            max_agents: 1,
            requires_plan: true,
            requires_review: high_risk,
            rationale: vec!["multi-step or contract/refactor scope".into()],
        };
    }
    ExecutionRecommendation {
        mode: ExecutionMode::Focused,
        max_agents: 1,
        requires_plan: false,
        requires_review: false,
        rationale: vec!["localized change".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_lightweight_modes_for_small_tasks() {
        assert_eq!(assess("解释一下这个函数", 0, false).mode, ExecutionMode::Chat);
        assert_eq!(assess("修改按钮文案", 1, false).mode, ExecutionMode::Direct);
        assert_eq!(assess("修复登录状态 bug", 1, false).mode, ExecutionMode::Focused);
        assert_eq!(assess("增加订单取消功能，支持前端、后端和移动端", 0, false).mode, ExecutionMode::Team);
        assert_eq!(assess("重构订单查询模块", 2, false).mode, ExecutionMode::Planned);
        assert!(assess("修改数据库迁移", 1, true).requires_review);
    }
}
