use serde_json::{json, Value};

use super::events::{GateSeed, InboxSeed, MissionEvent, TaskCard};
use super::guard;
use super::pipeline;
use super::scheduler;
use super::state::{is_terminal, MissionState, STATUS_DRAFT, STATUS_PAUSED, STATUS_RUNNING};

#[derive(Debug, Clone)]
pub enum Command {
    Create {
        project_id: String,
        title: String,
        objective: String,
        pipeline: Option<String>,
        autonomy: Option<u8>,
        policy: Value,
        budget: Value,
    },
    Start,
    Pause { reason: Option<String> },
    Resume,
    Cancel { reason: Option<String> },
    OpenGate { stage_id: String, kind: String, name: String },
    DecideGate { gate_id: String, decision: String, result: Option<Value>, decided_by: String },
    OpenInbox { kind: String, blocking: bool, payload: Value },
    AnswerInbox { item_id: String, answer: Value },
    AddTasks { plan_version: i64, tasks: Vec<TaskCard> },
    StartAttempt { attempt_id: String, run_id: Option<String>, snap_start: Option<String> },
    SubmitAttempt { attempt_id: String, changed_files: Vec<String>, summary: String, tokens: i64, cost_usd: f64 },
    AcceptAttempt { attempt_id: String },
    RejectAttempt { attempt_id: String, reason: String },
    FailAttempt { attempt_id: String, reason: String },
}

fn non_null(v: Value) -> Value {
    if v.is_null() { json!({}) } else { v }
}

