//! Deterministic capability-based team selection (Forge 2.0 Batches 08/12).
//!
//! Phase A (semantic extraction of requirements from a request) stays with the
//! model/planner; Phase B (choosing a team from available agents) is pure Rust.
//! Selection uses hard filters, weighted scoring and an incremental set-cover
//! search, with a bounded exhaustive search that returns Pareto-like
//! alternatives (minimal / balanced / fastest).

use crate::agents::AgentRegistry;
use crate::teams::TeamService;
use forge_domain::*;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct AgentCandidate {
    pub agent_id: AgentId,
    pub revision: u64,
    pub display_name: String,
    pub capabilities: Vec<CapabilityBinding>,
    pub skills: Vec<String>,
    pub confidence: f32,
    pub historical_quality: f64,
    pub project_affinity: f64,
    pub context_reuse: f64,
    pub expected_cost: f64,
    pub expected_delay: f64,
}

impl AgentCandidate {
    pub fn from_revision(definition: &AgentDefinition, revision: &AgentRevision) -> Self {
        let confidence = if revision.capabilities.is_empty() {
            0.5
        } else {
            revision.capabilities.iter().map(|c| c.confidence).sum::<f32>() / revision.capabilities.len() as f32
        };
        let measured: Vec<f32> = revision
            .capabilities
            .iter()
            .filter_map(|c| c.measured_level)
            .collect();
        let historical_quality = if measured.is_empty() {
            0.5
        } else {
            measured.iter().map(|v| *v as f64).sum::<f64>() / measured.len() as f64
        };
        let expected_cost = match revision.model_policy.preferred_tier.to_ascii_lowercase().as_str() {
            "fast" | "cheap" | "small" => 0.3,
            "strong" | "reasoning" | "large" => 0.8,
            _ => 0.5,
        };
        Self {
            agent_id: definition.id.clone(),
            revision: revision.revision,
            display_name: revision.identity.name.clone(),
            capabilities: revision.capabilities.clone(),
            skills: revision.skills.all(),
            confidence,
            historical_quality,
            project_affinity: 0.5,
            context_reuse: 0.5,
            expected_cost,
            expected_delay: 0.5,
        }
    }

    pub fn capability_keys(&self) -> Vec<String> {
        self.capabilities.iter().map(|c| c.capability.clone()).collect()
    }
}

/// A capability requirement is satisfied by an exact key or a more specific
/// descendant key (`ui` is covered by `ui.layout`). A few root aliases map
/// common single-word requirements onto namespaced capabilities.
fn capability_covers(required: &str, offered: &str) -> bool {
    if required == offered {
        return true;
    }
    if let Some(prefix) = offered.strip_prefix(required) {
        if prefix.starts_with('.') {
            return true;
        }
    }
    let required = required.trim().to_ascii_lowercase();
    let offered = offered.trim().to_ascii_lowercase();
    match required.as_str() {
        "testing" => offered.contains(".testing") || offered.starts_with("test."),
        "review" => offered.ends_with(".review"),
        "implementation" => offered.ends_with(".implementation"),
        "design" => offered.starts_with("design."),
        "verification" => offered.contains("verification"),
        "language" => offered.starts_with("language."),
        "framework" => offered.starts_with("framework."),
        "platform" => offered.starts_with("platform."),
        "ui" => offered.starts_with("ui."),
        "engineering" => offered.starts_with("engineering."),
        "native" => offered.starts_with("native."),
        "analysis" => offered.starts_with("analysis."),
        _ => false,
    }
}

/// Highest level at which `candidate` satisfies `requirement`, or None when the
/// requirement is not covered at its minimum level.
pub fn satisfied_level(candidate: &AgentCandidate, requirement: &CapabilityRequirement) -> Option<f32> {
    let mut best: Option<f32> = None;
    for binding in &candidate.capabilities {
        if capability_covers(&requirement.capability, &binding.capability) {
            let level = binding.level();
            if level >= requirement.minimum_level {
                best = Some(best.map(|b| b.max(level)).unwrap_or(level));
            }
        }
    }
    best
}

fn total_importance(requirements: &[CapabilityRequirement]) -> f64 {
    requirements.iter().map(|r| r.importance.max(0.0) as f64).sum()
}

