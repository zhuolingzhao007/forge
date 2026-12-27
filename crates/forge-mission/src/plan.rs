use super::events::{MissionEvent, PlanProposal, TaskCard};
use super::guard;
use super::scheduler;
use super::state::MissionState;

#[derive(Debug, Clone)]
pub struct PlanEdit {
    pub supersede: Vec<String>,
    pub emit_tasks: Vec<TaskCard>,
    pub proposed_cards: Vec<TaskCard>,
}

fn active_cards(state: &MissionState) -> Vec<&TaskCard> {
    state
        .tasks
        .iter()
        .filter(|t| !matches!(t.status.as_str(), "stale" | "superseded"))
        .map(|t| &t.card)
        .collect()
}

pub fn evaluate_plan_proposal(state: &MissionState, proposal: &PlanProposal) -> Result<PlanEdit, String> {
    let active: Vec<&TaskCard> = active_cards(state);
    let mut supersede: Vec<String> = proposal.supersede.clone();
    if let Some(t) = &proposal.target {
        if matches!(proposal.kind.as_str(), "split_task" | "remove_task") && !supersede.contains(t) {
            supersede.push(t.clone());
        }
    }
    for sid in &supersede {
        if let Some(task) = state.tasks.iter().find(|t| &t.id == sid) {
            if task.status == "superseded" {
                continue;
            }
            let active_attempt = state.attempts.iter().any(|a| {
                a.task_id.as_deref() == Some(sid.as_str())
                    && matches!(a.status.as_str(), "queued" | "running" | "takeover" | "submitted")
            });
            if matches!(task.status.as_str(), "running" | "verifying" | "merged") || active_attempt {
                return Err(format!("task {sid} is active or merged; cannot supersede"));
            }
        }
    }
    let mut cards: Vec<TaskCard> = active
        .iter()
        .filter(|c| !supersede.contains(&c.id))
        .map(|c| (*c).clone())
        .collect();
    let mut emit_tasks: Vec<TaskCard> = Vec::new();
    match proposal.kind.as_str() {
        "add_task" | "split_task" => {
            if proposal.kind == "split_task" {
                let target = proposal
                    .target
                    .as_deref()
                    .ok_or_else(|| "split_task requires target".to_string())?;
                if !active.iter().any(|t| t.id == target) {
                    return Err(format!("unknown target task: {target}"));
                }
            }
            if proposal.tasks.is_empty() {
                return Err("proposal has no tasks to add".to_string());
            }
            for task in &proposal.tasks {
                if cards.iter().any(|c| c.id == task.id) {
                    return Err(format!("duplicate task id: {}", task.id));
                }
                cards.push(task.clone());
                emit_tasks.push(task.clone());
            }
        }
        "remove_task" => {
            if supersede.is_empty() {
                return Err("remove_task requires target or supersede".to_string());
            }
        }
        "change_scope" => {
            let target = proposal
                .target
                .as_deref()
                .ok_or_else(|| "change_scope requires target".to_string())?;
            let new_scope = proposal
                .scope
                .clone()
                .ok_or_else(|| "change_scope requires scope".to_string())?;
            let task = cards
                .iter_mut()
                .find(|c| c.id == target)
                .ok_or_else(|| format!("unknown target task: {target}"))?;
            task.write_scope = new_scope;
            emit_tasks.push(task.clone());
        }
        "change_deps" => {
            let target = proposal
                .target
                .as_deref()
                .ok_or_else(|| "change_deps requires target".to_string())?;
            let deps = proposal
                .depends_on
                .clone()
                .ok_or_else(|| "change_deps requires dependsOn".to_string())?;
            let task = cards
                .iter_mut()
                .find(|c| c.id == target)
                .ok_or_else(|| format!("unknown target task: {target}"))?;
            task.depends_on = deps;
            emit_tasks.push(task.clone());
        }
        other => return Err(format!("unsupported plan proposal kind: {other}")),
    }
    // TaskAdded replaces the task and resets it to ready/blocked. Recheck even
    // on approval: the worker may have submitted after the proposal was opened.
    for task in &emit_tasks {
        if state
            .attempts
            .iter()
            .any(|a| a.pending_merge() && a.task_id.as_ref() == Some(&task.id))
        {
            return Err(format!("task {} has a pending workspace merge", task.id));
        }
    }
    if !cards.is_empty() {
        let locked = scheduler::locked_patterns(state);
        scheduler::validate_plan(&cards, &[], &locked)?;
    }
    Ok(PlanEdit {
        supersede,
        emit_tasks,
        proposed_cards: cards,
    })
}

fn risk_rank(r: &str) -> u8 {
    match r {
        "high" => 2,
        "medium" => 1,
        _ => 0,
    }
}

fn est_cost(c: &TaskCard) -> f64 {
    c.est.get("costUsd").and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn est_tokens(c: &TaskCard) -> f64 {
    c.est
        .get("tokens")
        .and_then(|v| v.as_i64())
        .map(|v| v as f64)
        .unwrap_or(20_000.0)
}

pub fn auto_approve(state: &MissionState, edit: &PlanEdit) -> bool {
    if state.autonomy < 2 {
        return false;
    }
    let current = active_cards(state);
    let removed: Vec<&&TaskCard> = current.iter().filter(|c| edit.supersede.contains(&c.id)).collect();
    if removed.iter().any(|c| !c.ac_ids.is_empty()) {
        return false;
    }
    if edit.emit_tasks.iter().any(|c| !c.ac_ids.is_empty()) {
        return false;
    }
    if let Some(allowed) = state.policy.get("allowedWriteScopes").and_then(|v| v.as_array()) {
        let allowed: Vec<String> = allowed
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if !allowed.is_empty() {
            for card in &edit.emit_tasks {
                if card.write_scope.is_empty() {
                    return false;
                }
                for pat in &card.write_scope {
                    if !allowed.iter().any(|a| guard::glob_match(a, pat)) {
                        return false;
                    }
                }
            }
        }
    }
    let before_risk = current.iter().map(|c| risk_rank(&c.risk)).max().unwrap_or(0);
    let after_risk = edit
        .proposed_cards
        .iter()
        .map(|c| risk_rank(&c.risk))
        .max()
        .unwrap_or(0);
    if after_risk > before_risk {
        return false;
    }
    let before_cost: f64 = current.iter().map(|c| est_cost(c)).sum();
    let after_cost: f64 = edit.proposed_cards.iter().map(est_cost).sum();
    let delta_cost = after_cost - before_cost;
    if delta_cost > 0.0 {
        if let Some(max) = state.budget_ledger.max_cost_usd {
            let remaining =
                (max - state.budget_ledger.spent_cost_usd - state.budget_ledger.reserved_cost_usd).max(0.0);
            if delta_cost >= 0.15 * remaining {
                return false;
            }
        }
    }
    let before_tokens: f64 = current.iter().map(|c| est_tokens(c)).sum();
    let after_tokens: f64 = edit.proposed_cards.iter().map(est_tokens).sum();
    if after_tokens > before_tokens * 1.2 + 1e-6 {
        return false;
    }
    true
}

pub fn apply_events(edit: &PlanEdit, version: i64, reason: &str) -> Vec<MissionEvent> {
    let mut events = Vec::new();
    for id in &edit.supersede {
        events.push(MissionEvent::TaskSuperseded {
            task_id: id.clone(),
            reason: reason.to_string(),
        });
    }
    for task in &edit.emit_tasks {
        events.push(MissionEvent::TaskAdded {
            plan_version: version,
            task: task.clone(),
        });
    }
    events
}
