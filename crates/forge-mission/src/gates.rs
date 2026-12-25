use serde_json::{json, Value};
use super::events::{GateSeed, InboxSeed, MissionEvent};
use super::pipeline::{self, GateSpec};
use super::state::{MissionState, StageState};

pub enum GateOutcome {
    Pass(Value),
    Fail(String, Value),
    Skip,
    Pending,
    WaitingHuman(InboxSeed),
    WaitingReview,
}

fn any_medium_risk(state: &MissionState) -> bool {
    if let Some(explicit) = state.policy.get("architectReview").and_then(|v| v.as_bool()) {
        return explicit;
    }
    state.tasks.iter().any(|t| t.risk == "medium" || t.risk == "high")
}

fn live_tasks(state: &MissionState) -> Vec<&super::state::TaskState> {
    state
        .tasks
        .iter()
        .filter(|t| !matches!(t.status.as_str(), "stale" | "superseded"))
        .collect()
}

fn all_tasks_merged(state: &MissionState) -> bool {
    let tasks = live_tasks(state);
    !tasks.is_empty() && tasks.iter().all(|t| t.status == "merged")
}

pub fn evaluate_spec(state: &MissionState, stage: &StageState, spec: &GateSpec, gate_id: &str) -> GateOutcome {
    if let Some(cond) = spec.when {
        let applies = match cond {
            "risk>=medium" => any_medium_risk(state),
            "redteam" => super::redteam::needs_redteam(state),
            _ => true,
        };
        if !applies {
            return GateOutcome::Skip;
        }
    }
    match spec.kind {
        "mechanical" => match spec.name {
            "plan_lint" => {
                if !state
                    .tasks
                    .iter()
                    .any(|t| !matches!(t.status.as_str(), "stale" | "superseded" | "merged"))
                {
                    return GateOutcome::Pending;
                }
                let locked = super::scheduler::locked_patterns(state);
                let result = super::plan_lint::lint_tasks_for_plan(
                    &state.tasks,
                    &locked,
                    Some(state.plan_version),
                );
                if result["passed"].as_bool().unwrap_or(false) {
                    GateOutcome::Pass(result)
                } else {
                    let first = result["errors"]
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(|e| e["message"].as_str())
                        .unwrap_or("plan lint failed")
                        .to_string();
                    GateOutcome::Fail(format!("plan_lint: {first}"), result)
                }
            }
            "tasks_merged" | "acceptance_matrix" => {
                let tasks = live_tasks(state);
                if tasks.is_empty() {
                    GateOutcome::Pending
                } else if all_tasks_merged(state) {
                    GateOutcome::Pass(json!({"tasks": tasks.len()}))
                } else {
                    GateOutcome::Pending
                }
            }
            other => GateOutcome::Fail(format!("unknown mechanical gate: {other}"), json!({})),
        },
        "review" => GateOutcome::WaitingReview,
        "human" => GateOutcome::WaitingHuman(InboxSeed {
            id: format!("inbox-{gate_id}"),
            kind: "approval".to_string(),
            blocking: true,
            payload: json!({"gateId": gate_id, "stageId": stage.id, "stageKind": stage.kind, "name": spec.name}),
        }),
        other => GateOutcome::Fail(format!("unknown gate kind: {other}"), json!({})),
    }
}

fn auto_pass_gate(state: &MissionState, stage: &StageState, spec: &GateSpec) -> Option<GateOutcome> {
    if spec.kind == "human" && pipeline::auto_pass_human_gate(state, &stage.kind, spec.name) {
        return Some(GateOutcome::Pass(json!({"autoApproved": true})));
    }
    None
}

fn outcome_events(gate_id: &str, stage_id: &str, outcome: GateOutcome) -> Vec<MissionEvent> {
    match outcome {
        GateOutcome::Pass(result) => vec![MissionEvent::GateFinished {
            gate_id: gate_id.to_string(),
            status: "passed".into(),
            result: Some(result),
            decided_by: Some("kernel".into()),
        }],
        GateOutcome::Fail(reason, result) => vec![
            MissionEvent::GateFinished {
                gate_id: gate_id.to_string(),
                status: "failed".into(),
                result: Some(result),
                decided_by: Some("kernel".into()),
            },
            MissionEvent::StageFailed { stage_id: stage_id.to_string(), reason: reason.clone() },
            MissionEvent::MissionFailed { reason },
        ],
        GateOutcome::Skip => vec![MissionEvent::GateFinished {
            gate_id: gate_id.to_string(),
            status: "skipped".into(),
            result: Some(json!({"skipped": true})),
            decided_by: Some("kernel".into()),
        }],
        GateOutcome::Pending => vec![],
        GateOutcome::WaitingHuman(item) => vec![
            MissionEvent::GateWaitingHuman { gate_id: gate_id.to_string() },
            MissionEvent::InboxOpened { item },
        ],
        GateOutcome::WaitingReview => vec![MissionEvent::GateWaitingReview { gate_id: gate_id.to_string() }],
    }
}

/// Reconcile gate execution for the active stage (or start the next pending stage).
pub fn reconcile_events(state: &MissionState) -> Vec<MissionEvent> {
    if state.status != super::state::STATUS_RUNNING {
        return Vec::new();
    }
    // During an incremental follow-up, do not evaluate plan gates until the planner
    // has produced the new delta tasks. go straight to the next implement iteration once ready.
    if state.pending_followup.is_some() {
        return Vec::new();
    }
    let Some(stage) = state.active_stage() else {
        if let Some(next) = state.stages.iter().find(|s| s.status == "pending") {
            return vec![MissionEvent::StageStarted { stage_id: next.id.clone() }];
        }
        if !state.stages.is_empty() && state.stages.iter().all(|s| s.status == "passed") {
            return vec![MissionEvent::MissionCompleted];
        }
        return Vec::new();
    };
    let specs = pipeline::stage_gates(&stage.kind);
    for (idx, spec) in specs.iter().enumerate() {
        let gate_id = format!("{}:i{}:g{}", stage.id, stage.iteration, idx + 1);
        let existing = state.gates.iter().find(|g| g.id == gate_id);
        match existing {
            None => {
                let mut events = Vec::new();
                if stage.status == "running" {
                    events.push(MissionEvent::StageGating { stage_id: stage.id.clone() });
                }
                events.push(MissionEvent::GateOpened {
                    gate: GateSeed {
                        id: gate_id.clone(),
                        stage_id: stage.id.clone(),
                        seq: idx as i64 + 1,
                        kind: spec.kind.to_string(),
                        name: spec.name.to_string(),
                    },
                });
                let outcome = auto_pass_gate(state, stage, spec)
                    .unwrap_or_else(|| evaluate_spec(state, stage, spec, &gate_id));
                events.extend(outcome_events(&gate_id, &stage.id, outcome));
                return events;
            }
            Some(g) => match g.status.as_str() {
                "passed" | "skipped" => continue,
                "pending" => {
                    let outcome = evaluate_spec(state, stage, spec, &gate_id);
                    let events = outcome_events(&gate_id, &stage.id, outcome);
                    return events;
                }
                // waiting_human / waiting_review / failed stop the pipeline here
                _ => return Vec::new(),
            },
        }
    }
    // All gates of the stage finalized.
    let mut out = vec![MissionEvent::StagePassed { stage_id: stage.id.clone() }];
    let next = state
        .stages
        .iter()
        .filter(|s| s.seq > stage.seq)
        .min_by_key(|s| s.seq);
    match next {
        Some(next) => out.push(MissionEvent::StageStarted { stage_id: next.id.clone() }),
        None => out.push(MissionEvent::MissionCompleted),
    }
    out
}