fn coverage(selected: &[&AgentCandidate], requirement: &CapabilityRequirement) -> Option<f32> {
    selected
        .iter()
        .filter_map(|c| satisfied_level(c, requirement))
        .fold(None, |acc, l| Some(acc.map(|a: f32| a.max(l)).unwrap_or(l)))
}

fn is_healthy_requirement(r: &CapabilityRequirement) -> bool {
    r.mandatory
}

fn uncovered_requirements(
    selected: &[&AgentCandidate],
    requirements: &[CapabilityRequirement],
) -> Vec<CapabilityRequirement> {
    requirements
        .iter()
        .filter(|r| coverage(selected, r).is_none())
        .cloned()
        .collect()
}

/// Normalized 0..1 quality of a selection: importance-weighted level achieved
/// across all requirements, tempered by the selected candidates' confidence.
fn selection_quality(selected: &[&AgentCandidate], requirements: &[CapabilityRequirement]) -> f64 {
    if selected.is_empty() {
        return 0.0;
    }
    let total = total_importance(requirements);
    let capability = if total <= 0.0 {
        0.0
    } else {
        requirements
            .iter()
            .filter_map(|r| {
                coverage(selected, r).map(|level| {
                    let ratio = if r.minimum_level > 0.0 {
                        (level / r.minimum_level).clamp(0.0, 1.0)
                    } else {
                        level.clamp(0.0, 1.0)
                    };
                    ratio as f64 * r.importance.max(0.0) as f64
                })
            })
            .sum::<f64>()
            / total
    };
    let mean_confidence = selected.iter().map(|c| c.confidence.clamp(0.0, 1.0) as f64).sum::<f64>()
        / selected.len() as f64;
    let mean_quality = selected.iter().map(|c| c.historical_quality.clamp(0.0, 1.0)).sum::<f64>()
        / selected.len() as f64;
    (capability * 0.7 + mean_confidence * 0.15 + mean_quality * 0.15).clamp(0.0, 1.0)
}

