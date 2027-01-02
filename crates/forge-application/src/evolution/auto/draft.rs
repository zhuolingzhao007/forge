use super::*;

/// Deterministic lesson text for an observation kind. The autonomous cycle can
/// only propose text, so every kind maps to a fixed, reviewable rule.
fn auto_rule(kind: &str) -> (String, String) {
    match kind {
        "repeated_command" => (
            "复用重复命令的结果".to_string(),
            "相同命令（相同参数与工作目录）已经执行过时，直接复用上一次的输出或缓存结果；确实需要重跑时，先说明旧结果为什么不可用。".to_string(),
        ),
        "repeated_file_read" => (
            "同一文件不重复整读".to_string(),
            "仍在上下文里的文件不要再次整读；需要更多内容时用 read_ranges / inspect_file 取相关片段，或先说明为什么需要重读。".to_string(),
        ),
        "repeated_diagnostic" => (
            "相同诊断结论不重复推导".to_string(),
            "同一构建或测试诊断已经处理过时，直接沿用结论，不要为了确认同一件事重跑同一组检查。".to_string(),
        ),
        "user_rejected_change" => (
            "被拒绝的操作先征求意见".to_string(),
            "写入/命令被审批拒绝后不要原样重试；换一种实现方式，或先用 ask_user 说明原因并征求意见。".to_string(),
        ),
        "failed_correction" => (
            "编辑冲突后重新读取再写入".to_string(),
            "写完文件前先读取最新内容并携带 expected_hash；遇到 EDIT_CONFLICT 后重新 read_file 再重试同一编辑。".to_string(),
        ),
        "regression" => (
            "验证回归后先定位再修复".to_string(),
            "验证在同一级别出现先通过后失败时，先对照最近改动定位回归原因，补上覆盖该行为的定向测试，再重新运行验证。".to_string(),
        ),
        "successful_strategy" => (
            "复用已验证的交付路径".to_string(),
            "已验证通过的运行遵循「先定向读取 → 最小编辑 → 运行定向验证」的路径；遇到类似任务时优先复用该路径，避免无目的探索。".to_string(),
        ),
        other => (
            format!("减少 {other} 类重复开销"),
            format!("`{other}` 类观测反复出现，说明执行路径里有可复用的重复工作；先查已有结果或结论，确认不可用再重做。"),
        ),
    }
}

/// Deterministic target for an auto-generated proposal. Observation kinds whose
/// profile suggests a context budget problem become `context_policy` config
/// candidates; strategy/correction kinds become reviewable skill candidates;
/// everything else becomes a knowledge rule (agents/teams are only drafted by a
/// planner or created explicitly).
fn deterministic_target(kind: ObservationKind) -> EvolutionTargetKind {
    match default_target_for_kind(kind) {
        EvolutionTargetKind::ContextPolicy => EvolutionTargetKind::ContextPolicy,
        EvolutionTargetKind::Skill => EvolutionTargetKind::Skill,
        _ => EvolutionTargetKind::Knowledge,
    }
}

pub(super) fn clean_text(raw: &str, max_chars: usize) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() || text.chars().count() > max_chars {
        return None;
    }
    Some(text.to_string())
}

pub(super) const MAX_TITLE: usize = 200;
pub(super) const MAX_RULE: usize = 2000;
pub(super) const MAX_HYPOTHESIS: usize = 1000;
pub(super) const MAX_SKILL_CONTENT: usize = 20_000;

