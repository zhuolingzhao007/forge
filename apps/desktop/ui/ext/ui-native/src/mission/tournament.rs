use std::collections::HashSet;

use super::events::{TaskCard, TournamentVariant, TournamentVariantInput};
use super::state::MissionState;

/// §9.1 trigger score: critical path + high risk + prior failure + shared contract + user mark.
pub fn trigger_score(state: &MissionState, task_id: &str) -> i64 {
    let Some(task) = state.tasks.iter().find(|t| t.id == task_id) else {
        return 0;
    };
    let mut score = 0;
    if state
        .tasks
        .iter()
        .any(|t| t.card.depends_on.iter().any(|d| d == task_id))
    {
        score += 2;
    }
    if task.risk == "high" {
        score += 2;
    }
    if task.attempts > 1 {
        score += 2;
    }
    if let Some(provides) = task
        .card
        .contracts
        .get("provides")
        .and_then(|v| v.as_array())
    {
        'outer: for key in provides.iter().filter_map(|v| v.as_str()) {
            let consumers = state
                .tasks
                .iter()
                .filter(|t| {
                    t.card
                        .contracts
                        .get("consumes")
                        .and_then(|c| c.as_array())
                        .map(|a| a.iter().any(|x| x.as_str() == Some(key)))
                        .unwrap_or(false)
                })
                .count();
            if consumers >= 2 {
                score += 1;
                break 'outer;
            }
        }
    }
    if let Some(user_marked) = state.policy.get("userMarkedTasks").and_then(|v| v.as_array()) {
        if user_marked.iter().any(|x| x.as_str() == Some(task_id)) {
            score += 1;
        }
    }
    score
}

pub fn default_variants() -> Vec<TournamentVariantInput> {
    vec![
        TournamentVariantInput {
            label: "A".into(),
            model: None,
            strategy: None,
        },
        TournamentVariantInput {
            label: "B".into(),
            model: None,
            strategy: None,
        },
    ]
}

/// Resolve tournament variants from the request or mission policy (2..=3 candidates).
pub fn resolve_variants(
    state: &MissionState,
    task_id: &str,
    inputs: &[TournamentVariantInput],
) -> Result<Vec<TournamentVariant>, String> {
    let mut list: Vec<TournamentVariantInput> = if inputs.is_empty() {
        state
            .policy
            .get("competition")
            .and_then(|c| c.get("variants"))
            .and_then(|v| serde_json::from_value::<Vec<TournamentVariantInput>>(v.clone()).ok())
            .unwrap_or_else(default_variants)
    } else {
        inputs.to_vec()
    };
    if list.is_empty() {
        list = default_variants();
    }
    if !(2..=3).contains(&list.len()) {
        return Err(format!(
            "tournament needs 2-3 variants (got {})",
            list.len()
        ));
    }
    let mut labels = HashSet::new();
    let mut out = Vec::new();
    for (idx, v) in list.into_iter().enumerate() {
        let label = if v.label.trim().is_empty() {
            format!("v{}", idx + 1)
        } else {
            v.label.trim().to_string()
        };
        if !labels.insert(label.clone()) {
            return Err(format!("duplicate variant label: {label}"));
        }
        out.push(TournamentVariant {
            attempt_id: format!("{}-v{}", task_id, idx + 1),
            label,
            model: v.model,
            strategy: v.strategy,
        });
    }
    Ok(out)
}

pub fn competition_mode(state: &MissionState, requested: Option<&str>) -> String {
    requested
        .map(str::to_string)
        .or_else(|| {
            state
                .policy
                .get("competition")
                .and_then(|c| c.get("mode"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "full".into())
}

pub fn estimate(card: &TaskCard) -> (i64, f64) {
    let tokens = card
        .est
        .get("tokens")
        .and_then(|v| v.as_i64())
        .unwrap_or(20_000);
    let cost = card
        .est
        .get("costUsd")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    (tokens, cost)
}

pub fn enabled(state: &MissionState) -> bool {
    state
        .policy
        .get("competition")
        .and_then(|c| c.get("enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}
