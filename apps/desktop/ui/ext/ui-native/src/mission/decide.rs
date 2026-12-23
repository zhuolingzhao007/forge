use serde_json::{json, Value};

use super::blackboard;
use super::events::{GateSeed, InboxSeed, MissionEvent, PlanProposal, TaskCard};
use super::guard;
use super::judge::{self, ReviewInput, Verdict};
use super::plan;
use super::pipeline;
use super::scheduler;
use super::state::{is_terminal, MissionState, STATUS_DRAFT, STATUS_PAUSED, STATUS_RUNNING};
use super::triage;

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
    SubmitReview { gate_id: String, review: ReviewInput, decided_by: String },
    OpenInbox { kind: String, blocking: bool, payload: Value },
    AnswerInbox { item_id: String, answer: Value },
    AddTasks { plan_version: i64, tasks: Vec<TaskCard> },
    StartAttempt { attempt_id: String, run_id: Option<String>, snap_start: Option<String> },
    SubmitAttempt { attempt_id: String, changed_files: Vec<String>, summary: String, tokens: i64, cost_usd: f64 },
    AcceptAttempt { attempt_id: String },
    RejectAttempt { attempt_id: String, reason: String },
    FailAttempt { attempt_id: String, reason: String },
    SteerAttempt { attempt_id: String, message: String },
    TakeoverStart { attempt_id: String },
    TakeoverEnd { attempt_id: String, summary: Option<String> },
    Rollback { target_stage_id: String, reason: Option<String> },
    PostBlackboard {
        kind: String,
        key: String,
        value: Value,
        author: String,
        evidence: Vec<String>,
        expected_version: Option<i64>,
    },
    ProposePlanChange { proposal: PlanProposal },
    DecidePlanChange { proposal_id: String, approved: bool, feedback: Option<String> },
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
            if gate.status != "waiting_human" {
                return Err(format!("gate {} is not waiting for human decision (status={})", gate_id, gate.status));
            }
            let passed = matches!(decision.as_str(), "pass" | "passed" | "approve" | "approved");
            let mut events = vec![MissionEvent::GateFinished {
                gate_id: gate_id.clone(),
                status: if passed { "passed" } else { "failed" }.to_string(),
                result: result.clone(),
                decided_by: Some(decided_by.clone()),
            }];
            // Answer any open inbox items bound to this gate.
            for item in &s.inbox {
                if item.status == "open" && item.payload.get("gateId").and_then(|v| v.as_str()) == Some(gate_id.as_str()) {
                    events.push(MissionEvent::InboxAnswered {
                        item_id: item.id.clone(),
                        answer: json!({"decision": if passed { "pass" } else { "fail" }, "result": result}),
                    });
                }
            }
            if !passed {
                events.push(MissionEvent::StageFailed { stage_id: gate.stage_id.clone(), reason: format!("gate {gate_id} rejected") });
                events.push(MissionEvent::MissionFailed { reason: format!("gate {gate_id} rejected") });
            }
            Ok(events)
        }
        Command::SubmitReview { gate_id, review, decided_by } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let gate = s.gates.iter().find(|g| &g.id == gate_id).ok_or_else(|| format!("gate not found: {gate_id}"))?;
            if gate.status != "waiting_review" {
                return Err(format!("gate {} is not waiting for review (status={})", gate_id, gate.status));
            }
            let required = judge::required_checks(&gate.name);
            match judge::judge_review(review, &required) {
                Verdict::Invalid(msg) => Err(format!("review invalid: {msg}")),
                Verdict::Incomplete(missing) => Err(format!("review incomplete, missing checks: {}", missing.join(", "))),
                Verdict::WaitingHuman => {
                    let item_id = format!("inbox-{}-esc", gate_id);
                    if s.inbox.iter().any(|i| i.id == item_id && i.status == "open") {
                        Ok(Vec::new())
                    } else {
                        Ok(vec![MissionEvent::InboxOpened {
                            item: InboxSeed {
                                id: item_id,
                                kind: "escalation".to_string(),
                                blocking: true,
                                payload: json!({"gateId": gate_id, "escalations": review.escalations}),
                            },
                        }])
                    }
                }
                Verdict::Revise(blockers) => Ok(vec![
                    MissionEvent::GateFinished {
                        gate_id: gate_id.clone(),
                        status: "failed".into(),
                        result: Some(json!({"verdict": "revise", "blockers": blockers})),
                        decided_by: Some(decided_by.clone()),
                    },
                    MissionEvent::StageFailed {
                        stage_id: gate.stage_id.clone(),
                        reason: format!("review revise: {}", blockers.join("; ")),
                    },
                    MissionEvent::MissionFailed { reason: format!("review revise: {}", blockers.join("; ")) },
                ]),
                Verdict::Approve => Ok(vec![MissionEvent::GateFinished {
                    gate_id: gate_id.clone(),
                    status: "passed".into(),
                    result: Some(json!({"verdict": "approve"})),
                    decided_by: Some(decided_by.clone()),
                }]),
            }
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
            let existing: Vec<String> =
                s.tasks.iter().filter(|t| t.status != "stale").map(|t| t.id.clone()).collect();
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
                Err(reason) => {
                    let mut events = vec![
                        MissionEvent::AttemptRejected { attempt_id: attempt_id.clone(), reason: reason.clone() },
                        MissionEvent::TaskFailed { task_id: task_id.clone(), reason: reason.clone() },
                        release,
                    ];
                    events.extend(triage::triage_events(s, Some(&task_id), Some(attempt_id), &reason));
                    Ok(events)
                }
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
            let mut events = vec![
                MissionEvent::AttemptRejected { attempt_id: attempt_id.clone(), reason: reason.clone() },
                MissionEvent::TaskFailed { task_id: task_id.clone(), reason: reason.clone() },
            ];
            events.extend(triage::triage_events(s, Some(&task_id), Some(attempt_id), reason));
            Ok(events)
        }
        Command::FailAttempt { attempt_id, reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "queued" && attempt.status != "running" {
                return Err(format!("attempt {attempt_id} is {}, cannot fail", attempt.status));
            }
            let task_id = attempt.task_id.clone().ok_or_else(|| "attempt has no task".to_string())?;
            let mut events = vec![
                MissionEvent::AttemptAborted { attempt_id: attempt_id.clone(), reason: reason.clone() },
                MissionEvent::TaskFailed { task_id: task_id.clone(), reason: reason.clone() },
                MissionEvent::BudgetReleased {
                    attempt_id: attempt_id.clone(),
                    tokens: attempt.reserved_tokens,
                    cost_usd: attempt.reserved_cost_usd,
                },
            ];
            events.extend(triage::triage_events(s, Some(&task_id), Some(attempt_id), reason));
            Ok(events)
        }
        Command::SteerAttempt { attempt_id, message } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if message.trim().is_empty() {
                return Err("steer message is required".into());
            }
            let attempt = find_attempt(s, attempt_id)?;
            if !matches!(attempt.status.as_str(), "queued" | "running") {
                return Err(format!("attempt {attempt_id} is not running (status={})", attempt.status));
            }
            Ok(vec![MissionEvent::AttemptSteered { attempt_id: attempt_id.clone(), message: message.trim().to_string() }])
        }
        Command::TakeoverStart { attempt_id } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "running" && attempt.status != "queued" {
                return Err(format!("attempt {attempt_id} cannot be taken over (status={})", attempt.status));
            }
            Ok(vec![MissionEvent::AttemptTakeoverStarted { attempt_id: attempt_id.clone() }])
        }
        Command::TakeoverEnd { attempt_id, summary } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "takeover" {
                return Err(format!("attempt {attempt_id} is not in takeover (status={})", attempt.status));
            }
            Ok(vec![MissionEvent::AttemptTakeoverEnded { attempt_id: attempt_id.clone(), summary: summary.clone() }])
        }
        Command::Rollback { target_stage_id, reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let target = s
                .stages
                .iter()
                .find(|st| &st.id == target_stage_id)
                .ok_or_else(|| format!("unknown stage: {target_stage_id}"))?;
            if target.status != "passed" {
                return Err(format!("can only rollback to a passed stage (status={})", target.status));
            }
            let mut events = Vec::new();
            for a in &s.attempts {
                if matches!(a.status.as_str(), "queued" | "running" | "takeover" | "submitted") {
                    events.push(MissionEvent::AttemptAborted {
                        attempt_id: a.id.clone(),
                        reason: format!("rollback to {target_stage_id}"),
                    });
                    if a.reserved_tokens != 0 || a.reserved_cost_usd != 0.0 {
                        events.push(MissionEvent::BudgetReleased {
                            attempt_id: a.id.clone(),
                            tokens: a.reserved_tokens,
                            cost_usd: a.reserved_cost_usd,
                        });
                    }
                }
            }
            events.push(MissionEvent::MissionRolledBack {
                target_stage_id: target_stage_id.clone(),
                reason: reason.clone(),
            });
            Ok(events)
        }
        Command::PostBlackboard { kind, key, value, author, evidence, expected_version } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            blackboard::post_events(
                s,
                kind,
                key,
                value.clone(),
                author.clone(),
                evidence.clone(),
                *expected_version,
            )
        }
        Command::ProposePlanChange { proposal } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if is_terminal(&s.status) {
                return Err(format!("mission already {}", s.status));
            }
            let edit = plan::evaluate_plan_proposal(s, proposal)?;
            let proposal_id = format!("pc-{}", s.plan_proposals.len() + 1);
            if plan::auto_approve(s, &edit) {
                let version = s.plan_version + 1;
                let mut events = vec![
                    MissionEvent::PlanChangeProposed {
                        proposal_id: proposal_id.clone(),
                        proposal: proposal.clone(),
                    },
                    MissionEvent::PlanVersioned { version },
                    MissionEvent::PlanChangeApplied { proposal_id, version },
                ];
                events.extend(plan::apply_events(&edit, version, &proposal.reason));
                Ok(events)
            } else {
                Ok(vec![
                    MissionEvent::PlanChangeProposed {
                        proposal_id: proposal_id.clone(),
                        proposal: proposal.clone(),
                    },
                    MissionEvent::InboxOpened {
                        item: InboxSeed {
                            id: format!("inbox-plan-{proposal_id}"),
                            kind: "plan_change".to_string(),
                            blocking: true,
                            payload: json!({
                                "proposalId": proposal_id,
                                "proposal": proposal,
                                "reason": proposal.reason,
                            }),
                        },
                    },
                ])
            }
        }
        Command::DecidePlanChange { proposal_id, approved, feedback } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let pending = s
                .plan_proposals
                .iter()
                .find(|p| &p.id == proposal_id)
                .ok_or_else(|| format!("plan proposal not found: {proposal_id}"))?;
            if pending.status != "pending" {
                return Err(format!("plan proposal {proposal_id} is already {}", pending.status));
            }
            let inbox_ids: Vec<String> = s
                .inbox
                .iter()
                .filter(|i| {
                    i.status == "open"
                        && i.payload.get("proposalId").and_then(|v| v.as_str()) == Some(proposal_id.as_str())
                })
                .map(|i| i.id.clone())
                .collect();
            let answer = json!({"decision": if *approved { "approve" } else { "reject" }, "feedback": feedback});
            let mut events = Vec::new();
            if *approved {
                let edit = plan::evaluate_plan_proposal(s, &pending.proposal)?;
                let version = s.plan_version + 1;
                events.push(MissionEvent::PlanVersioned { version });
                events.push(MissionEvent::PlanChangeApplied { proposal_id: proposal_id.clone(), version });
                events.extend(plan::apply_events(&edit, version, &pending.proposal.reason));
            } else {
                events.push(MissionEvent::PlanChangeRejected {
                    proposal_id: proposal_id.clone(),
                    feedback: feedback.clone(),
                });
            }
            for id in inbox_ids {
                events.push(MissionEvent::InboxAnswered { item_id: id, answer: answer.clone() });
            }
            Ok(events)
        }
    }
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
