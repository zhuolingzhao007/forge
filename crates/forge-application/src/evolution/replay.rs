//! Pure variant planning for real Pi fixture replay experiments and the
//! promoted `workflow` policy consumer model. No model calls or fake results here.

use super::*;
use forge_domain::{GLOBAL_SCOPE_ID, GLOBAL_SCOPE_KIND};
use forge_evaluation::{
    evaluate_promotion, EvaluationComparison, PromotionDecision, PromotionPolicy,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExperimentVariantSpec {
    pub variant_id: String,
    pub skill_blocks: Vec<(String, String)>,
    pub rule_blocks: Vec<String>,
    pub extra_instructions: String,
    pub context_budget: Option<usize>,
    pub model: Option<(String, String)>,
}

fn strip_frontmatter(text: &str) -> &str {
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            return rest[end + 4..].trim_start();
        }
    }
    text
}

/// Builds the prompt/config difference between baseline and candidate variants.
/// Baseline never receives any candidate-only content; both share the same
/// model and toolset unless the proposal explicitly targets model policy.
pub fn variant_spec_for_proposal(
    proposal: &EvolutionProposal,
    candidate: bool,
    base_model: Option<(String, String)>,
) -> ExperimentVariantSpec {
    let mut spec = ExperimentVariantSpec {
        variant_id: if candidate {
            "candidate".into()
        } else {
            "baseline".into()
        },
        skill_blocks: Vec::new(),
        rule_blocks: Vec::new(),
        extra_instructions: String::new(),
        context_budget: None,
        model: base_model,
    };
    if !candidate {
        return spec;
    }
    let change = &proposal.proposed_change;
    match proposal.target_kind {
        EvolutionTargetKind::Skill => {
            let id = proposal
                .target_id
                .clone()
                .or_else(|| {
                    change
                        .get("skill_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "candidate-skill".into());
            let body = change
                .get("content")
                .and_then(|v| v.as_str())
                .map(strip_frontmatter)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| change.get("rule").and_then(|v| v.as_str()).unwrap_or(""));
            if !body.trim().is_empty() {
                spec.skill_blocks
                    .push((id, body.chars().take(12_000).collect()));
            }
        }
        EvolutionTargetKind::Knowledge => {
            if let Some(rule) = change
                .get("rule")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                spec.rule_blocks.push(format!("【候选经验规则】{rule}"));
            }
        }
        EvolutionTargetKind::Playbook => {
            if let Some(content) = change.get("content").and_then(|v| v.as_str()) {
                spec.extra_instructions = content.chars().take(8_000).collect();
            }
        }
        EvolutionTargetKind::ContextPolicy => {
            let raw = change
                .get("config")
                .and_then(|c| c.get("max_total_tokens"))
                .and_then(|v| v.as_u64())
                .unwrap_or(8_000);
            spec.context_budget = Some((raw as usize).clamp(1_500, 32_000));
        }
        EvolutionTargetKind::Workflow => {
            let wf =
                workflow_policy_from_config(change.get("config").cloned().unwrap_or(Value::Null));
            spec.extra_instructions = wf.directive_text();
        }
        EvolutionTargetKind::Agent => {
            if let Some(m) = &change.get("mutation") {
                if let Some(ins) = m.get("instructions").and_then(|v| v.as_str()) {
                    spec.extra_instructions = ins.chars().take(8_000).collect();
                }
                if let Some(p) = m.get("provider").and_then(|v| v.as_str()) {
                    if let Some(id) = m.get("model").and_then(|v| v.as_str()) {
                        spec.model = Some((p.to_string(), id.to_string()));
                    }
                }
            }
        }
        _ => {}
    }
    spec
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkflowPolicy {
    pub pipeline: Option<String>,
    pub min_verify_level: Option<u8>,
    pub instructions: String,
}

impl WorkflowPolicy {
    /// Minimum verification level can only be RAISED by promoted policy, never lowered.
    pub fn effective_verify_level(&self, base: u8) -> u8 {
        let b = base.clamp(1, 5);
        self.min_verify_level
            .map(|m| b.max(m))
            .unwrap_or(b)
            .clamp(1, 5)
    }

    pub fn directive_text(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        if let Some(p) = &self.pipeline {
            lines.push(format!("团队流程模板偏好：{p}（仅作未显式指定时的默认值）"));
        }
        if let Some(m) = self.min_verify_level {
            lines.push(format!("最低合并前验证等级：L{m}（只能高于或等于原等级）"));
        }
        if !self.instructions.trim().is_empty() {
            lines.push(format!("流程 SOP 要求：{}", self.instructions.trim()));
        }
        lines.join("\n")
    }

    pub fn prompt_directive(&self) -> String {
        let text = self.directive_text();
        if text.trim().is_empty() {
            String::new()
        } else {
            format!("\n- 生效的流程策略（workflow 晋升配置）：\n{text}\n")
        }
    }
}

pub fn workflow_policy_from_config(config: Value) -> WorkflowPolicy {
    let pipeline = config
        .get("pipeline")
        .or_else(|| config.get("default_pipeline"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|p| matches!(*p, "quick" | "standard" | "full" | "bugfix" | "refactor"))
        .map(str::to_string);
    let min_verify_level = config
        .get("min_verify_level")
        .and_then(|v| v.as_u64())
        .map(|n| (n as u8).clamp(1, 5));
    let instructions = config
        .get("instructions")
        .or_else(|| config.get("rule"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(4_000)
        .collect();
    WorkflowPolicy {
        pipeline,
        min_verify_level,
        instructions,
    }
}

impl EvolutionService {
    /// Reads the promoted `workflow` config for Mission execution consumers.
    /// Missing pointer/config yields the no-op default policy.
    pub fn workflow_policy(&self) -> WorkflowPolicy {
        self.workflow_policy_for_project(None)
    }

    /// Project-scoped workflow override wins over the global default policy.
    pub fn workflow_policy_for_project(&self, project_id: Option<&str>) -> WorkflowPolicy {
        let mut cfg = self
            .active_config("workflow", "global", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .ok()
            .flatten()
            .or_else(|| {
                self.active_config("workflow", "default", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
                    .ok()
                    .flatten()
            })
            .unwrap_or(Value::Null);
        if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(Some(proj_cfg)) = self.active_config("workflow", "global", "project", pid) {
                if cfg.is_object() && proj_cfg.is_object() {
                    let mut merged = cfg.as_object().cloned().unwrap_or_default();
                    for (k, v) in proj_cfg.as_object().into_iter().flatten() {
                        merged.insert(k.clone(), v.clone());
                    }
                    cfg = Value::Object(merged);
                } else {
                    cfg = proj_cfg;
                }
            }
        }
        workflow_policy_from_config(cfg)
    }
}

/// Decision wrapper for real replay experiments. Delegates to the standard
/// `evaluate_promotion` gate except for one honest adjustment: when every safety,
/// sufficiency and quality non-inferiority gate passes (zero quality regressions)
/// but the candidate shows no primary-metric win, return `RequireHumanReview`
/// instead of auto-rejecting a non-inferior candidate. Never turns Reject/Regress
/// into a pass.
pub fn replay_promotion_decision(
    comparison: &EvaluationComparison,
    policy: &PromotionPolicy,
) -> PromotionDecision {
    let base = evaluate_promotion(comparison, policy);
    if base == PromotionDecision::Reject
        && !comparison.has_policy_violation
        && comparison.quality.regressions <= policy.allow_new_regressions
        && comparison.quality.quality_noninferiority_confirmed
        && comparison.required_checks_complete
        && comparison.sufficient_evidence
    {
        return PromotionDecision::RequireHumanReview;
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_evaluation::QualityComparison;

    fn proposal(kind: EvolutionTargetKind, change: Value) -> EvolutionProposal {
        EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: None,
            target_kind: kind,
            target_id: Some("t".into()),
            baseline_revision: None,
            candidate_revision: None,
            hypothesis: "h".into(),
            proposed_change: change,
            risk: "low".into(),
            status: "proposed".into(),
            revision: 1,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn variant_specs_separate_baseline_from_candidate() {
        let p = proposal(
            EvolutionTargetKind::Skill,
            json!({
                "skill_id": "my-sop",
                "content": "---\nname: my-sop\ndescription: d\n---\n1. First do X\n2. Then verify Y\n"
            }),
        );
        let base = variant_spec_for_proposal(&p, false, Some(("p".into(), "m".into())));
        let cand = variant_spec_for_proposal(&p, true, Some(("p".into(), "m".into())));
        assert!(base.skill_blocks.is_empty());
        assert_eq!(base.variant_id, "baseline");
        assert_eq!(cand.skill_blocks.len(), 1);
        assert!(cand.skill_blocks[0].1.contains("First do X"));
        assert!(
            !cand.skill_blocks[0].1.contains("description: d"),
            "frontmatter stripped"
        );
        assert_eq!(base.model, cand.model, "same model in both variants");

        let cp = proposal(
            EvolutionTargetKind::ContextPolicy,
            json!({"config": {"max_total_tokens": 999999}}),
        );
        assert_eq!(
            variant_spec_for_proposal(&cp, true, None).context_budget,
            Some(32_000),
            "budget clamped"
        );

        let kp = proposal(
            EvolutionTargetKind::Knowledge,
            json!({"rule": "先读哈希再编辑"}),
        );
        assert!(variant_spec_for_proposal(&kp, false, None)
            .rule_blocks
            .is_empty());
        assert_eq!(
            variant_spec_for_proposal(&kp, true, None).rule_blocks.len(),
            1
        );
    }

    #[test]
    fn workflow_policy_parses_safe_values_and_never_lowers_verify() {
        let wf = workflow_policy_from_config(json!({
            "pipeline": "full",
            "min_verify_level": 4,
            "instructions": "先列验收标准再动手"
        }));
        assert_eq!(wf.pipeline.as_deref(), Some("full"));
        assert_eq!(wf.effective_verify_level(2), 4);
        assert_eq!(wf.effective_verify_level(5), 5, "L5 never downgraded to L4");
        let bad = workflow_policy_from_config(json!({"pipeline": "rm-rf", "min_verify_level": 99}));
        assert_eq!(bad.pipeline, None, "unknown pipeline rejected");
        assert_eq!(bad.min_verify_level, Some(5), "verify level clamped to <=5");
        assert!(
            bad.prompt_directive().is_empty()
                || bad.prompt_directive().contains("最低合并前验证等级")
        );
        let empty = workflow_policy_from_config(Value::Null);
        assert_eq!(empty.prompt_directive(), "");
    }

    #[test]
    fn replay_decision_routes_noninferior_no_speedup_to_human_not_reject() {
        let policy = PromotionPolicy {
            min_paired_samples: 2,
            allow_new_regressions: 0,
            require_independent_acceptance: true,
            requires_approval: false,
            min_relative_improvement: 0.05,
            primary_metric: "duration_ms".into(),
        };
        let mut c = EvaluationComparison {
            baseline_variant: "baseline".into(),
            candidate_variant: "candidate".into(),
            fixture_count: 2,
            sample_count: 4,
            quality: QualityComparison {
                pairs: 2,
                baseline_passed: 1,
                candidate_passed: 1,
                regressions: 0,
                improvements: 0,
                pass_rate_delta: 0.0,
                quality_noninferiority_confirmed: true,
            },
            duration: None,
            metrics: Default::default(),
            has_policy_violation: false,
            required_checks_complete: true,
            sufficient_evidence: true,
            primary_benefit_confirmed: false,
            decision: PromotionDecision::Inconclusive,
        };
        assert_eq!(
            replay_promotion_decision(&c, &policy),
            PromotionDecision::RequireHumanReview
        );
        c.quality.regressions = 1;
        c.quality.quality_noninferiority_confirmed = false;
        assert_eq!(
            replay_promotion_decision(&c, &policy),
            PromotionDecision::Reject,
            "real regressions still reject"
        );
        c.quality.regressions = 0;
        c.has_policy_violation = true;
        assert_eq!(
            replay_promotion_decision(&c, &policy),
            PromotionDecision::Reject,
            "policy violation still rejects"
        );
    }
}
