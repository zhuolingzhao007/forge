//! Autonomous evolution cycle: aggregate opportunity groups → proposal drafts.
//! Deterministic rules are the fallback; a model planner (LLM) can supply the
//! same `ProposalDraft` shape via `auto_evolve_with_drafts` / `draft_inputs`.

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

fn clean_text(raw: &str, max_chars: usize) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() || text.chars().count() > max_chars {
        return None;
    }
    Some(text.to_string())
}

const MAX_TITLE: usize = 200;
const MAX_RULE: usize = 2000;
const MAX_HYPOTHESIS: usize = 1000;
const MAX_SKILL_CONTENT: usize = 20_000;

pub(super) struct OpenGroup {
    pub category: String,
    pub kind: String,
    pub opportunity_ids: Vec<String>,
    pub top: ImprovementOpportunity,
    pub occurrences: u32,
    pub distinct_runs: u32,
    pub confidence: f32,
}

fn deterministic_draft(group: &OpenGroup) -> ProposalDraft {
    let kind = ObservationKind::parse(&group.kind);
    let target = kind.map(deterministic_target).unwrap_or(EvolutionTargetKind::Knowledge);
    let (title, rule) = auto_rule(&group.kind);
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
            rule,
            hypothesis: base_hypothesis,
            skill_id: Some(format!("evolved-{}", group.kind.replace('_', "-"))),
            content: None,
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

fn skill_manifest(skill_id: &str) -> String {
    format!(
        "id = \"{skill_id}\"\nversion = \"1.0.0\"\ncategory = \"evolution\"\nphases = []\nrequires_tools = []\nmax_context_tokens = 600\nmanual = false\n"
    )
}

fn skill_document(skill_id: &str, title: &str, body: &str) -> String {
    let name = title.replace('\n', " ").replace(['"', '\''], "");
    let body = body.trim();
    if body.starts_with("---") {
        return body.to_string();
    }
    format!("---\nname: {skill_id}\ndescription: {name}\n---\n\n# {name}\n\n{body}\n")
}

impl EvolutionService {
    /// One autonomous cycle: refresh opportunities from stored observations,
    /// then turn the strongest open groups into approval-gated proposals.
    /// Nothing is promoted here; a proposal must be validated/approved later.
    pub fn auto_evolve(&self, policy: &AutoEvolutionPolicy) -> Result<AutoEvolutionReport, ForgeError> {
        let opportunities = self.scan_opportunities()?;
        self.auto_propose(&opportunities, policy)
    }

    /// Same as `auto_evolve`, but lets a planner (LLM) supply proposal drafts.
    /// Drafts must carry the observation kind of the group they apply to; a
    /// missing or invalid draft falls back to the deterministic rule.
    pub fn auto_evolve_with_drafts(
        &self,
        policy: &AutoEvolutionPolicy,
        drafts: &[ProposalDraft],
    ) -> Result<AutoEvolutionReport, ForgeError> {
        let opportunities = self.scan_opportunities()?;
        self.auto_propose_with_drafts(&opportunities, policy, drafts)
    }

    /// Groups that pass the policy and have not been proposed yet, with sample
    /// evidence, so an LLM planner can draft proposals for them.
    pub fn draft_inputs(&self, policy: &AutoEvolutionPolicy) -> Result<Vec<ProposalDraftInput>, ForgeError> {
        let opportunities = self.list_opportunities(1000)?;
        let handled = self.handled_auto_kinds()?;
        let open: Vec<&ImprovementOpportunity> = opportunities
            .iter()
            .filter(|o| o.status == OpportunityStatus::Open)
            .collect();
        let (groups, _) = self.select_auto_groups(&open, policy, &handled);
        Ok(groups
            .into_iter()
            .map(|group| {
                let kind = ObservationKind::parse(&group.kind);
                ProposalDraftInput {
                    suggested_target_kind: kind
                        .map(|k| default_target_for_kind(k).as_str().to_string())
                        .unwrap_or_else(|| "knowledge".into()),
                    evidence: self.group_evidence(&group.kind),
                    observation_kind: group.kind,
                    category: group.category,
                    occurrences: group.occurrences,
                    distinct_runs: group.distinct_runs,
                    confidence: group.confidence,
                }
            })
            .collect())
    }

    /// Convert already-aggregated open opportunities into at most
    /// `policy.max_proposals` proposals. Groups are keyed by observation kind,
    /// so a kind that already has an auto proposal (any status, including
    /// `rejected`) is never proposed again.
    pub fn auto_propose(
        &self,
        opportunities: &[ImprovementOpportunity],
        policy: &AutoEvolutionPolicy,
    ) -> Result<AutoEvolutionReport, ForgeError> {
        self.auto_propose_with_drafts(opportunities, policy, &[])
    }

    pub fn auto_propose_with_drafts(
        &self,
        opportunities: &[ImprovementOpportunity],
        policy: &AutoEvolutionPolicy,
        drafts: &[ProposalDraft],
    ) -> Result<AutoEvolutionReport, ForgeError> {
        let handled = self.handled_auto_kinds()?;
        let open: Vec<&ImprovementOpportunity> = opportunities
            .iter()
            .filter(|o| o.status == OpportunityStatus::Open)
            .collect();
        let (candidates, skipped_kinds) = self.select_auto_groups(&open, policy, &handled);
        let now = now_millis();
        let mut created_proposals = Vec::new();
        for group in candidates {
            let draft = drafts
                .iter()
                .find(|d| d.observation_kind == group.kind)
                .cloned();
            let proposal = match draft {
                Some(draft) => match self.create_from_draft(&group, &draft) {
                    Ok(proposal) => proposal,
                    Err(_) => self.create_from_draft(&group, &deterministic_draft(&group))?,
                },
                None => self.create_from_draft(&group, &deterministic_draft(&group))?,
            };
            for id in &group.opportunity_ids {
                let _ = self
                    .storage
                    .set_opportunity_status(id, OpportunityStatus::Accepted, now);
            }
            created_proposals.push(proposal);
        }
        Ok(AutoEvolutionReport {
            scanned_opportunities: opportunities.len(),
            open_opportunities: open.len(),
            created_proposals,
            skipped_kinds,
        })
    }

    fn handled_auto_kinds(&self) -> Result<BTreeSet<String>, ForgeError> {
        Ok(self
            .storage
            .list_evolution_proposals(1_000)?
            .iter()
            .filter_map(|p| {
                p.proposed_change
                    .get("auto_key")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .collect())
    }

    fn select_auto_groups(
        &self,
        open: &[&ImprovementOpportunity],
        policy: &AutoEvolutionPolicy,
        handled: &BTreeSet<String>,
    ) -> (Vec<OpenGroup>, Vec<String>) {
        let mut groups: BTreeMap<String, OpenGroup> = BTreeMap::new();
        for opp in open {
            let entry = groups.entry(opp.observation_kind.clone()).or_insert_with(|| OpenGroup {
                category: opp.category.clone(),
                kind: opp.observation_kind.clone(),
                opportunity_ids: Vec::new(),
                top: (*opp).clone(),
                occurrences: 0,
                distinct_runs: 0,
                confidence: 0.0,
            });
            entry.occurrences = entry.occurrences.saturating_add(opp.occurrence_count);
            entry.distinct_runs = entry.distinct_runs.max(opp.distinct_runs);
            entry.confidence = entry.confidence.max(opp.confidence);
            if opp.occurrence_count as f32 * opp.confidence
                > entry.top.occurrence_count as f32 * entry.top.confidence
            {
                entry.top = (*opp).clone();
            }
            entry.opportunity_ids.push(opp.id.to_string());
        }
        let mut candidates = Vec::new();
        let mut skipped_kinds = Vec::new();
        for group in groups.into_values() {
            let passes = group.occurrences >= policy.min_occurrences
                && group.confidence >= policy.min_confidence;
            if passes && !handled.contains(&group.kind) {
                candidates.push(group);
            } else {
                skipped_kinds.push(group.kind);
            }
        }
        candidates.sort_by(|a, b| {
            let left = b.occurrences as f32 * b.confidence;
            let right = a.occurrences as f32 * a.confidence;
            left.partial_cmp(&right).unwrap_or(std::cmp::Ordering::Equal)
        });
        let limit = policy.max_proposals.max(1);
        if candidates.len() > limit {
            skipped_kinds.extend(candidates.drain(limit..).map(|g| g.kind));
        }
        (candidates, skipped_kinds)
    }

    /// Sample the most recent distinct observation subjects for a kind so a
    /// planner can draft a specific proposal instead of a generic template.
    fn group_evidence(&self, kind: &str) -> Vec<Value> {
        let parsed = ObservationKind::parse(kind);
        let observations = self
            .storage
            .list_observations(None, parsed, 200)
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for observation in observations.into_iter().rev() {
            let key = observation
                .subject
                .get("message")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| observation.subject.to_string());
            if !seen.insert(key) {
                continue;
            }
            out.push(json!({
                "subject": observation.subject,
                "metrics": observation.metrics,
                "severity": observation.severity.as_i64(),
                "run": observation.run_id.to_string(),
            }));
            if out.len() >= 5 {
                break;
            }
        }
        out
    }

    fn create_from_draft(
        &self,
        group: &OpenGroup,
        draft: &ProposalDraft,
    ) -> Result<EvolutionProposal, ForgeError> {
        let target = draft
            .target_kind
            .as_deref()
            .and_then(EvolutionTargetKind::parse)
            .unwrap_or(EvolutionTargetKind::Knowledge);
        let title = clean_text(&draft.title, MAX_TITLE)
            .ok_or_else(|| ForgeError::InvalidInput("draft title is required".into()))?;
        let hypothesis = clean_text(&draft.hypothesis, MAX_HYPOTHESIS)
            .unwrap_or_else(|| {
                format!(
                    "{} 类观测在 {} 次运行中累计出现 {} 次（置信度 {:.2}）。",
                    group.kind, group.distinct_runs, group.occurrences, group.confidence
                )
            });
        let generated_by = draft.generated_by.as_deref().unwrap_or("rule");
        let proposal = match target {
            EvolutionTargetKind::Knowledge => {
                let rule = clean_text(&draft.rule, MAX_RULE)
                    .ok_or_else(|| ForgeError::InvalidInput("knowledge draft requires rule".into()))?;
                let scope = json!({
                    "category": group.category,
                    "observation_kind": group.kind,
                    "opportunities": group.opportunity_ids,
                    "occurrences": group.occurrences,
                    "distinct_runs": group.distinct_runs,
                });
                self.insert_knowledge_proposal(
                    Some(group.top.id.as_str()),
                    &title,
                    &rule,
                    scope,
                    &hypothesis,
                    Some(&group.kind),
                    "proposed",
                )?
            }
            EvolutionTargetKind::Skill => {
                let skill_id = draft
                    .skill_id
                    .clone()
                    .filter(|id| {
                        !id.is_empty()
                            && id
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                    })
                    .unwrap_or_else(|| format!("evolved-{}", group.kind.replace('_', "-")));
                let rule = clean_text(&draft.rule, MAX_RULE)
                    .ok_or_else(|| ForgeError::InvalidInput("skill draft requires rule".into()))?;
                let content = match draft.content.as_deref().and_then(|c| clean_text(c, MAX_SKILL_CONTENT)) {
                    Some(content) => content,
                    None => skill_document(&skill_id, &title, &rule),
                };
                let manifest = skill_manifest(&skill_id);
                self.create_skill_candidate(
                    Some(group.top.id.as_str()),
                    &skill_id,
                    &content,
                    Some(&manifest),
                    &hypothesis,
                )?
            }
            EvolutionTargetKind::Agent => {
                let agent_id = draft
                    .target_id
                    .clone()
                    .unwrap_or_else(|| "builtin:general".to_string());
                let mutation = draft.mutation.clone().unwrap_or_else(|| {
                    let rule = draft.rule.trim();
                    json!({"kind": "set_instructions", "instructions": rule})
                });
                self.create_agent_candidate(
                    Some(group.top.id.as_str()),
                    &agent_id,
                    &hypothesis,
                    &mutation,
                )?
            }
            EvolutionTargetKind::Team => {
                let team_id = draft
                    .target_id
                    .clone()
                    .ok_or_else(|| ForgeError::InvalidInput("team draft requires target_id".into()))?;
                let mutation = draft
                    .mutation
                    .clone()
                    .ok_or_else(|| ForgeError::InvalidInput("team draft requires mutation".into()))?;
                self.create_team_candidate(Some(group.top.id.as_str()), &team_id, &hypothesis, &mutation)?
            }
            EvolutionTargetKind::Playbook => {
                return Err(ForgeError::InvalidInput(
                    "playbook targets are created by the memory curator".into(),
                ))
            }
            EvolutionTargetKind::Tool
            | EvolutionTargetKind::Provider
            | EvolutionTargetKind::Workflow
            | EvolutionTargetKind::ContextPolicy
            | EvolutionTargetKind::RuntimeComponent => {
                let target_id = draft.target_id.clone().unwrap_or_else(|| "global".to_string());
                let config = draft
                    .config
                    .clone()
                    .unwrap_or_else(|| json!({"rule": draft.rule.trim()}));
                self.create_config_candidate(
                    Some(group.top.id.as_str()),
                    target.as_str(),
                    &target_id,
                    config,
                    &hypothesis,
                    draft.risk.as_deref(),
                )?
            }
        };
        self.tag_auto_proposal(proposal, group, generated_by)
    }

    fn tag_auto_proposal(
        &self,
        proposal: EvolutionProposal,
        group: &OpenGroup,
        generated_by: &str,
    ) -> Result<EvolutionProposal, ForgeError> {
        let mut change = proposal.proposed_change.clone();
        if let Some(obj) = change.as_object_mut() {
            obj.insert("auto_key".into(), json!(group.kind));
            obj.insert("generated_by".into(), json!(generated_by));
            obj.insert("observation_kind".into(), json!(group.kind));
        }
        self.storage.set_evolution_proposal_change(
            proposal.id.as_str(),
            &change.to_string(),
            now_millis(),
        )?;
        self.get_proposal(proposal.id.as_str())
    }
}