/// Simple makespan model: each requirement's estimated work is assigned to the
/// selected agent that satisfies it at the highest level; makespan is the
/// maximum per-agent load. Good enough to rank alternatives deterministically.
fn estimated_makespan_ms(selected: &[&AgentCandidate], requirements: &[CapabilityRequirement]) -> u64 {
    if selected.is_empty() {
        return 0;
    }
    let mut loads = vec![0u64; selected.len()];
    for requirement in requirements {
        if requirement.estimated_work_ms == 0 {
            continue;
        }
        let best = selected
            .iter()
            .enumerate()
            .filter_map(|(i, c)| satisfied_level(c, requirement).map(|level| (i, level)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((idx, _)) = best {
            loads[idx] = loads[idx].saturating_add(requirement.estimated_work_ms);
        }
    }
    loads.into_iter().max().unwrap_or(0)
}

fn estimated_cost(selected: &[&AgentCandidate]) -> f64 {
    selected.iter().map(|c| c.expected_cost.max(0.0)).sum()
}

fn candidate_score(candidate: &AgentCandidate, requirements: &[CapabilityRequirement], weights: &SelectionPolicy) -> f64 {
    let total = total_importance(requirements);
    let capability = if total <= 0.0 {
        0.0
    } else {
        requirements
            .iter()
            .filter_map(|r| {
                satisfied_level(candidate, r).map(|level| {
                    // Coverage above the minimum still contributes; max 1.
                    let normalized = if r.minimum_level > 0.0 {
                        (level / r.minimum_level).clamp(0.0, 1.0)
                    } else {
                        level.clamp(0.0, 1.0)
                    };
                    normalized as f64 * r.importance.max(0.0) as f64
                })
            })
            .sum::<f64>()
            / total
    };
    let mut score = weights.capability_weight as f64 * capability
        + weights.historical_quality_weight as f64 * candidate.historical_quality.clamp(0.0, 1.0)
        + weights.project_affinity_weight as f64 * candidate.project_affinity.clamp(0.0, 1.0)
        + weights.context_reuse_weight as f64 * candidate.context_reuse.clamp(0.0, 1.0)
        - weights.cost_weight as f64 * candidate.expected_cost.clamp(0.0, 1.0)
        - weights.delay_weight as f64 * candidate.expected_delay.clamp(0.0, 1.0);
    // Coordination cost grows with team size; applied by callers where relevant.
    score -= weights.coordination_weight as f64 * 0.0;
    score
}

fn marginal_gain(
    candidate: &AgentCandidate,
    remaining: &[CapabilityRequirement],
    weights: &SelectionPolicy,
    selected_so_far: usize,
) -> f64 {
    let total: f64 = remaining.iter().map(|r| r.importance.max(0.0) as f64).sum();
    if total <= 0.0 {
        return 0.0;
    }
    let mut gain = 0.0;
    let mut covered_any = false;
    for req in remaining {
        if let Some(level) = satisfied_level(candidate, req) {
            covered_any = true;
            let normalized = if req.minimum_level > 0.0 {
                (level / req.minimum_level).clamp(0.0, 1.0)
            } else {
                level.clamp(0.0, 1.0)
            };
            gain += normalized as f64 * req.importance.max(0.0) as f64;
        }
    }
    if !covered_any {
        return 0.0;
    }
    let capability_gain = gain / total;
    let coordination = (selected_so_far as f64) / 8.0;
    weights.capability_weight as f64 * capability_gain
        + weights.historical_quality_weight as f64 * candidate.historical_quality.clamp(0.0, 1.0)
        + weights.project_affinity_weight as f64 * candidate.project_affinity.clamp(0.0, 1.0)
        + weights.context_reuse_weight as f64 * candidate.context_reuse.clamp(0.0, 1.0)
        - weights.cost_weight as f64 * candidate.expected_cost.clamp(0.0, 1.0)
        - weights.delay_weight as f64 * candidate.expected_delay.clamp(0.0, 1.0)
        - weights.coordination_weight as f64 * coordination
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SelectionMetrics {
    pub quality: f64,
    pub makespan_ms: u64,
    pub cost: f64,
    pub score: f64,
}

fn selection_ids(pinned: &[&AgentCandidate], eligible: &[&AgentCandidate], indices: &[usize]) -> Vec<AgentId> {
    pinned
        .iter()
        .map(|c| c.agent_id.clone())
        .chain(indices.iter().map(|i| eligible[*i].agent_id.clone()))
        .collect()
}

fn evaluate_selection(
    selected: &[&AgentCandidate],
    requirements: &[CapabilityRequirement],
    mode: TeamSelectionMode,
) -> SelectionMetrics {
    let quality = selection_quality(selected, requirements);
    let makespan_ms = estimated_makespan_ms(selected, requirements);
    let cost = estimated_cost(selected);
    let size_penalty = 0.04 * selected.len() as f64;
    let score = match mode {
        TeamSelectionMode::Minimal => quality - size_penalty - 0.000000001 * makespan_ms as f64,
        TeamSelectionMode::Fastest => {
            // Lower makespan wins; quality breaks ties. Normalized to 0..1-ish.
            let duration_term = 1.0 / (1.0 + makespan_ms as f64 / 1000.0);
            quality * 0.4 + duration_term * 0.6 - size_penalty * 0.5
        }
        TeamSelectionMode::Balanced => {
            let duration_term = 1.0 / (1.0 + makespan_ms as f64 / 1000.0);
            quality * 0.6 + duration_term * 0.25 - cost * 0.05 - size_penalty
        }
    };
    SelectionMetrics { quality, makespan_ms, cost, score }
}

fn best_by_mode(combos: &[(Vec<usize>, SelectionMetrics)], mode: TeamSelectionMode) -> Option<(Vec<usize>, SelectionMetrics)> {
    combos
        .iter()
        .cloned()
        .max_by(|a, b| {
            let ordering = match mode {
                TeamSelectionMode::Minimal => a.0.len().cmp(&b.0.len()).reverse().then(
                    a.1.quality.total_cmp(&b.1.quality),
                ),
                TeamSelectionMode::Fastest => a
                    .1
                    .makespan_ms
                    .cmp(&b.1.makespan_ms)
                    .reverse()
                    .then(a.1.quality.total_cmp(&b.1.quality)),
                TeamSelectionMode::Balanced => a.1.score.total_cmp(&b.1.score),
            };
            ordering.then_with(|| b.0.cmp(&a.0))
        })
}

fn enumerate_combinations(
    eligible: &[&AgentCandidate],
    pinned: &[&AgentCandidate],
    requirements: &[CapabilityRequirement],
    budget: &SelectionBudget,
    mode: TeamSelectionMode,
) -> Vec<(Vec<usize>, SelectionMetrics)> {
    // Indices refer to `eligible`; pinned are separate and always included.
    let slots = budget.max_agents.saturating_sub(pinned.len());
    let any_mandatory = requirements.iter().any(|r| r.mandatory);
    let mut complete = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    fn visit(
        start: usize,
        slots_left: usize,
        eligible: &[&AgentCandidate],
        pinned: &[&AgentCandidate],
        requirements: &[CapabilityRequirement],
        any_mandatory: bool,
        mode: TeamSelectionMode,
        budget: &SelectionBudget,
        current: &mut Vec<usize>,
        out: &mut Vec<(Vec<usize>, SelectionMetrics)>,
    ) {
        let mut selected: Vec<&AgentCandidate> = pinned.to_vec();
        selected.extend(current.iter().map(|i| eligible[*i]));
        let mandatory_met = requirements
            .iter()
            .filter(|r| r.mandatory || !any_mandatory)
            .all(|r| coverage(&selected, r).is_some());
        let mut within_budget = true;
        let mut metrics = SelectionMetrics { quality: 0.0, makespan_ms: 0, cost: 0.0, score: 0.0 };
        if !selected.is_empty() && mandatory_met {
            metrics = evaluate_selection(&selected, requirements, mode);
            if let Some(max_cost) = budget.max_cost {
                if metrics.cost > max_cost + 1e-9 {
                    within_budget = false;
                }
            }
            if let Some(max_total_ms) = budget.max_total_ms {
                if metrics.makespan_ms > max_total_ms {
                    within_budget = false;
                }
            }
        }
        if !selected.is_empty() && mandatory_met && within_budget {
            let mut ordered = current.clone();
            ordered.sort_unstable();
            out.push((ordered, metrics));
        }
        if slots_left == 0 {
            return;
        }
        for i in start..eligible.len() {
            current.push(i);
            visit(i + 1, slots_left - 1, eligible, pinned, requirements, any_mandatory, mode, budget, current, out);
            current.pop();
        }
    }
    visit(0, slots, eligible, pinned, requirements, any_mandatory, mode, budget, &mut current, &mut complete);
    complete
}

/// Select a team from candidates. Pure and deterministic: same request and
/// candidates produce the same result.
pub fn select_team(
    requirements: &[CapabilityRequirement],
    pinned_ids: &[AgentId],
    excluded_ids: &[AgentId],
    budget: &SelectionBudget,
    mode: TeamSelectionMode,
    candidates: &[AgentCandidate],
    weights: &SelectionPolicy,
) -> Result<SelectionResult, ForgeError> {
    let max_agents = budget.max_agents.max(1);
    let by_id = |id: &AgentId| candidates.iter().find(|c| &c.agent_id == id);
    let excluded: HashSet<&AgentId> = excluded_ids.iter().collect();
    let mut pinned: Vec<&AgentCandidate> = Vec::new();
    for id in pinned_ids {
        if excluded.contains(id) {
            return Err(ForgeError::InvalidInput(format!(
                "agent '{id}' cannot be both pinned and excluded"
            )));
        }
        let candidate = by_id(id).ok_or_else(|| {
            ForgeError::InvalidInput(format!("pinned agent not available (archived or unknown): {id}"))
        })?;
        if !pinned.iter().any(|c| c.agent_id == *id) {
            pinned.push(candidate);
        }
    }
    if pinned.len() > max_agents {
        return Err(ForgeError::InvalidInput(format!(
            "{} pinned agents exceed max_agents={max_agents}",
            pinned.len()
        )));
    }
    if requirements.is_empty() {
        return Ok(SelectionResult {
            members: Vec::new(),
            uncovered: Vec::new(),
            complete: true,
            estimated_duration_ms: None,
            estimated_cost: None,
            confidence: 1.0,
            alternatives: Vec::new(),
            reasons: vec![SelectionReason {
                agent_id: None,
                code: "NO_REQUIREMENTS".into(),
                message: "no capability requirements were provided; no team was selected".into(),
            }],
        });
    }

    let mut eligible: Vec<&AgentCandidate> = candidates
        .iter()
        .filter(|c| !excluded.contains(&c.agent_id))
        .filter(|c| !pinned.iter().any(|p| p.agent_id == c.agent_id))
        .filter(|c| requirements.iter().any(|r| satisfied_level(c, r).is_some()))
        .collect();
    // Stable deterministic order: score desc, then agent id.
    eligible.sort_by(|a, b| {
        candidate_score(b, requirements, weights)
            .total_cmp(&candidate_score(a, requirements, weights))
            .then_with(|| a.agent_id.as_str().cmp(b.agent_id.as_str()))
    });

    // Greedy set-cover baseline over mandatory requirements (or all requirements
    // when the request only has optional ones).
    let any_mandatory = requirements.iter().any(|r| r.mandatory);
    let mut greedy: Vec<&AgentCandidate> = pinned.clone();
    let mut remaining: Vec<CapabilityRequirement> = requirements
        .iter()
        .filter(|r| (r.mandatory || !any_mandatory) && coverage(&greedy, r).is_none())
        .cloned()
        .collect();
    while !remaining.is_empty() && greedy.len() < max_agents {
        let best = eligible
            .iter()
            .filter(|c| !greedy.iter().any(|g| g.agent_id == c.agent_id))
            .filter(|c| {
                if let Some(max_cost) = budget.max_cost {
                    let current: f64 = greedy.iter().map(|g| g.expected_cost.max(0.0)).sum();
                    if current + c.expected_cost.max(0.0) > max_cost + 1e-9 {
                        return false;
                    }
                }
                if let Some(max_total_ms) = budget.max_total_ms {
                    let mut trial: Vec<&AgentCandidate> = greedy.clone();
                    trial.push(c);
                    if estimated_makespan_ms(&trial, requirements) > max_total_ms {
                        return false;
                    }
                }
                true
            })
            .map(|c| (*c, marginal_gain(c, &remaining, weights, greedy.len())))
            .filter(|(_, gain)| *gain > 0.0)
            .max_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then_with(|| candidate_score(a.0, requirements, weights).total_cmp(&candidate_score(b.0, requirements, weights)))
                    .then_with(|| b.0.agent_id.as_str().cmp(a.0.agent_id.as_str()))
            })
            .map(|(c, _)| c);
        let Some(candidate) = best else { break };
        greedy.push(candidate);
        remaining = requirements
            .iter()
            .filter(|r| (r.mandatory || !any_mandatory) && coverage(&greedy, r).is_none())
            .cloned()
            .collect();
    }
    let greedy_complete = requirements
        .iter()
        .filter(|r| r.mandatory || !any_mandatory)
        .all(|r| coverage(&greedy, r).is_some());
    let greedy_metrics = evaluate_selection(&greedy, requirements, mode);

    // Bounded exhaustive search when the candidate pool is small.
    let exhaustive_ok = eligible.len() <= 14 && max_agents <= 4;
    let mut exhaustive_combos: Vec<(Vec<usize>, SelectionMetrics)> = Vec::new();
    let mut exhausted_solution: Option<(Vec<AgentId>, SelectionMetrics)> = None;
    if exhaustive_ok {
        exhaustive_combos = enumerate_combinations(&eligible, &pinned, requirements, budget, mode);
        if let Some((indices, metrics)) = best_by_mode(&exhaustive_combos, mode) {
            exhausted_solution = Some((selection_ids(&pinned, &eligible, &indices), metrics));
        }
    }

    let (selected_ids, metrics, used_exhaustive) = match exhausted_solution {
        Some((ids, metrics)) => (ids, metrics, true),
        None => (
            greedy.iter().map(|c| c.agent_id.clone()).collect::<Vec<_>>(),
            greedy_metrics.clone(),
            false,
        ),
    };
    let selected_candidates: Vec<&AgentCandidate> = selected_ids
        .iter()
        .filter_map(|id| candidates.iter().find(|c| &c.agent_id == id))
        .collect();
    let uncovered = uncovered_requirements(&selected_candidates, requirements);
    let required_uncovered = uncovered.iter().any(|r| r.mandatory || !any_mandatory);
    let complete = !required_uncovered && !selected_candidates.is_empty();
    let _ = greedy_complete;

    let mut members = Vec::new();
    for candidate in &selected_candidates {
        let score = candidate_score(candidate, requirements, weights);
        let mut reasons = Vec::new();
        if pinned.iter().any(|p| p.agent_id == candidate.agent_id) {
            reasons.push("pinned by user".to_string());
        }
        for req in requirements {
            if let Some(level) = satisfied_level(candidate, req) {
                reasons.push(format!("covers {} (level {:.2})", req.capability, level));
            }
        }
        if reasons.is_empty() && !requirements.is_empty() {
            reasons.push("selected for team budget".into());
        }
        members.push(SelectedAgent {
            agent_id: candidate.agent_id.clone(),
            agent_revision: candidate.revision,
            display_name: candidate.display_name.clone(),
            score,
            capabilities: candidate.capability_keys(),
            reasons,
        });
    }

    let confidence = if selected_candidates.is_empty() {
        0.0
    } else {
        (selected_candidates.iter().map(|c| c.confidence.clamp(0.0, 1.0)).sum::<f32>()
            / selected_candidates.len() as f32)
            .clamp(0.0, 1.0)
    };

    let mut reasons: Vec<SelectionReason> = Vec::new();
    if used_exhaustive {
        reasons.push(SelectionReason {
            agent_id: None,
            code: "EXHAUSTIVE_SEARCH".into(),
            message: format!(
                "evaluated bounded combinations of {} eligible agents for mode {}",
                eligible.len(),
                match mode {
                    TeamSelectionMode::Minimal => "minimal",
                    TeamSelectionMode::Balanced => "balanced",
                    TeamSelectionMode::Fastest => "fastest",
                }
            ),
        });
    } else if !eligible.is_empty() {
        reasons.push(SelectionReason {
            agent_id: None,
            code: "GREEDY_SET_COVER".into(),
            message: "selected agents incrementally by marginal gain over uncovered requirements".into(),
        });
    }
    for member in &pinned {
        reasons.push(SelectionReason {
            agent_id: Some(member.agent_id.clone()),
            code: "PINNED".into(),
            message: format!("{} is pinned and was included regardless of score", member.display_name),
        });
    }
    for req in &uncovered {
        reasons.push(SelectionReason {
            agent_id: None,
            code: if req.mandatory { "UNCOVERED_MANDATORY" } else { "UNCOVERED_OPTIONAL" }.into(),
            message: format!(
                "capability '{}' (minimum level {:.2}) is not covered by the selected team",
                req.capability, req.minimum_level
            ),
        });
    }
    if complete && uncovered.is_empty() {
        reasons.push(SelectionReason {
            agent_id: None,
            code: "COMPLETE".into(),
            message: "all mandatory and optional requirements are covered".into(),
        });
    } else if complete {
        reasons.push(SelectionReason {
            agent_id: None,
            code: "COMPLETE_MANDATORY".into(),
            message: "all mandatory requirements are covered; optional requirements remain uncovered".into(),
        });
    }

    let alternatives = if exhaustive_ok && !exhaustive_combos.is_empty() {
        let mut alts: Vec<TeamAlternative> = Vec::new();
        for (label, alt_mode) in [
            ("minimal", TeamSelectionMode::Minimal),
            ("balanced", TeamSelectionMode::Balanced),
            ("fastest", TeamSelectionMode::Fastest),
        ] {
            let ranked: Vec<(Vec<usize>, SelectionMetrics)> = exhaustive_combos
                .iter()
                .map(|(indices, _)| {
                    let selected: Vec<&AgentCandidate> = pinned
                        .iter()
                        .cloned()
                        .chain(indices.iter().map(|i| eligible[*i]))
                        .collect();
                    (indices.clone(), evaluate_selection(&selected, requirements, alt_mode))
                })
                .collect();
            if let Some((indices, m)) = best_by_mode(&ranked, alt_mode) {
                let ids = selection_ids(&pinned, &eligible, &indices);
                if !alts.iter().any(|a| a.members == ids) {
                    alts.push(TeamAlternative {
                        label: label.into(),
                        members: ids,
                        estimated_quality: m.quality,
                        estimated_makespan_ms: m.makespan_ms,
                        estimated_cost: m.cost,
                        score: m.score,
                    });
                }
            }
        }
        alts
    } else {
        Vec::new()
    };

    let has_work_estimate = requirements.iter().any(|r| r.estimated_work_ms > 0);
    Ok(SelectionResult {
        members,
        uncovered,
        complete,
        estimated_duration_ms: if has_work_estimate { Some(metrics.makespan_ms) } else { None },
        estimated_cost: if selected_candidates.is_empty() { None } else { Some(metrics.cost) },
        confidence,
        alternatives,
        reasons,
    })
}

pub fn default_weights() -> SelectionPolicy {
    SelectionPolicy::default()
}

pub fn candidate_from_agent(definition: &AgentDefinition, revision: &AgentRevision) -> AgentCandidate {
    AgentCandidate::from_revision(definition, revision)
}

impl TeamService {
    /// Load active agents as candidates and run deterministic selection.
    pub fn recommend(
        &self,
        requirements: &[CapabilityRequirement],
        pinned: &[String],
        excluded: &[String],
        budget: SelectionBudget,
        mode: TeamSelectionMode,
        weights: &SelectionPolicy,
    ) -> Result<SelectionResult, ForgeError> {
        let registry = AgentRegistry::new(self.storage().clone());
        let mut candidates = Vec::new();
        for definition in registry.list(false)? {
            let revision = registry.revision(definition.id.as_str(), definition.active_revision)?;
            candidates.push(AgentCandidate::from_revision(&definition, &revision));
        }
        let resolve = |raw: &str| -> Result<AgentId, ForgeError> {
            let def = registry.get(raw.trim())?;
            Ok(def.id)
        };
        let pinned_ids: Vec<AgentId> = pinned.iter().map(|s| resolve(s)).collect::<Result<_, _>>()?;
        let mut excluded_ids = Vec::new();
        for raw in excluded {
            if let Ok(def) = registry.get(raw.trim()) {
                excluded_ids.push(def.id);
            } else {
                excluded_ids.push(AgentId::from(raw.trim()));
            }
        }
        select_team(requirements, &pinned_ids, &excluded_ids, &budget, mode, &candidates, weights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn candidate(id: &str, caps: &[(&str, f32)], quality: f64, cost: f64, _tier: &str) -> AgentCandidate {
        AgentCandidate {
            agent_id: AgentId::from(id),
            revision: 1,
            display_name: id.to_string(),
            capabilities: caps
                .iter()
                .map(|(cap, level)| CapabilityBinding {
                    capability: (*cap).to_string(),
                    declared_level: Some(*level),
                    measured_level: None,
                    confidence: 0.8,
                    evaluation_count: 0,
                    evidence: vec![],
                })
                .collect(),
            skills: vec![],
            confidence: 0.8,
            historical_quality: quality,
            project_affinity: 0.5,
            context_reuse: 0.5,
            expected_cost: cost,
            expected_delay: 0.5,
        }
    }

    fn req(cap: &str, level: f32, mandatory: bool) -> CapabilityRequirement {
        CapabilityRequirement {
            capability: cap.into(),
            minimum_level: level,
            importance: 1.0,
            mandatory,
            estimated_work_ms: 1000,
        }
    }

    #[test]
    fn complementary_agents_cover_frontend_and_backend() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0), ("engineering.implementation", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("framework.nsh", 1.0), ("ui.layout", 1.0), ("ui.reactive", 1.0)], 0.8, 0.6, "strong"),
            candidate("qa", &[("engineering.testing", 1.0)], 0.6, 0.3, "fast"),
        ];
        let requirements = vec![
            req("language.rust", 0.7, true),
            req("ui.layout", 0.7, true),
        ];
        let result = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: None, max_total_ms: None },
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert!(result.uncovered.is_empty());
        let ids: Vec<&str> = result.members.iter().map(|m| m.agent_id.as_str()).collect();
        assert!(ids.contains(&"rust"));
        assert!(ids.contains(&"nsh"));
        assert!(!ids.contains(&"qa"));
        assert_eq!(result.members.len(), 2);
        assert!(!result.alternatives.is_empty());
    }

    #[test]
    fn pinned_and_excluded_are_respected_and_incomplete_is_reported() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.6, "strong"),
        ];
        let requirements = vec![req("language.rust", 0.5, true), req("ui.layout", 0.5, true)];
        let pinned = vec![AgentId::from("rust")];
        let result = select_team(
            &requirements,
            &pinned,
            &[],
            &SelectionBudget::default(),
            TeamSelectionMode::Minimal,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert!(result.members.iter().any(|m| m.agent_id.as_str() == "rust"));

        let excluded = vec![AgentId::from("nsh")];
        let result = select_team(
            &requirements,
            &[],
            &excluded,
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(!result.complete);
        assert_eq!(result.uncovered.len(), 1);
        assert_eq!(result.uncovered[0].capability, "ui.layout");
        assert!(result.members.iter().all(|m| m.agent_id.as_str() != "nsh"));

        let err = select_team(
            &requirements,
            &pinned,
            &pinned,
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("pinned and excluded"));
    }

    #[test]
    fn simple_requirement_selects_minimal_single_agent_not_whole_team() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0), ("engineering.testing", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.6, "strong"),
        ];
        let requirements = vec![req("language.rust", 0.8, true)];
        let result = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: None, max_total_ms: None },
            TeamSelectionMode::Minimal,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert_eq!(result.members.len(), 1);
        assert_eq!(result.members[0].agent_id.as_str(), "rust");
        // balanced mode should also not pad the team
        let balanced = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert_eq!(balanced.members.len(), 1);
    }

    #[test]
    fn max_agents_and_cost_budget_prevent_over_budget_teams() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.6, "strong"),
        ];
        let requirements = vec![req("language.rust", 0.5, true), req("ui.layout", 0.5, true)];
        let capped_agents = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 1, max_cost: None, max_total_ms: None },
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(!capped_agents.complete);
        assert_eq!(capped_agents.members.len(), 1);
        assert_eq!(capped_agents.uncovered.len(), 1);

        let capped_cost = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: Some(0.8), max_total_ms: None },
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(!capped_cost.complete);

        let enough_budget = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: Some(1.0), max_total_ms: Some(5000) },
            TeamSelectionMode::Fastest,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(enough_budget.complete);
        assert_eq!(enough_budget.members.len(), 2);
        assert_eq!(enough_budget.estimated_duration_ms, Some(1000));
    }

    #[test]
    fn optional_only_requirements_still_select_covering_agents() {
        let candidates = vec![candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.5, "standard")];
        let requirements = vec![req("ui.layout", 0.5, false)];
        let result = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert_eq!(result.members.len(), 1);
        assert_eq!(result.members[0].agent_id.as_str(), "nsh");
    }

    #[test]
    fn capability_hierarchy_and_minimum_level_are_enforced() {
        let nsh = candidate("nsh", &[("ui.layout", 0.7), ("platform.ios", 0.9)], 0.8, 0.5, "standard");
        assert!(satisfied_level(&nsh, &req("ui", 0.5, true)).is_some());
        assert!(satisfied_level(&nsh, &req("ui.layout", 0.6, true)).is_some());
        assert!(satisfied_level(&nsh, &req("ui.layout", 0.9, true)).is_none());
        assert!(satisfied_level(&nsh, &req("platform", 0.8, true)).is_some());
        assert!(satisfied_level(&nsh, &req("language.rust", 0.1, true)).is_none());
    }

    #[test]
    fn service_recommend_reads_registered_agents() {
        let dir = std::env::temp_dir().join(format!(
            "forge-select-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Arc::new(forge_store::Storage::open(dir.join("forge.db")).unwrap());
        AgentRegistry::new(storage.clone()).ensure_builtins().unwrap();
        let service = TeamService::new(storage);
        let requirements = vec![
            req("framework.nsh", 0.5, true),
            req("language.rust", 0.5, true),
            req("engineering.performance", 0.5, true),
        ];
        let result = service
            .recommend(
                &requirements,
                &[],
                &[],
                SelectionBudget { max_agents: 3, max_cost: None, max_total_ms: None },
                TeamSelectionMode::Balanced,
                &default_weights(),
            )
            .unwrap();
        assert!(result.complete);
        let ids: Vec<&str> = result.members.iter().map(|m| m.agent_id.as_str()).collect();
        assert!(ids.contains(&"builtin:nsh-engineer"));
        assert!(ids.contains(&"builtin:rust-engineer"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