pub fn decide(state: Option<&MissionState>, cmd: &Command) -> Result<Vec<MissionEvent>, String> {
    match cmd {
        Command::Create { project_id, title, objective, pipeline: pipe, autonomy, policy, budget } => {
            if project_id.trim().is_empty() {
                return Err("projectId is required".into());
            }
            if objective.trim().is_empty() {
                return Err("objective is required".into());
            }
            let pipeline = pipeline::resolve_pipeline(pipe.as_deref())?;
            let autonomy = autonomy.unwrap_or(1);
            if autonomy > 4 {
                return Err("autonomy must be between 0 and 4".into());
            }
            let title = if title.trim().is_empty() { pipeline::default_title(objective) } else { title.trim().to_string() };
            Ok(vec![MissionEvent::MissionCreated {
                project_id: project_id.trim().to_string(),
                title,
                objective: objective.trim().to_string(),
                pipeline: pipeline.to_string(),
                autonomy,
                policy: non_null(policy.clone()),
                budget: non_null(budget.clone()),
                stages: pipeline::stages(pipeline),
            }])
        }
        Command::Start => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_DRAFT {
                return Err(format!("cannot start mission in status {}", s.status));
            }
            let first = s
                .stages
                .iter()
                .filter(|st| st.status == "pending")
                .min_by_key(|st| st.seq)
                .ok_or_else(|| "mission has no pending stage".to_string())?;
            Ok(vec![
                MissionEvent::MissionStarted,
                MissionEvent::StageStarted { stage_id: first.id.clone() },
            ])
        }
        Command::Pause { reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_RUNNING {
                return Err(format!("cannot pause mission in status {}", s.status));
            }
            Ok(vec![MissionEvent::MissionPaused {
                reason: reason.clone().unwrap_or_else(|| "user".to_string()),
            }])
        }
        Command::Resume => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_PAUSED {
                return Err(format!("cannot resume mission in status {}", s.status));
            }
            Ok(vec![MissionEvent::MissionResumed])
        }
        Command::Cancel { reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if is_terminal(&s.status) {
                return Err(format!("mission already {}", s.status));
            }
            Ok(vec![MissionEvent::MissionCancelled { reason: reason.clone() }])
        }
        Command::OpenGate { stage_id, kind, name } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if !s.stages.iter().any(|st| &st.id == stage_id) {
                return Err(format!("unknown stage: {stage_id}"));
            }
            let seq = s.gates.iter().filter(|g| &g.stage_id == stage_id).count() as i64;
            Ok(vec![MissionEvent::GateOpened {
                gate: GateSeed {
                    id: format!("gate-{}-{}", s.id, s.event_count + 1),
                    stage_id: stage_id.clone(),
                    seq,
                    kind: kind.clone(),
                    name: name.clone(),
                },
            }])
        }
        Command::DecideGate { gate_id, decision, result, decided_by } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let gate = s.gates.iter().find(|g| &g.id == gate_id).ok_or_else(|| format!("gate not found: {gate_id}"))?;
            if gate.status == "passed" || gate.status == "failed" {
                return Err(format!("gate already {}", gate.status));
            }
            let passed = matches!(decision.as_str(), "pass" | "passed" | "approve" | "approved");
            let mut events = vec![MissionEvent::GateFinished {
                gate_id: gate_id.clone(),
                status: if passed { "passed" } else { "failed" }.to_string(),
                result: result.clone(),
                decided_by: Some(decided_by.clone()),
            }];
            if passed {
                let all_passed = s.gates.iter().all(|g| {
                    g.stage_id != gate.stage_id || g.id == *gate_id || g.status == "passed" || g.status == "skipped"
                });
                if all_passed {
                    events.push(MissionEvent::StagePassed { stage_id: gate.stage_id.clone() });
                    let next = s.stages.iter().filter(|st| st.seq > gate_seq(s, &gate.stage_id) && st.status == "pending").min_by_key(|st| st.seq);
                    match next {
                        Some(n) => events.push(MissionEvent::StageStarted { stage_id: n.id.clone() }),
                        None => events.push(MissionEvent::MissionCompleted),
                    }
                }
            } else {
                events.push(MissionEvent::StageFailed { stage_id: gate.stage_id.clone(), reason: "gate failed".into() });
                events.push(MissionEvent::MissionFailed { reason: format!("gate {gate_id} failed") });
            }
            Ok(events)
        }
        Command::OpenInbox { kind, blocking, payload } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            Ok(vec![MissionEvent::InboxOpened {
                item: InboxSeed {
                    id: format!("inbox-{}-{}", s.id, s.event_count + 1),
                    kind: kind.clone(),
                    blocking: *blocking,
                    payload: payload.clone(),
                },
            }])
        }
        Command::AnswerInbox { item_id, answer } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let item = s.inbox.iter().find(|i| &i.id == item_id).ok_or_else(|| format!("inbox item not found: {item_id}"))?;
            if item.status != "open" {
                return Err(format!("inbox item already {}", item.status));
            }
            Ok(vec![MissionEvent::InboxAnswered { item_id: item_id.clone(), answer: answer.clone() }])
        }
        Command::AddTasks { plan_version, tasks } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if is_terminal(&s.status) {
                return Err(format!("mission already {}", s.status));
            }
            let existing: Vec<String> = s.tasks.iter().map(|t| t.id.clone()).collect();
            let locked = scheduler::locked_patterns(s);
            scheduler::validate_plan(tasks, &existing, &locked)?;
            Ok(tasks
                .iter()
                .map(|task| MissionEvent::TaskAdded { plan_version: *plan_version, task: task.clone() })
                .collect())
        }
        Command::StartAttempt { attempt_id, run_id, snap_start } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "queued" {
                return Err(format!("attempt {attempt_id} is {}, expected queued", attempt.status));
            }
            Ok(vec![MissionEvent::AttemptStarted {
                attempt_id: attempt_id.clone(),
                run_id: run_id.clone(),
                snap_start: snap_start.clone(),
            }])
        }
        Command::SubmitAttempt { attempt_id, changed_files, summary, tokens, cost_usd } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "running" {
                return Err(format!("attempt {attempt_id} is {}, expected running", attempt.status));
            }
            if *tokens < 0 || *cost_usd < 0.0 {
                return Err("tokens and costUsd must be non-negative".into());
            }
            let task_id = attempt.task_id.clone().ok_or_else(|| "attempt has no task".to_string())?;
            let task = s.tasks.iter().find(|t| t.id == task_id).ok_or_else(|| format!("task not found: {task_id}"))?;
            let locked = scheduler::locked_patterns(s);
            let release = MissionEvent::BudgetReleased {
                attempt_id: attempt_id.clone(),
                tokens: attempt.reserved_tokens,
                cost_usd: attempt.reserved_cost_usd,
            };
            match guard::check_changes(&attempt.profile, &task.card.write_scope, changed_files, &locked) {
                Ok(()) => Ok(vec![
                    MissionEvent::AttemptSubmitted {
                        attempt_id: attempt_id.clone(),
                        changed_files: changed_files.clone(),
                        summary: summary.clone(),
                    },
                    MissionEvent::BudgetSpent {
                        attempt_id: attempt_id.clone(),
                        tokens: *tokens,
                        cost_usd: *cost_usd,
                    },
                    release,
                ]),
                Err(reason) => Ok(vec![
                    MissionEvent::AttemptRejected { attempt_id: attempt_id.clone(), reason: reason.clone() },
                    MissionEvent::TaskFailed { task_id, reason },
                    release,
                ]),
            }
        }
        Command::AcceptAttempt { attempt_id } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "submitted" {
                return Err(format!("attempt {attempt_id} is {}, expected submitted", attempt.status));
            }
            let task_id = attempt.task_id.clone().ok_or_else(|| "attempt has no task".to_string())?;
            let task = s.tasks.iter().find(|t| t.id == task_id).ok_or_else(|| format!("task not found: {task_id}"))?;
            if task.status != "verifying" {
                return Err(format!("task {task_id} is {}, expected verifying", task.status));
            }
            Ok(vec![
                MissionEvent::AttemptAccepted { attempt_id: attempt_id.clone() },
                MissionEvent::TaskMerged { task_id },
            ])
        }
        Command::RejectAttempt { attempt_id, reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "submitted" {
                return Err(format!("attempt {attempt_id} is {}, expected submitted", attempt.status));
            }
            let task_id = attempt.task_id.clone().ok_or_else(|| "attempt has no task".to_string())?;
            Ok(vec![
                MissionEvent::AttemptRejected { attempt_id: attempt_id.clone(), reason: reason.clone() },
                MissionEvent::TaskFailed { task_id, reason: reason.clone() },
            ])
        }
        Command::FailAttempt { attempt_id, reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "queued" && attempt.status != "running" {
                return Err(format!("attempt {attempt_id} is {}, cannot fail", attempt.status));
            }
            let task_id = attempt.task_id.clone().ok_or_else(|| "attempt has no task".to_string())?;
            Ok(vec![
                MissionEvent::AttemptAborted { attempt_id: attempt_id.clone(), reason: reason.clone() },
                MissionEvent::TaskFailed { task_id, reason: reason.clone() },
                MissionEvent::BudgetReleased {
                    attempt_id: attempt_id.clone(),
                    tokens: attempt.reserved_tokens,
                    cost_usd: attempt.reserved_cost_usd,
                },
            ])
        }
    }
}

fn gate_seq(s: &MissionState, stage_id: &str) -> i64 {
    s.stages.iter().find(|st| st.id == stage_id).map(|st| st.seq).unwrap_or(i64::MAX)
}

fn find_attempt<'a>(
    s: &'a MissionState,
    attempt_id: &str,
) -> Result<&'a super::state::AttemptState, String> {
    s.attempts
        .iter()
        .find(|a| a.id == attempt_id)
        .ok_or_else(|| format!("attempt not found: {attempt_id}"))
}
