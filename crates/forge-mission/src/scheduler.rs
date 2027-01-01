//! W2 DAG validation and reconcile-style scheduling (ready tasks -> attempts).

use std::collections::{HashMap, HashSet};

use super::events::{AttemptSeed, MissionEvent, TaskCard};
use super::guard;
use super::profiles;
use super::state::{MissionState, STATUS_RUNNING};

pub fn locked_patterns(state: &MissionState) -> Vec<String> {
    state
        .policy
        .get("lockedPaths")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

pub fn max_agents(state: &MissionState) -> i64 {
    state
        .policy
        .get("maxAgents")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 16) as i64)
        .unwrap_or(6)
}

/// Computes critical-path height (longest downstream dependency chain length) for each task id
/// so tasks that unblock the most downstream work dispatch before leaf tasks.
pub(crate) fn critical_path_heights(tasks: &[super::state::TaskState]) -> HashMap<String, usize> {
    let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
    for t in tasks {
        if matches!(t.status.as_str(), "merged" | "stale" | "superseded") {
            continue;
        }
        for dep in &t.card.depends_on {
            dependents.entry(dep.as_str()).or_default().push(t.id.as_str());
        }
    }
    fn height<'a>(
        id: &'a str,
        deps: &HashMap<&'a str, Vec<&'a str>>,
        memo: &mut HashMap<&'a str, usize>,
        visiting: &mut HashSet<&'a str>,
    ) -> usize {
        if let Some(&h) = memo.get(id) {
            return h;
        }
        if !visiting.insert(id) {
            return 0;
        }
        let max_child = deps
            .get(id)
            .map(|kids| {
                kids.iter()
                    .map(|k| 1 + height(k, deps, memo, visiting))
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        visiting.remove(id);
        memo.insert(id, max_child);
        max_child
    }
    let mut memo = HashMap::new();
    let mut visiting = HashSet::new();
    let mut out = HashMap::new();
    for t in tasks {
        let h = height(t.id.as_str(), &dependents, &mut memo, &mut visiting);
        out.insert(t.id.clone(), h);
    }
    out
}

pub fn budget_allows(state: &MissionState, extra_tokens: i64, extra_cost: f64) -> bool {
    let ledger = &state.budget_ledger;
    if let Some(max) = ledger.max_tokens {
        if max > 0 && ledger.reserved_tokens + ledger.spent_tokens + extra_tokens > max {
            return false;
        }
    }
    if let Some(max) = ledger.max_cost_usd {
        if max > 0.0 && ledger.reserved_cost_usd + ledger.spent_cost_usd + extra_cost > max + 1e-9 {
            return false;
        }
    }
    true
}

pub fn pattern_hits_locked(pattern: &str, extra_locked: &[String]) -> bool {
    let defaults: Vec<String> = guard::DEFAULT_LOCKED.iter().map(|s| s.to_string()).collect();
    let mut locked = defaults;
    locked.extend(extra_locked.iter().cloned());
    if guard::scopes_overlap(&[pattern.to_string()], &locked) {
        return true;
    }
    let norm = pattern.trim_start_matches("./").trim_start_matches('/');
    norm == ".git"
        || norm.starts_with(".git/")
        || norm == ".agent"
        || norm.starts_with(".agent/")
}

pub fn depends_on_transitively(task_id: &str, target: &str, cards: &HashMap<&str, &TaskCard>) -> bool {
    let mut stack: Vec<&str> = cards
        .get(task_id)
        .map(|c| c.depends_on.iter().map(|s| s.as_str()).collect())
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    while let Some(cur) = stack.pop() {
        if cur == target {
            return true;
        }
        if !seen.insert(cur) {
            continue;
        }
        if let Some(card) = cards.get(cur) {
            stack.extend(card.depends_on.iter().map(|s| s.as_str()));
        }
    }
    false
}

/// Validates an incoming task batch (W2 subset of plan-lint: PL001/002/005/006/007).
pub fn validate_plan(
    tasks: &[TaskCard],
    existing_ids: &[String],
    extra_locked: &[String],
) -> Result<(), String> {
    if tasks.is_empty() {
        return Err("PL000 plan has no tasks".into());
    }
    let mut cards: HashMap<&str, &TaskCard> = HashMap::new();
    for t in tasks {
        if t.id.trim().is_empty() {
            return Err("PL001 task id is empty".into());
        }
        if existing_ids.iter().any(|id| id == &t.id) || cards.contains_key(t.id.as_str()) {
            return Err(format!("PL001 duplicate task id: {}", t.id));
        }
        if t.objective.trim().is_empty() {
            return Err(format!("PL001 task {} objective is empty", t.id));
        }
        if !profiles::exists(&t.profile) {
            return Err(format!("PL001 task {} uses unknown profile: {}", t.id, t.profile));
        }
        cards.insert(t.id.as_str(), t);
    }
    for t in tasks {
        for dep in &t.depends_on {
            if !cards.contains_key(dep.as_str()) && !existing_ids.iter().any(|id| id == dep) {
                return Err(format!("PL001 task {} depends on unknown task {}", t.id, dep));
            }
        }
    }
    // Cycle detection (PL002).
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Todo,
        Doing,
        Done,
    }
    fn visit(
        id: &str,
        cards: &HashMap<&str, &TaskCard>,
        marks: &mut HashMap<String, Mark>,
    ) -> Result<(), String> {
        match marks.get(id).copied().unwrap_or(Mark::Todo) {
            Mark::Doing => return Err(format!("PL002 dependency cycle at task {id}")),
            Mark::Done => return Ok(()),
            Mark::Todo => {}
        }
        marks.insert(id.to_string(), Mark::Doing);
        if let Some(card) = cards.get(id) {
            for dep in &card.depends_on {
                visit(dep, cards, marks)?;
            }
        }
        marks.insert(id.to_string(), Mark::Done);
        Ok(())
    }
    let mut marks = HashMap::new();
    for t in tasks {
        visit(&t.id, &cards, &mut marks)?;
    }
    // Scope/lock and risk rules (PL005/006/007).
    for t in tasks {
        for pat in &t.write_scope {
            if pattern_hits_locked(pat, extra_locked) {
                return Err(format!("PL006 task {} write scope hits locked path: {}", t.id, pat));
            }
        }
        if t.risk.eq_ignore_ascii_case("high") && t.verify_level < 3 {
            return Err(format!(
                "PL007 high risk task {} requires verify level >= 3",
                t.id
            ));
        }
    }
    for i in 0..tasks.len() {
        for j in (i + 1)..tasks.len() {
            let a = &tasks[i];
            let b = &tasks[j];
            if guard::scopes_overlap(&a.write_scope, &b.write_scope)
                && !depends_on_transitively(&a.id, &b.id, &cards)
                && !depends_on_transitively(&b.id, &a.id, &cards)
            {
                return Err(format!(
                    "PL005 tasks {} and {} overlap write scope without dependency",
                    a.id, b.id
                ));
            }
        }
    }
    Ok(())
}

