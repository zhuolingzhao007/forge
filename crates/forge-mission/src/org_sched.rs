//! Pure org scheduling caps: team `maxActiveAgents` combined with `maxAgents`,
//! and per-slot `maxSwarm` capacity checks.

use super::state::{MissionState, TaskState};
use serde_json::Value;

pub fn effective_max_agents(state: &MissionState) -> i64 {
    let base = super::scheduler::max_agents(state);
    let org_max = state
        .policy
        .get("org")
        .and_then(|org| org.get("maxActiveAgents"))
        .and_then(Value::as_u64);
    match org_max {
        Some(m) => base.min(m.max(1).min(i64::MAX as u64) as i64),
        None => base,
    }
}

pub fn slot_has_capacity(state: &MissionState, task: &TaskState) -> bool {
    let Some(sid) = task.card.slot_id.as_deref().filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(slots) = state
        .policy
        .get("org")
        .and_then(|org| org.get("slots"))
        .and_then(Value::as_array)
    else {
        return true;
    };
    let Some(slot) = slots
        .iter()
        .find(|s| s.get("slotId").and_then(Value::as_str) == Some(sid))
    else {
        return true;
    };
    let Some(max_swarm) = slot.get("maxSwarm").and_then(Value::as_u64) else {
        return true;
    };
    if max_swarm == 0 {
        return false;
    }

    let same_slot = |t: &TaskState| t.card.slot_id.as_deref() == Some(sid);
    let occupied = state
        .attempts
        .iter()
        .filter(|a| {
            (a.status == "queued" || a.status == "running")
                && a
                    .task_id
                    .as_deref()
                    .and_then(|tid| state.tasks.iter().find(|t| t.id == tid))
                    .map_or(false, same_slot)
        })
        .count() as u64;

    // Pure passes also reserve capacity for earlier same-slot ready tasks that
    // precede `task` in reconcile_events priority order (height desc, index asc).
    let heights = super::scheduler::critical_path_heights(&state.tasks);
    let mut order: Vec<usize> = (0..state.tasks.len()).collect();
    order.sort_by(|&a, &b| {
        let ha = heights.get(&state.tasks[a].id).copied().unwrap_or(0);
        let hb = heights.get(&state.tasks[b].id).copied().unwrap_or(0);
        hb.cmp(&ha).then(a.cmp(&b))
    });
    let mut prior = 0u64;
    for idx in order {
        let t = &state.tasks[idx];
        if t.id == task.id {
            break;
        }
        let ready = t.status == "ready" || t.status == "blocked";
        let deps_done = t
            .card
            .depends_on
            .iter()
            .all(|d| state.tasks.iter().any(|o| &o.id == d && o.status == "merged"));
        if ready && deps_done && same_slot(t) {
            prior += 1;
        }
    }
    occupied.saturating_add(prior) < max_swarm
}

fn is_backlog_task(state: &MissionState, task: &TaskState) -> bool {
    if task.card.slot_id.as_deref() == Some("backlog")
        || task.card.agent_id.as_deref() == Some("builtin:backlog")
    {
        return true;
    }
    let Some(sid) = task.card.slot_id.as_deref() else {
        return false;
    };
    state
        .policy
        .get("org")
        .and_then(|o| o.get("slots"))
        .and_then(Value::as_array)
        .and_then(|slots| {
            slots
                .iter()
                .find(|s| s.get("slotId").and_then(Value::as_str) == Some(sid))
        })
        .and_then(|s| s.get("agentId"))
        .and_then(Value::as_str)
        == Some("builtin:backlog")
}

pub fn task_claim_allowed(state: &MissionState, task: &TaskState) -> bool {
    let enabled = state
        .policy
        .get("org")
        .and_then(|o| o.get("claimGate"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !enabled {
        return true;
    }
    if task
        .card
        .output_kind
        .map(|k| k.is_report())
        .unwrap_or(false)
    {
        return true;
    }
    if is_backlog_task(state, task) {
        return true;
    }
    if task
        .card
        .contracts
        .get("claimed")
        .and_then(Value::as_bool)
        == Some(true)
        || task
            .card
            .contracts
            .get("claimedByBacklog")
            .and_then(Value::as_bool)
            == Some(true)
    {
        return true;
    }
    state.tasks.iter().any(|t| {
        t.status == "merged"
            && (is_backlog_task(state, t)
                || t.card.output_kind
                    == Some(forge_domain::RoleOutputKind::Triage))
    })
}
