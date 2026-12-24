//! Autonomous evolution cycle: aggregate opportunity groups → proposal drafts.
//! Deterministic rules are the fallback; a model planner (LLM) can supply the
//! same `ProposalDraft` shape via `auto_evolve_with_drafts` / `draft_inputs`.

use super::*;

/// Cooldown before a rejected / inconclusive / rolled-back auto proposal's kind
/// may be proposed again — earlier when fresh observations recur.
pub const REPROPOSE_COOLDOWN_MS: i64 = 3 * 24 * 60 * 60 * 1000;

/// Pure cooldown gate: inside the cooldown window the kind is blocked unless
/// at least `min_new_obs` fresh observations arrived after the last attempt.
pub fn cooldown_blocks(
    last_at: i64,
    now: i64,
    new_obs: u32,
    min_new_obs: u32,
    cooldown_ms: i64,
) -> bool {
    now.saturating_sub(last_at) < cooldown_ms && new_obs < min_new_obs
}

fn scope_group_key(project_id: &str, kind: &str) -> String {
    let pid = project_id.trim();
    if pid.is_empty() || pid == "global" {
        format!("global|{kind}")
    } else {
        format!("project:{pid}|{kind}")
    }
}

fn key_observation_kind(key: &str) -> &str {
    key.rsplit('|').next().unwrap_or(key)
}

fn proposal_group_key(p: &forge_domain::EvolutionProposal) -> Option<String> {
    let key = p
        .proposed_change
        .get("auto_key")
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if key.is_empty() {
        return None;
    }
    if key.contains('|') {
        return Some(key);
    }
    let pid = p
        .proposed_change
        .get("project_scope_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    Some(scope_group_key(pid, &key))
}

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
    pub project_id: String,
    pub key: String,
    pub opportunity_ids: Vec<String>,
    pub top: ImprovementOpportunity,
    pub occurrences: u32,
    pub distinct_runs: u32,
    pub confidence: f32,
    pub revised_from: Option<String>,
}

struct DedupeIndex {
    active: BTreeSet<String>,
    cooldown: BTreeMap<String, String>,
    previous_non_active: BTreeMap<String, String>,
}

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