/// Pure scheduling pass: returns TaskReady/TaskStarted/AttemptQueued/BudgetReserved
/// events for ready tasks that fit concurrency, ownership and budget limits.
pub fn reconcile_events(state: &MissionState) -> Vec<MissionEvent> {
    if state.status != STATUS_RUNNING {
        return Vec::new();
    }
    // Hold scheduling while an incremental follow-up is still being planned so stale
    // tasks are never re-dispatched prematurely.
    if state.pending_followup.is_some() {
        return Vec::new();
    }
    // Only the implement stage dispatches workers; plan/spec/verify are gated.
    match state.active_stage() {
        Some(stage) if stage.kind == "implement" => {}
        _ => return Vec::new(),
    }
    let max = crate::org_sched::effective_max_agents(state);
    let active_attempts = state
        .attempts
        .iter()
        .filter(|a| a.status == "queued" || a.status == "running")
        .count() as i64;
    let mut slots = (max - active_attempts).max(0);
    if slots == 0 {
        return Vec::new();
    }
    let mut taken_scopes: Vec<String> = state
        .tasks
        .iter()
        .filter(|t| t.status == "running" || t.status == "verifying")
        .flat_map(|t| t.card.write_scope.clone())
        .collect();
    let mut extra_tokens = 0i64;
    let mut extra_cost = 0.0f64;
    let mut events = Vec::new();
    let stage_id = state.active_stage().map(|s| s.id.clone()).unwrap_or_default();
    let heights = critical_path_heights(&state.tasks);
    let mut order: Vec<usize> = (0..state.tasks.len()).collect();
    order.sort_by(|&a, &b| {
        let ha = heights.get(&state.tasks[a].id).copied().unwrap_or(0);
        let hb = heights.get(&state.tasks[b].id).copied().unwrap_or(0);
        hb.cmp(&ha).then(a.cmp(&b))
    });
    for idx in order {
        let task = &state.tasks[idx];
        if slots == 0 {
            break;
        }
        if task.status != "ready" && task.status != "blocked" {
            continue;
        }
        if !crate::org_sched::slot_has_capacity(state, task) {
            continue;
        }
        if !crate::org_sched::task_claim_allowed(state, task) {
            continue;
        }
        if state
            .tournaments
            .iter()
            .any(|t| t.task_id == task.id && matches!(t.status.as_str(), "running" | "judging"))
        {
            continue;
        }
        let deps_done = task
            .card
            .depends_on
            .iter()
            .all(|d| state.tasks.iter().any(|t| &t.id == d && t.status == "merged"));
        if !deps_done {
            continue;
        }
        if guard::scopes_overlap(&task.card.write_scope, &taken_scopes) {
            continue;
        }
        let est_tokens = task.card.est.get("tokens").and_then(|v| v.as_i64()).unwrap_or(20_000);
        let est_cost = task.card.est.get("costUsd").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if !budget_allows(state, extra_tokens + est_tokens, extra_cost + est_cost) {
            continue;
        }
        if task.status == "blocked" {
            events.push(MissionEvent::TaskReady { task_id: task.id.clone() });
        }
        events.push(MissionEvent::TaskStarted { task_id: task.id.clone() });
        let attempt_id = format!("{}-a{}", task.id, task.attempts + 1);
        events.push(MissionEvent::AttemptQueued {
            attempt: AttemptSeed {
                id: attempt_id.clone(),
                task_id: task.id.clone(),
                stage_id: stage_id.clone(),
                role: "worker".to_string(),
                profile: if task.card.profile.is_empty() { "worker".into() } else { task.card.profile.clone() },
                model: None,
                variant: None,
            },
        });
        events.push(MissionEvent::BudgetReserved {
            attempt_id,
            tokens: est_tokens,
            cost_usd: est_cost,
        });
        slots -= 1;
        extra_tokens += est_tokens;
        extra_cost += est_cost;
        taken_scopes.extend(task.card.write_scope.clone());
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, deps: &[&str], scope: &[&str]) -> TaskCard {
        TaskCard {
            slot_id: None,
            id: id.into(),
            objective: format!("task {id}"),
            kind: "feature".into(),
            ac_ids: Vec::new(),
            depends_on: deps.iter().map(|s| s.to_string()).collect(),
            read_scope: Vec::new(),
            write_scope: scope.iter().map(|s| s.to_string()).collect(),
            contracts: serde_json::json!({}),
            risk: "low".into(),
            verify_level: 2,
            profile: "worker".into(),
            agent_id: None,
            output_kind: None,
            est: serde_json::json!({}),
        }
    }

    #[test]
    fn plan_validation_rejects_bad_graphs_ranges_and_locks() {
        assert!(validate_plan(&[card("T1", &[], &["src/a/**"]), card("T2", &["T1"], &["src/a/**"])], &[], &[]).is_ok());
        assert!(validate_plan(&[card("T1", &[], &["src/a/**"]), card("T2", &[], &["src/a/**"])], &[], &[]).unwrap_err().contains("PL005"));
        assert!(validate_plan(&[card("T1", &["T1"], &["src/a/**"])], &[], &[]).unwrap_err().contains("PL002"));
        assert!(validate_plan(&[card("T1", &["T9"], &["src/a/**"])], &[], &[]).unwrap_err().contains("PL001"));
        assert!(validate_plan(&[card("T1", &[], &[".git/**"])], &[], &[]).unwrap_err().contains("PL006"));
        assert!(validate_plan(&[card("T1", &[], &["src/a/**"])], &["T1".into()], &[]).unwrap_err().contains("PL001"));
        let mut high = card("T1", &[], &["src/a/**"]);
        high.risk = "high".into();
        high.verify_level = 2;
        assert!(validate_plan(&[high], &[], &[]).unwrap_err().contains("PL007"));
        let mut bad_profile = card("T1", &[], &["src/a/**"]);
        bad_profile.profile = "wizard".into();
        assert!(validate_plan(&[bad_profile], &[], &[]).is_err());
    }
}