fn evidence_sample_lines(evidence: &[Value]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut lines: Vec<String> = Vec::new();
    for item in evidence {
        let subj = item.get("subject").unwrap_or(item);
        let text = subj
            .get("message")
            .and_then(|v| v.as_str())
            .or_else(|| subj.get("command").and_then(|v| v.as_str()))
            .or_else(|| subj.get("path").and_then(|v| v.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| subj.to_string());
        let cleaned: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(160)
            .collect();
        if !cleaned.is_empty() && seen.insert(cleaned.clone()) {
            lines.push(format!("- {cleaned}"));
        }
        if lines.len() >= 3 {
            break;
        }
    }
    lines
}

pub(super) fn deterministic_draft(group: &OpenGroup, evidence: &[Value]) -> ProposalDraft {
    let kind = ObservationKind::parse(&group.kind);
    let target = kind
        .map(deterministic_target)
        .unwrap_or(EvolutionTargetKind::Knowledge);
    let (title, base_rule) = auto_rule(&group.kind);
    let sample_lines = evidence_sample_lines(evidence);
    let rule = if sample_lines.is_empty() {
        base_rule
    } else {
        let inline: Vec<String> = sample_lines
            .iter()
            .map(|l| l.trim_start_matches("- ").to_string())
            .collect();
        format!(
            "{base_rule}\n实际触发样本（先核对是否仍适用）：{}",
            inline.join("；")
        )
    };
    let base_hypothesis = format!(
        "{} 类观测在 {} 次运行中累计出现 {} 次（置信度 {:.2}），提炼为一条可复用经验以减少重复开销。",
        group.kind, group.distinct_runs, group.occurrences, group.confidence
    );
    match target {
        EvolutionTargetKind::ContextPolicy => ProposalDraft {
            observation_kind: group.kind.clone(),
            target_kind: Some("context_policy".into()),
            target_id: Some("global".into()),
            title: "收紧全局上下文预算".into(),
            rule,
            hypothesis: format!(
                "{base_hypothesis} 同时建议把全局上下文预算收紧到 4500 tokens，迫使运行只保留最相关上下文。"
            ),
            skill_id: None,
            content: None,
            mutation: None,
            config: Some(json!({ "max_total_tokens": 4500 })),
            risk: Some("medium".into()),
            generated_by: Some("rule".into()),
        },
        EvolutionTargetKind::Skill => ProposalDraft {
            observation_kind: group.kind.clone(),
            target_kind: Some("skill".into()),
            target_id: None,
            title,
            rule: rule.clone(),
            hypothesis: base_hypothesis,
            skill_id: Some(format!("evolved-{}", group.kind.replace('_', "-"))),
            content: Some(format!(
                "{rule}\n\n{}\n## 执行步骤\n1. 开始前确认当前任务是否命中上述触发场景（参考真实信号样本）。\n2. 严格按上面的规则选择最小动作，避免重复无效探索。\n3. 用最小定向验证确认结果；若同类信号仍复发，记录未生效原因再调整步骤。\n",
                if sample_lines.is_empty() {
                    "## 触发场景\n同类信号在最近多次运行中出现，执行时按规则主动规避。".to_string()
                } else {
                    format!("## 触发场景（真实运行样本）\n{}", sample_lines.join("\n"))
                }
            )),
            mutation: None,
            config: None,
            risk: Some("low".into()),
            generated_by: Some("rule".into()),
        },
        _ => ProposalDraft {
            observation_kind: group.kind.clone(),
            target_kind: Some("knowledge".into()),
            target_id: None,
            title,
            rule,
            hypothesis: base_hypothesis,
            skill_id: None,
            content: None,
            mutation: None,
            config: None,
            risk: None,
            generated_by: Some("rule".into()),
        },
    }
}

pub(super) fn skill_manifest(skill_id: &str) -> String {
    format!(
        "id = \"{skill_id}\"\nversion = \"1.0.0\"\ncategory = \"evolution\"\nphases = [\"chat\", \"implement\"]\nrequires_tools = []\nmax_context_tokens = 600\nmanual = false\n"
    )
}

pub(super) fn skill_document(skill_id: &str, title: &str, body: &str) -> String {
    let name = title.replace('\n', " ").replace(['"', '\''], "");
    let body = body.trim();
    if body.starts_with("---") {
        return body.to_string();
    }
    format!("---\nname: {skill_id}\ndescription: {name}\n---\n\n# {name}\n\n{body}\n")
}