fn deterministic_draft(group: &OpenGroup, evidence: &[Value]) -> ProposalDraft {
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

fn skill_manifest(skill_id: &str) -> String {
    format!(
        "id = \"{skill_id}\"\nversion = \"1.0.0\"\ncategory = \"evolution\"\nphases = [\"chat\", \"implement\"]\nrequires_tools = []\nmax_context_tokens = 600\nmanual = false\n"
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
    pub fn auto_evolve(
        &self,
        policy: &AutoEvolutionPolicy,
    ) -> Result<AutoEvolutionReport, ForgeError> {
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
    pub fn draft_inputs(
        &self,
        policy: &AutoEvolutionPolicy,
    ) -> Result<Vec<ProposalDraftInput>, ForgeError> {
        self.draft_inputs_for_project(policy, None)
    }

    /// Draft inputs limited to one project's opportunities when `project_id`
    /// is provided (None = all projects). Evidence samples follow the scope.
    pub fn draft_inputs_for_project(
        &self,
        policy: &AutoEvolutionPolicy,
        project_id: Option<&str>,
    ) -> Result<Vec<ProposalDraftInput>, ForgeError> {
        let pid_filter = project_id.map(str::trim).filter(|s| !s.is_empty());
        let opportunities = self.list_opportunities(1000)?;
        let dedupe = self.dedupe_index(policy)?;
        let open: Vec<&ImprovementOpportunity> = opportunities
            .iter()
            .filter(|o| {
                pid_filter.map(|pid| o.project_id == pid).unwrap_or(true)
                    && (o.status == OpportunityStatus::Open
                        || (o.status == OpportunityStatus::Accepted
                            && !dedupe
                                .active
                                .contains(&scope_group_key(&o.project_id, &o.observation_kind))))
            })
            .collect();
        let (groups, _) = self.select_auto_groups(&open, policy, &dedupe);
        Ok(groups
            .into_iter()
            .map(|group| {
                let kind = ObservationKind::parse(&group.kind);
                ProposalDraftInput {
                    suggested_target_kind: kind
                        .map(|k| default_target_for_kind(k).as_str().to_string())
                        .unwrap_or_else(|| "knowledge".into()),
                    evidence: self.group_evidence_for(&group.kind, &group.project_id),
                    project_id: group.project_id.clone(),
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
    /// `policy.max_proposals` proposals. Groups with an active proposal are
    /// deduplicated; rejected/inconclusive/rolled-back kinds re-enter after a
    /// cooldown or enough fresh observations.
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
        let dedupe = self.dedupe_index(policy)?;
        let open: Vec<&ImprovementOpportunity> = opportunities
            .iter()
            .filter(|o| {
                o.status == OpportunityStatus::Open
                    || (o.status == OpportunityStatus::Accepted
                        && !dedupe
                            .active
                            .contains(&scope_group_key(&o.project_id, &o.observation_kind)))
            })
            .collect();
        let (candidates, skip_reasons) = self.select_auto_groups(&open, policy, &dedupe);
        let skipped_kinds: Vec<String> = skip_reasons.iter().map(|s| s.kind.clone()).collect();
        let mut created_proposals = Vec::new();
        let mut used_drafts: Vec<usize> = Vec::new();
        for group in candidates {
            let draft_idx = drafts
                .iter()
                .enumerate()
                .find(|(idx, d)| !used_drafts.contains(idx) && d.observation_kind == group.kind)
                .map(|(idx, _)| idx);
            if let Some(idx) = draft_idx {
                used_drafts.push(idx);
            }
            let draft = draft_idx.map(|idx| drafts[idx].clone());
            let evidence = self.group_evidence_for(&group.kind, &group.project_id);
            let proposal = match draft {
                Some(draft) => match self.create_from_draft(&group, &draft) {
                    Ok(proposal) => proposal,
                    Err(_) => {
                        self.create_from_draft(&group, &deterministic_draft(&group, &evidence))?
                    }
                },
                None => self.create_from_draft(&group, &deterministic_draft(&group, &evidence))?,
            };
            let now = now_millis();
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
            skip_reasons,
        })
    }

    fn dedupe_index(&self, policy: &AutoEvolutionPolicy) -> Result<DedupeIndex, ForgeError> {
        let proposals = self
            .storage
            .list_evolution_proposals(1_000)?
            .into_iter()
            .collect::<Vec<_>>();
        let now = now_millis();
        let min_new_obs = policy.min_occurrences.max(2);
        let mut by_kind: BTreeMap<String, Vec<&forge_domain::EvolutionProposal>> = BTreeMap::new();
        for p in &proposals {
            if let Some(key) = proposal_group_key(p) {
                by_kind.entry(key).or_default().push(p);
            }
        }
        let mut index = DedupeIndex {
            active: BTreeSet::new(),
            cooldown: BTreeMap::new(),
            previous_non_active: BTreeMap::new(),
        };
        for (kind, list) in by_kind {
            let has_active = list.iter().any(|p| {
                matches!(
                    p.status.as_str(),
                    "proposed"
                        | "candidate"
                        | "experimenting"
                        | "eligible"
                        | "awaiting_approval"
                        | "promoted"
                )
            });
            if has_active {
                index.active.insert(kind);
                continue;
            }
            if let Some(latest) = list.iter().max_by_key(|p| p.updated_at) {
                let obs_kind = key_observation_kind(&kind);
                let group_pid = kind
                    .strip_prefix("project:")
                    .and_then(|rest| rest.split('|').next())
                    .unwrap_or("");
                let parsed = ObservationKind::parse(obs_kind);
                let new_obs = self
                    .storage
                    .list_observations(None, parsed, 2_000)?
                    .into_iter()
                    .filter(|o| {
                        o.created_at > latest.updated_at
                            && (group_pid.is_empty()
                                || self.obs_project_id(o).as_deref() == Some(group_pid))
                    })
                    .count() as u32;
                if cooldown_blocks(
                    latest.updated_at,
                    now,
                    new_obs,
                    min_new_obs,
                    REPROPOSE_COOLDOWN_MS,
                ) {
                    let hours = now.saturating_sub(latest.updated_at).max(0) / 3_600_000;
                    index.cooldown.insert(
                        kind.clone(),
                        format!(
                            "上次同类提案为「{}」：冷却期内暂不重复生成（已过 {hours}h；满 72h 或新增 {min_new_obs} 条同类观测后自动重提）",
                            latest.status
                        ),
                    );
                }
                index
                    .previous_non_active
                    .insert(kind, latest.id.as_str().to_string());
            }
        }
        Ok(index)
    }

    fn select_auto_groups(
        &self,
        open: &[&ImprovementOpportunity],
        policy: &AutoEvolutionPolicy,
        dedupe: &DedupeIndex,
    ) -> (Vec<OpenGroup>, Vec<ProposalSkipReason>) {
        let mut groups: BTreeMap<String, OpenGroup> = BTreeMap::new();
        for opp in open {
            let group_key = scope_group_key(&opp.project_id, &opp.observation_kind);
            let revised_from = dedupe.previous_non_active.get(&group_key).cloned();
            let entry = groups
                .entry(group_key.clone())
                .or_insert_with(|| OpenGroup {
                    category: opp.category.clone(),
                    kind: opp.observation_kind.clone(),
                    project_id: opp.project_id.clone(),
                    key: group_key.clone(),
                    opportunity_ids: Vec::new(),
                    top: (*opp).clone(),
                    occurrences: 0,
                    distinct_runs: 0,
                    confidence: 0.0,
                    revised_from,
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
        let mut skip_reasons: Vec<ProposalSkipReason> = Vec::new();
        for group in groups.into_values() {
            if dedupe.active.contains(&group.key) {
                skip_reasons.push(ProposalSkipReason {
                    kind: group.kind.clone(),
                    reason: "active_proposal".into(),
                    detail: if group.project_id.is_empty() {
                        "已有待审或已生效的同类提案（先处理该提案再生成新的）".into()
                    } else {
                        format!(
                            "该项目已有待审或已生效的同类提案（项目 {}）",
                            group.project_id
                        )
                    },
                });
                continue;
            }
            if let Some(detail) = dedupe.cooldown.get(&group.key) {
                skip_reasons.push(ProposalSkipReason {
                    kind: group.kind.clone(),
                    reason: "cooldown".into(),
                    detail: detail.clone(),
                });
                continue;
            }
            let passes = group.occurrences >= policy.min_occurrences
                && group.confidence >= policy.min_confidence;
            if !passes {
                skip_reasons.push(ProposalSkipReason {
                    kind: group.kind.clone(),
                    reason: "below_threshold".into(),
                    detail: format!(
                        "观测 {} 次（阈值 ≥{}）/ 置信 {:.2}（阈值 ≥{:.2}）未达标",
                        group.occurrences,
                        policy.min_occurrences,
                        group.confidence,
                        policy.min_confidence
                    ),
                });
                continue;
            }
            candidates.push(group);
        }
        candidates.sort_by(|a, b| {
            let left = b.occurrences as f32 * b.confidence;
            let right = a.occurrences as f32 * a.confidence;
            left.partial_cmp(&right)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let limit = policy.max_proposals.max(1);
        if candidates.len() > limit {
            for dropped in candidates.drain(limit..) {
                skip_reasons.push(ProposalSkipReason {
                    kind: dropped.kind.clone(),
                    reason: "batch_limit".into(),
                    detail: format!("单轮最多生成 {limit} 个提案，其余高优先级组下轮处理"),
                });
            }
        }
        (candidates, skip_reasons)
    }

    fn obs_project_id(&self, observation: &forge_domain::Observation) -> Option<String> {
        if let Some(pid) = observation
            .context
            .get("project_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && *s != "global")
        {
            return Some(pid.to_string());
        }
        self.storage
            .get_run(observation.run_id.as_str())
            .ok()
            .flatten()
            .map(|run| run.project_id.as_str().to_string())
    }

    /// Sample the most recent distinct observation subjects for a kind so a
    /// planner can draft a specific proposal instead of a generic template.
    fn group_evidence_for(&self, kind: &str, project_id: &str) -> Vec<Value> {
        let parsed = ObservationKind::parse(kind);
        let observations = self
            .storage
            .list_observations(None, parsed, 200)
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for observation in observations.into_iter().rev() {
            if !project_id.trim().is_empty()
                && self.obs_project_id(&observation).as_deref() != Some(project_id.trim())
            {
                continue;
            }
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
        let hypothesis = clean_text(&draft.hypothesis, MAX_HYPOTHESIS).unwrap_or_else(|| {
            format!(
                "{} 类观测在 {} 次运行中累计出现 {} 次（置信度 {:.2}）。",
                group.kind, group.distinct_runs, group.occurrences, group.confidence
            )
        });
        let generated_by = draft.generated_by.as_deref().unwrap_or("rule");
        let proposal = match target {
            EvolutionTargetKind::Knowledge => {
                let rule = clean_text(&draft.rule, MAX_RULE).ok_or_else(|| {
                    ForgeError::InvalidInput("knowledge draft requires rule".into())
                })?;
                let mut scope = json!({
                    "category": group.category,
                    "observation_kind": group.kind,
                    "opportunities": group.opportunity_ids,
                    "occurrences": group.occurrences,
                    "distinct_runs": group.distinct_runs,
                });
                if !group.project_id.is_empty() {
                    scope["projectId"] = json!(group.project_id);
                } else {
                    scope["projectId"] = json!("global");
                }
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
                let body = match draft
                    .content
                    .as_deref()
                    .and_then(|c| clean_text(c, MAX_SKILL_CONTENT))
                {
                    Some(content) => content,
                    None => rule,
                };
                let content = skill_document(&skill_id, &title, &body);
                let manifest = skill_manifest(&skill_id);
                let pid = if group.project_id.is_empty() {
                    None
                } else {
                    Some(group.project_id.as_str())
                };
                self.create_skill_candidate_in_scope(
                    Some(group.top.id.as_str()),
                    &skill_id,
                    &content,
                    Some(&manifest),
                    &hypothesis,
                    pid,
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
                let team_id = draft.target_id.clone().ok_or_else(|| {
                    ForgeError::InvalidInput("team draft requires target_id".into())
                })?;
                let mutation = draft.mutation.clone().ok_or_else(|| {
                    ForgeError::InvalidInput("team draft requires mutation".into())
                })?;
                self.create_team_candidate(
                    Some(group.top.id.as_str()),
                    &team_id,
                    &hypothesis,
                    &mutation,
                )?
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
                let target_id = match target {
                    EvolutionTargetKind::ContextPolicy
                    | EvolutionTargetKind::Workflow
                    | EvolutionTargetKind::Provider
                    | EvolutionTargetKind::RuntimeComponent => "global".to_string(),
                    _ => draft
                        .target_id
                        .clone()
                        .unwrap_or_else(|| "global".to_string()),
                };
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
            obj.insert(
                "project_scope_id".into(),
                json!(if group.project_id.is_empty() {
                    "global"
                } else {
                    group.project_id.as_str()
                }),
            );
            obj.insert(
                "scope_preference".into(),
                json!(
                    if project_bindable(proposal.target_kind) && !group.project_id.is_empty() {
                        "project"
                    } else {
                        "global"
                    }
                ),
            );
            if let Some(prev) = &group.revised_from {
                obj.insert("revised_from".into(), json!(prev));
            }
        }
        self.storage.set_evolution_proposal_change(
            proposal.id.as_str(),
            &change.to_string(),
            now_millis(),
        )?;
        self.get_proposal(proposal.id.as_str())
    }
}
