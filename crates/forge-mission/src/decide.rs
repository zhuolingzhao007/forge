use serde_json::{json, Value};

use super::blackboard;
use super::events::{
    FindingSeed, GateSeed, InboxSeed, MissionEvent, PlanProposal, RedteamReport,
    RegressionTestSeed, TaskCard, TournamentVariantInput,
};
use super::guard;
use super::judge::{self, ReviewInput, Verdict};
use super::pipeline;
use super::plan;
use super::redteam::{self, RedteamVerdict};
use super::scheduler;
use super::state::{
    is_terminal, MissionState, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_DRAFT, STATUS_FAILED,
    STATUS_PAUSED, STATUS_RUNNING,
};
use super::tournament;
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
    Pause {
        reason: Option<String>,
    },
    Resume,
    Cancel {
        reason: Option<String>,
    },
    OpenGate {
        stage_id: String,
        kind: String,
        name: String,
    },
    DecideGate {
        gate_id: String,
        decision: String,
        result: Option<Value>,
        decided_by: String,
    },
    SubmitReview {
        gate_id: String,
        review: ReviewInput,
        decided_by: String,
    },
    OpenInbox {
        kind: String,
        blocking: bool,
        payload: Value,
    },
    AnswerInbox {
        item_id: String,
        answer: Value,
    },
    AddTasks {
        plan_version: i64,
        tasks: Vec<TaskCard>,
    },
    StartAttempt {
        attempt_id: String,
        run_id: Option<String>,
        snap_start: Option<String>,
    },
    SubmitAttempt {
        attempt_id: String,
        changed_files: Vec<String>,
        summary: String,
        tokens: i64,
        cost_usd: f64,
    },
    AcceptAttempt {
        attempt_id: String,
    },
    RejectAttempt {
        attempt_id: String,
        reason: String,
    },
    FailAttempt {
        attempt_id: String,
        reason: String,
    },
    SteerAttempt {
        attempt_id: String,
        message: String,
    },
    TakeoverStart {
        attempt_id: String,
    },
    TakeoverEnd {
        attempt_id: String,
        summary: Option<String>,
    },
    Rollback {
        target_stage_id: String,
        reason: Option<String>,
    },
    SendMessage {
        text: String,
        model: Option<String>,
        thinking_level: Option<String>,
        approval_policy: Option<String>,
    },
    FailFollowUp {
        reason: String,
    },
    SetConfirmMode {
        mode: String,
    },
    PostBlackboard {
        kind: String,
        key: String,
        value: Value,
        author: String,
        evidence: Vec<String>,
        expected_version: Option<i64>,
    },
    ProposePlanChange {
        proposal: PlanProposal,
    },
    DecidePlanChange {
        proposal_id: String,
        approved: bool,
        feedback: Option<String>,
    },
    StartTournament {
        task_id: String,
        variants: Vec<TournamentVariantInput>,
        mode: Option<String>,
    },
    JudgeTournament {
        tournament_id: String,
        ranking: Vec<String>,
        rationale: Option<String>,
    },
    SubmitRedteamReport {
        gate_id: String,
        report: RedteamReport,
    },
    RecordAttemptVerification {
        attempt_id: String,
        verification: super::events::AttemptVerification,
    },
    AdoptFork {
        child_id: String,
        snapshot: Value,
    },
}

/// Requeues `failed` tasks that have no active attempt when a user explicitly resumes
/// or sends follow-up instructions on a paused/cancelled mission. `scheduler::reconcile_events`
/// then dispatches fresh attempts in the same transaction (each human trigger yields at most
/// one retry round; subsequent verification failures hit triage pause again instead of looping).
fn requeue_failed_tasks_events(s: &MissionState) -> Vec<MissionEvent> {
    let mut out = Vec::new();
    for t in &s.tasks {
        if t.status != "failed" {
            continue;
        }
        let has_active = s.attempts.iter().any(|a| {
            a.task_id.as_deref() == Some(t.id.as_str())
                && matches!(
                    a.status.as_str(),
                    "queued" | "running" | "takeover" | "submitted"
                )
        });
        if !has_active {
            out.push(MissionEvent::TaskReady {
                task_id: t.id.clone(),
            });
        }
    }
    out
}

fn failed_gate_summary(s: &MissionState) -> String {
    let mut lines: Vec<String> = s
        .findings
        .iter()
        .rev()
        .take(5)
        .map(|f| match &f.evidence {
            Some(ev) if !ev.trim().is_empty() => format!("- {} (evidence: {})", f.message, ev),
            _ => format!("- {}", f.message),
        })
        .collect();
    lines.reverse();
    if lines.is_empty() {
        if let Some(g) = s.gates.iter().find(|g| g.status == "failed") {
            return format!("门禁 {} 未通过 (result: {})", g.name, g.result);
        }
        return "门禁未通过".into();
    }
    lines.join("\n").chars().take(1200).collect()
}

fn non_null(v: Value) -> Value {
    if v.is_null() {
        json!({})
    } else {
        v
    }
}

pub fn decide(state: Option<&MissionState>, cmd: &Command) -> Result<Vec<MissionEvent>, String> {
    match cmd {
        Command::FailFollowUp { reason } => Ok(vec![MissionEvent::MissionFollowUpFailed {
            reason: reason.clone(),
        }]),
        Command::SetConfirmMode { mode } => {
            if !matches!(mode.as_str(), "auto" | "key" | "strict") {
                return Err(format!("invalid confirm mode: {mode}"));
            }
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let mut policy = s.policy.clone();
            if let Some(obj) = policy.as_object_mut() {
                obj.insert("confirmMode".into(), json!(mode));
            }
            Ok(vec![MissionEvent::PolicyUpdated { policy }])
        }
        Command::Create {
            project_id,
            title,
            objective,
            pipeline: pipe,
            autonomy,
            policy,
            budget,
        } => {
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
            let title = if title.trim().is_empty() {
                pipeline::default_title(objective)
            } else {
                title.trim().to_string()
            };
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
                MissionEvent::StageStarted {
                    stage_id: first.id.clone(),
                },
            ])
        }
        Command::Pause { reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_RUNNING {
                return Err(format!("cannot pause mission in status {}", s.status));
            }
            let pause_reason = reason.clone().unwrap_or_else(|| "user".to_string());
            let mut events = Vec::new();
            for a in s.attempts.iter().filter(|a| {
                matches!(
                    a.status.as_str(),
                    "queued" | "running" | "takeover" | "submitted"
                )
            }) {
                events.push(MissionEvent::AttemptAborted {
                    attempt_id: a.id.clone(),
                    reason: format!("paused: {pause_reason}"),
                });
                if a.reserved_tokens != 0 || a.reserved_cost_usd != 0.0 {
                    events.push(MissionEvent::BudgetReleased {
                        attempt_id: a.id.clone(),
                        tokens: a.reserved_tokens,
                        cost_usd: a.reserved_cost_usd,
                    });
                }
                if let Some(task) = s.tasks.iter().find(|t| Some(&t.id) == a.task_id.as_ref()) {
                    if matches!(task.status.as_str(), "running" | "verifying") {
                        events.push(MissionEvent::TaskReady {
                            task_id: task.id.clone(),
                        });
                    }
                }
            }
            events.push(MissionEvent::MissionPaused {
                reason: pause_reason,
            });
            Ok(events)
        }
        Command::Resume => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_PAUSED && s.status != STATUS_CANCELLED {
                return Err(format!("cannot resume mission in status {}", s.status));
            }
            let has_failed_tasks = s.tasks.iter().any(|t| t.status == "failed");
            let has_failed_gates = s.gates.iter().any(|g| g.status == "failed");
            if has_failed_gates && !has_failed_tasks {
                return Ok(vec![MissionEvent::MissionFollowUpStarted {
                    objective: format!(
                        "根据评审/验证门禁未通过的记录修复问题：\n{}",
                        failed_gate_summary(s)
                    ),
                }]);
            }
            let mut events = vec![MissionEvent::MissionResumed];
            events.extend(requeue_failed_tasks_events(s));
            Ok(events)
        }
        Command::Cancel { reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status == STATUS_COMPLETED
                || s.status == STATUS_FAILED
                || s.status == STATUS_CANCELLED
            {
                return Err(format!("mission already {}", s.status));
            }
            let mut events = Vec::new();
            let cancel_reason = reason.clone().unwrap_or_else(|| "cancelled".into());
            for a in s.attempts.iter().filter(|a| {
                matches!(
                    a.status.as_str(),
                    "queued" | "running" | "takeover" | "submitted"
                )
            }) {
                events.push(MissionEvent::AttemptAborted {
                    attempt_id: a.id.clone(),
                    reason: cancel_reason.clone(),
                });
                if a.reserved_tokens != 0 || a.reserved_cost_usd != 0.0 {
                    events.push(MissionEvent::BudgetReleased {
                        attempt_id: a.id.clone(),
                        tokens: a.reserved_tokens,
                        cost_usd: a.reserved_cost_usd,
                    });
                }
                if let Some(task) = s.tasks.iter().find(|t| Some(&t.id) == a.task_id.as_ref()) {
                    if matches!(task.status.as_str(), "running" | "verifying") {
                        events.push(MissionEvent::TaskReady {
                            task_id: task.id.clone(),
                        });
                    }
                }
            }
            events.push(MissionEvent::MissionCancelled {
                reason: reason.clone(),
            });
            Ok(events)
        }
        Command::SendMessage {
            text,
            model,
            thinking_level,
            approval_policy,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let text = text.trim();
            if text.is_empty() {
                return Err("message text is required".into());
            }
            let mut events = vec![MissionEvent::MissionMessage {
                text: text.to_string(),
                model: model.clone(),
                thinking_level: thinking_level.clone(),
                approval_policy: approval_policy.clone(),
            }];
            match s.status.as_str() {
                "draft" => {
                    events.push(MissionEvent::MissionStarted);
                    if let Some(stage) = s.stages.iter().find(|st| st.status == "pending") {
                        events.push(MissionEvent::StageStarted {
                            stage_id: stage.id.clone(),
                        });
                    }
                }
                "paused" | "cancelled" => {
                    let has_failed_tasks = s.tasks.iter().any(|t| t.status == "failed");
                    let has_failed_gates = s.gates.iter().any(|g| g.status == "failed");
                    if has_failed_gates && !has_failed_tasks {
                        events.push(MissionEvent::MissionFollowUpStarted {
                            objective: text.to_string(),
                        });
                    } else {
                        events.push(MissionEvent::MissionResumed);
                        events.extend(requeue_failed_tasks_events(s));
                    }
                }
                "running"
                    if s.stages.iter().any(|st| {
                        st.kind == "plan" && (st.status == "gating" || st.status == "running")
                    }) =>
                {
                    let in_human_plan_gate = s.gates.iter().any(|g| {
                        matches!(g.status.as_str(), "waiting_human" | "waiting_review")
                            && s.stages
                                .iter()
                                .any(|st| st.id == g.stage_id && st.kind == "plan")
                    });
                    if in_human_plan_gate {
                        // User gave plan revision feedback during approval: answer that gate
                        // and reopen planning with the feedback included.
                        for item in &s.inbox {
                            if item.status == "open" {
                                if let Some(gid) =
                                    item.payload.get("gateId").and_then(|v| v.as_str())
                                {
                                    if let Some(g) = s
                                        .gates
                                        .iter()
                                        .find(|g| g.id == gid && g.status == "waiting_human")
                                    {
                                        events.push(MissionEvent::GateFinished {
                                            gate_id: g.id.clone(),
                                            status: "passed".to_string(),
                                            result: Some(json!({"revisedByMessage": true})),
                                            decided_by: Some("user".into()),
                                        });
                                    }
                                }
                            }
                            if item.status == "open" {
                                events.push(MissionEvent::InboxAnswered {
                                    item_id: item.id.clone(),
                                    answer: json!({"decision": "feedback", "feedback": text}),
                                });
                            }
                        }
                        if let Some(pstage) = s.stages.iter().find(|st| st.kind == "plan") {
                            events.push(MissionEvent::MissionRolledBack {
                                target_stage_id: pstage.id.clone(),
                                reason: Some(format!("根据补充意见调整计划：{text}")),
                            });
                        }
                    }
                }
                "completed" | "failed" => events.push(MissionEvent::MissionFollowUpStarted {
                    objective: text.to_string(),
                }),
                "running" => {
                    for a in s
                        .attempts
                        .iter()
                        .filter(|a| matches!(a.status.as_str(), "queued" | "running"))
                    {
                        events.push(MissionEvent::AttemptSteered {
                            attempt_id: a.id.clone(),
                            message: text.to_string(),
                        });
                    }
                }
                other => return Err(format!("cannot send message in status {other}")),
            }
            Ok(events)
        }
        Command::OpenGate {
            stage_id,
            kind,
            name,
        } => {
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
        Command::DecideGate {
            gate_id,
            decision,
            result,
            decided_by,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let gate = s
                .gates
                .iter()
                .find(|g| &g.id == gate_id)
                .ok_or_else(|| format!("gate not found: {gate_id}"))?;
            if gate.status != "waiting_human" {
                return Err(format!(
                    "gate {} is not waiting for human decision (status={})",
                    gate_id, gate.status
                ));
            }
            let decision_lower = decision.to_ascii_lowercase();
            let is_revise_feedback = decision_lower.starts_with("feedback");
            if is_revise_feedback && gate.name == "plan_approval" {
                // Rejecting a plan with feedback revises it instead of failing the mission.
                let feedback = result
                    .as_ref()
                    .and_then(|r| r.get("feedback").and_then(|v| v.as_str()))
                    .unwrap_or("请调整计划")
                    .trim()
                    .to_string();
                let mut events = vec![
                    MissionEvent::GateFinished {
                        gate_id: gate_id.to_string(),
                        status: "passed".to_string(),
                        result: Some(json!({"revised": true, "feedback": feedback})),
                        decided_by: Some(decided_by.clone()),
                    },
                    MissionEvent::MissionMessage {
                        text: format!("对计划方案的修改意见：{feedback}"),
                        model: None,
                        thinking_level: None,
                        approval_policy: None,
                    },
                    MissionEvent::MissionRolledBack {
                        target_stage_id: gate.stage_id.clone(),
                        reason: Some(format!("用户调整计划：{feedback}")),
                    },
                ];
                for item in &s.inbox {
                    if item.status == "open"
                        && item.payload.get("gateId").and_then(|v| v.as_str())
                            == Some(gate_id.as_str())
                    {
                        events.push(MissionEvent::InboxAnswered {
                            item_id: item.id.clone(),
                            answer: json!({"decision": "feedback", "feedback": feedback}),
                        });
                    }
                }
                // Rollback marks gates of this stage stale and reopens plan with iteration + 1.
                return Ok(events);
            }
            let passed = matches!(
                decision.as_str(),
                "pass" | "passed" | "approve" | "approved"
            );
            if !passed && gate.name == "plan_approval" {
                let feedback = result
                    .as_ref()
                    .and_then(|r| r.get("feedback").and_then(|v| v.as_str()))
                    .filter(|f| !f.trim().is_empty())
                    .unwrap_or("用户希望调整计划");
                let mut events = vec![
                    MissionEvent::GateFinished {
                        gate_id: gate_id.to_string(),
                        status: "passed".to_string(),
                        result: Some(json!({"revised": true, "feedback": feedback})),
                        decided_by: Some(decided_by.clone()),
                    },
                    MissionEvent::MissionMessage {
                        text: format!("对计划方案的修改意见：{feedback}"),
                        model: None,
                        thinking_level: None,
                        approval_policy: None,
                    },
                    MissionEvent::MissionRolledBack {
                        target_stage_id: gate.stage_id.clone(),
                        reason: Some(format!("用户调整计划：{feedback}")),
                    },
                ];
                for item in &s.inbox {
                    if item.status == "open"
                        && item.payload.get("gateId").and_then(|v| v.as_str())
                            == Some(gate_id.as_str())
                    {
                        events.push(MissionEvent::InboxAnswered {
                            item_id: item.id.clone(),
                            answer: json!({"decision": "feedback", "feedback": feedback}),
                        });
                    }
                }
                return Ok(events);
            }
            let mut events = vec![MissionEvent::GateFinished {
                gate_id: gate_id.clone(),
                status: if passed { "passed" } else { "failed" }.to_string(),
                result: result.clone(),
                decided_by: Some(decided_by.clone()),
            }];
            // Answer any open inbox items bound to this gate.
            for item in &s.inbox {
                if item.status == "open"
                    && item.payload.get("gateId").and_then(|v| v.as_str()) == Some(gate_id.as_str())
                {
                    events.push(MissionEvent::InboxAnswered {
                        item_id: item.id.clone(),
                        answer: json!({"decision": if passed { "pass" } else { "fail" }, "result": result}),
                    });
                }
            }
            if !passed {
                events.push(MissionEvent::StageFailed {
                    stage_id: gate.stage_id.clone(),
                    reason: format!("gate {gate_id} rejected"),
                });
                events.push(MissionEvent::MissionFailed {
                    reason: format!("gate {gate_id} rejected"),
                });
            }
            Ok(events)
        }
        Command::SubmitReview {
            gate_id,
            review,
            decided_by,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let gate = s
                .gates
                .iter()
                .find(|g| &g.id == gate_id)
                .ok_or_else(|| format!("gate not found: {gate_id}"))?;
            if gate.status != "waiting_review" {
                return Err(format!(
                    "gate {} is not waiting for review (status={})",
                    gate_id, gate.status
                ));
            }
            let required = judge::required_checks(&gate.name);
            match judge::judge_review(review, &required) {
                Verdict::Invalid(msg) => Err(format!("review invalid: {msg}")),
                Verdict::Incomplete(missing) => Err(format!(
                    "review incomplete, missing checks: {}",
                    missing.join(", ")
                )),
                Verdict::WaitingHuman => {
                    let item_id = format!("inbox-{}-esc", gate_id);
                    if s.inbox
                        .iter()
                        .any(|i| i.id == item_id && i.status == "open")
                    {
                        Ok(Vec::new())
                    } else {
                        // Transition to waiting_human (like redteam WaitingHuman) so the human's
                        // Inbox decision can be applied via Command::DecideGate; leaving the gate
                        // in waiting_review made every Inbox answer fail validation.
                        Ok(vec![
                            MissionEvent::GateWaitingHuman {
                                gate_id: gate_id.clone(),
                            },
                            MissionEvent::InboxOpened {
                                item: InboxSeed {
                                    id: item_id,
                                    kind: "escalation".to_string(),
                                    blocking: true,
                                    payload: json!({"gateId": gate_id, "escalations": review.escalations}),
                                },
                            },
                        ])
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
                    MissionEvent::MissionFailed {
                        reason: format!("review revise: {}", blockers.join("; ")),
                    },
                ]),
                Verdict::Approve => Ok(vec![MissionEvent::GateFinished {
                    gate_id: gate_id.clone(),
                    status: "passed".into(),
                    result: Some(json!({"verdict": "approve"})),
                    decided_by: Some(decided_by.clone()),
                }]),
            }
        }
        Command::OpenInbox {
            kind,
            blocking,
            payload,
        } => {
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
            let item = s
                .inbox
                .iter()
                .find(|i| &i.id == item_id)
                .ok_or_else(|| format!("inbox item not found: {item_id}"))?;
            if item.status != "open" {
                return Err(format!("inbox item already {}", item.status));
            }
            let mut events = vec![MissionEvent::InboxAnswered {
                item_id: item_id.clone(),
                answer: answer.clone(),
            }];
            if matches!(
                item.kind.as_str(),
                "triage" | "env" | "replan" | "planner_error"
            ) {
                let raw_action = answer
                    .as_str()
                    .or_else(|| answer.get("action").and_then(|v| v.as_str()))
                    .or_else(|| answer.get("decision").and_then(|v| v.as_str()))
                    .unwrap_or("")
                    .trim();
                let lower = raw_action.to_lowercase();
                let note = answer
                    .get("note")
                    .or_else(|| answer.get("feedback"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                let task_id = item
                    .payload
                    .get("taskId")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if matches!(lower.as_str(), "pause" | "暂停") {
                    if s.status == STATUS_RUNNING {
                        events.push(MissionEvent::MissionPaused {
                            reason: if note.is_empty() {
                                "人工处理选择暂停任务".into()
                            } else {
                                note.to_string()
                            },
                        });
                    }
                } else if matches!(lower.as_str(), "abort" | "cancel" | "reject" | "取消" | "终止") {
                    if !is_terminal(&s.status) {
                        events.push(MissionEvent::MissionCancelled {
                            reason: Some(if note.is_empty() {
                                "人工处理选择终止任务".into()
                            } else {
                                note.to_string()
                            }),
                        });
                    }
                } else if matches!(lower.as_str(), "skip" | "跳过") {
                    if let Some(tid) = task_id {
                        if s.tasks.iter().any(|t| t.id == tid && t.status == "failed") {
                            events.push(MissionEvent::TaskStaled {
                                task_id: tid,
                                reason: "人工选择跳过失败任务".into(),
                            });
                        }
                    }
                    if s.status == STATUS_PAUSED {
                        events.push(MissionEvent::MissionResumed);
                    }
                } else {
                    // Retry / continue / approve / free-form guidance text: attach guidance and re-queue failed task.
                    let guidance = if !note.is_empty() {
                        Some(note.to_string())
                    } else if !raw_action.is_empty()
                        && !matches!(
                            lower.as_str(),
                            "retry" | "continue" | "approve" | "pass" | "ok" | "yes" | "重试" | "继续" | "通过"
                        )
                    {
                        Some(raw_action.to_string())
                    } else {
                        None
                    };
                    if let Some(text) = guidance {
                        events.push(MissionEvent::MissionMessage {
                            text,
                            model: None,
                            thinking_level: None,
                            approval_policy: None,
                        });
                    }
                    if let Some(tid) = task_id {
                        if let Some(task) = s.tasks.iter().find(|t| t.id == tid && t.status == "failed") {
                            events.push(MissionEvent::TaskAdded {
                                plan_version: s.plan_version.max(1),
                                task: task.card.clone(),
                            });
                        }
                    }
                    if s.status == STATUS_PAUSED {
                        events.push(MissionEvent::MissionResumed);
                    }
                }
            }
            Ok(events)
        }
        Command::AddTasks {
            plan_version,
            tasks,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if is_terminal(&s.status) {
                return Err(format!("mission already {}", s.status));
            }
            let is_delta = s.pending_followup.is_some()
                || (!s.tasks.is_empty()
                    && s.tasks.iter().all(|t| t.status == "merged")
                    && s.tasks.iter().any(|t| t.plan_version < *plan_version));
            let existing: Vec<String> = s
                .tasks
                .iter()
                .filter(|t| t.status != "stale")
                .map(|t| t.id.clone())
                .collect();
            if is_delta {
                // Remap model-generated ids (T1, T2...) to fresh ids so existing merged
                // tasks are never overwritten by an incremental follow-up.
                let max_num = existing
                    .iter()
                    .filter_map(|id| id.trim_start_matches('T').parse::<i64>().ok())
                    .max()
                    .unwrap_or(0);
                let mut next_num = max_num.max(0) + 1;
                let mut map = std::collections::HashMap::new();
                for task in tasks.iter() {
                    while existing.iter().any(|id| id == &format!("T{next_num}"))
                        || map.values().any(|id| id == &format!("T{next_num}"))
                    {
                        next_num += 1;
                    }
                    let fresh = format!("T{next_num}");
                    next_num += 1;
                    map.insert(task.id.clone(), fresh);
                }
                let merged_ids: Vec<String> = s
                    .tasks
                    .iter()
                    .filter(|t| t.status == "merged")
                    .map(|t| t.id.clone())
                    .collect();
                let remapped: Vec<TaskCard> = tasks
                    .iter()
                    .map(|t| {
                        let mut c = t.clone();
                        let old_id = c.id.clone();
                        c.id = map.get(&old_id).cloned().unwrap_or(old_id);
                        let mut deps = Vec::new();
                        for d in t.depends_on.iter() {
                            if let Some(nd) = map.get(d) {
                                if nd != &c.id && !deps.contains(nd) {
                                    deps.push(nd.clone());
                                }
                            } else if merged_ids.contains(d) && !deps.contains(d) {
                                deps.push(d.clone());
                            }
                        }
                        c.depends_on = deps;
                        c
                    })
                    .collect();
                let locked = scheduler::locked_patterns(s);
                scheduler::validate_plan(&remapped, &existing, &locked)?;
                let effective_version = (*plan_version).max(s.plan_version).max(1);
                return Ok(remapped
                    .into_iter()
                    .map(|task| MissionEvent::TaskAdded {
                        plan_version: effective_version,
                        task,
                    })
                    .collect());
            }
            let locked = scheduler::locked_patterns(s);
            scheduler::validate_plan(tasks, &existing, &locked)?;
            Ok(tasks
                .iter()
                .map(|task| MissionEvent::TaskAdded {
                    plan_version: *plan_version,
                    task: task.clone(),
                })
                .collect())
        }
        Command::StartAttempt {
            attempt_id,
            run_id,
            snap_start,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_RUNNING {
                return Err(format!(
                    "cannot start attempt while mission is {}",
                    s.status
                ));
            }
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "queued" {
                return Err(format!(
                    "attempt {attempt_id} is {}, expected queued",
                    attempt.status
                ));
            }
            Ok(vec![MissionEvent::AttemptStarted {
                attempt_id: attempt_id.clone(),
                run_id: run_id.clone(),
                snap_start: snap_start.clone(),
            }])
        }
        Command::SubmitAttempt {
            attempt_id,
            changed_files,
            summary,
            tokens,
            cost_usd,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_RUNNING {
                return Err(format!(
                    "cannot submit attempt while mission is {}",
                    s.status
                ));
            }
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "running" {
                return Err(format!(
                    "attempt {attempt_id} is {}, expected running",
                    attempt.status
                ));
            }
            if *tokens < 0 || *cost_usd < 0.0 {
                return Err("tokens and costUsd must be non-negative".into());
            }
            let task_id = attempt
                .task_id
                .clone()
                .ok_or_else(|| "attempt has no task".to_string())?;
            let task = s
                .tasks
                .iter()
                .find(|t| t.id == task_id)
                .ok_or_else(|| format!("task not found: {task_id}"))?;
            let locked = scheduler::locked_patterns(s);
            let release = MissionEvent::BudgetReleased {
                attempt_id: attempt_id.clone(),
                tokens: attempt.reserved_tokens,
                cost_usd: attempt.reserved_cost_usd,
            };
            let check_result =
                if changed_files.is_empty() && guard::is_verification_only(&task.card) {
                    Ok(())
                } else {
                    guard::check_changes(
                        &attempt.profile,
                        &task.card.write_scope,
                        changed_files,
                        &locked,
                    )
                };
            match check_result {
                Ok(()) => {
                    let mut events = vec![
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
                    ];
                    events.extend(tournament_after_change(s, attempt_id, "submitted"));
                    Ok(events)
                }
                Err(reason) => {
                    if is_tournament_attempt(s, attempt_id) {
                        let mut events = vec![
                            MissionEvent::AttemptRejected {
                                attempt_id: attempt_id.clone(),
                                reason: reason.clone(),
                            },
                            release,
                        ];
                        events.extend(tournament_after_change(s, attempt_id, "rejected"));
                        return Ok(events);
                    }
                    let mut events = vec![
                        MissionEvent::AttemptRejected {
                            attempt_id: attempt_id.clone(),
                            reason: reason.clone(),
                        },
                        MissionEvent::TaskFailed {
                            task_id: task_id.clone(),
                            reason: reason.clone(),
                        },
                        release,
                    ];
                    events.extend(triage::triage_events(
                        s,
                        Some(&task_id),
                        Some(attempt_id),
                        &reason,
                    ));
                    Ok(events)
                }
            }
        }
        Command::AcceptAttempt { attempt_id } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_RUNNING {
                return Err(format!(
                    "cannot accept attempt while mission is {}",
                    s.status
                ));
            }
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "submitted" {
                return Err(format!(
                    "attempt {attempt_id} is {}, expected submitted",
                    attempt.status
                ));
            }
            let task_id = attempt
                .task_id
                .clone()
                .ok_or_else(|| "attempt has no task".to_string())?;
            let task = s
                .tasks
                .iter()
                .find(|t| t.id == task_id)
                .ok_or_else(|| format!("task not found: {task_id}"))?;
            if task.status != "verifying" {
                return Err(format!(
                    "task {task_id} is {}, expected verifying",
                    task.status
                ));
            }
            Ok(vec![
                MissionEvent::AttemptAccepted {
                    attempt_id: attempt_id.clone(),
                },
                MissionEvent::TaskMerged { task_id },
            ])
        }
        Command::RejectAttempt { attempt_id, reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "submitted" {
                return Err(format!(
                    "attempt {attempt_id} is {}, expected submitted",
                    attempt.status
                ));
            }
            let task_id = attempt
                .task_id
                .clone()
                .ok_or_else(|| "attempt has no task".to_string())?;
            let mut events = vec![
                MissionEvent::AttemptRejected {
                    attempt_id: attempt_id.clone(),
                    reason: reason.clone(),
                },
                MissionEvent::TaskFailed {
                    task_id: task_id.clone(),
                    reason: reason.clone(),
                },
            ];
            events.extend(triage::triage_events(
                s,
                Some(&task_id),
                Some(attempt_id),
                reason,
            ));
            Ok(events)
        }
        Command::FailAttempt { attempt_id, reason } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "queued" && attempt.status != "running" {
                return Err(format!(
                    "attempt {attempt_id} is {}, cannot fail",
                    attempt.status
                ));
            }
            let task_id = attempt
                .task_id
                .clone()
                .ok_or_else(|| "attempt has no task".to_string())?;
            let release = MissionEvent::BudgetReleased {
                attempt_id: attempt_id.clone(),
                tokens: attempt.reserved_tokens,
                cost_usd: attempt.reserved_cost_usd,
            };
            if is_tournament_attempt(s, attempt_id) {
                let mut events = vec![
                    MissionEvent::AttemptAborted {
                        attempt_id: attempt_id.clone(),
                        reason: reason.clone(),
                    },
                    release,
                ];
                events.extend(tournament_after_change(s, attempt_id, "aborted"));
                return Ok(events);
            }
            let mut events = vec![
                MissionEvent::AttemptAborted {
                    attempt_id: attempt_id.clone(),
                    reason: reason.clone(),
                },
                MissionEvent::TaskFailed {
                    task_id: task_id.clone(),
                    reason: reason.clone(),
                },
                release,
            ];
            events.extend(triage::triage_events(
                s,
                Some(&task_id),
                Some(attempt_id),
                reason,
            ));
            Ok(events)
        }
        Command::SteerAttempt {
            attempt_id,
            message,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if message.trim().is_empty() {
                return Err("steer message is required".into());
            }
            let attempt = find_attempt(s, attempt_id)?;
            if !matches!(attempt.status.as_str(), "queued" | "running") {
                return Err(format!(
                    "attempt {attempt_id} is not running (status={})",
                    attempt.status
                ));
            }
            Ok(vec![MissionEvent::AttemptSteered {
                attempt_id: attempt_id.clone(),
                message: message.trim().to_string(),
            }])
        }
        Command::TakeoverStart { attempt_id } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "running" && attempt.status != "queued" {
                return Err(format!(
                    "attempt {attempt_id} cannot be taken over (status={})",
                    attempt.status
                ));
            }
            Ok(vec![MissionEvent::AttemptTakeoverStarted {
                attempt_id: attempt_id.clone(),
            }])
        }
        Command::TakeoverEnd {
            attempt_id,
            summary,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let attempt = find_attempt(s, attempt_id)?;
            if attempt.status != "takeover" {
                return Err(format!(
                    "attempt {attempt_id} is not in takeover (status={})",
                    attempt.status
                ));
            }
            Ok(vec![MissionEvent::AttemptTakeoverEnded {
                attempt_id: attempt_id.clone(),
                summary: summary.clone(),
            }])
        }
        Command::Rollback {
            target_stage_id,
            reason,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let target = s
                .stages
                .iter()
                .find(|st| &st.id == target_stage_id)
                .ok_or_else(|| format!("unknown stage: {target_stage_id}"))?;
            if target.status != "passed" {
                return Err(format!(
                    "can only rollback to a passed stage (status={})",
                    target.status
                ));
            }
            let mut events = Vec::new();
            for a in &s.attempts {
                if matches!(
                    a.status.as_str(),
                    "queued" | "running" | "takeover" | "submitted"
                ) {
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
        Command::PostBlackboard {
            kind,
            key,
            value,
            author,
            evidence,
            expected_version,
        } => {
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
                    MissionEvent::PlanChangeApplied {
                        proposal_id,
                        version,
                    },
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
        Command::DecidePlanChange {
            proposal_id,
            approved,
            feedback,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let pending = s
                .plan_proposals
                .iter()
                .find(|p| &p.id == proposal_id)
                .ok_or_else(|| format!("plan proposal not found: {proposal_id}"))?;
            if pending.status != "pending" {
                return Err(format!(
                    "plan proposal {proposal_id} is already {}",
                    pending.status
                ));
            }
            let inbox_ids: Vec<String> = s
                .inbox
                .iter()
                .filter(|i| {
                    i.status == "open"
                        && i.payload.get("proposalId").and_then(|v| v.as_str())
                            == Some(proposal_id.as_str())
                })
                .map(|i| i.id.clone())
                .collect();
            let answer = json!({"decision": if *approved { "approve" } else { "reject" }, "feedback": feedback});
            let mut events = Vec::new();
            if *approved {
                let edit = plan::evaluate_plan_proposal(s, &pending.proposal)?;
                let version = s.plan_version + 1;
                events.push(MissionEvent::PlanVersioned { version });
                events.push(MissionEvent::PlanChangeApplied {
                    proposal_id: proposal_id.clone(),
                    version,
                });
                events.extend(plan::apply_events(&edit, version, &pending.proposal.reason));
            } else {
                events.push(MissionEvent::PlanChangeRejected {
                    proposal_id: proposal_id.clone(),
                    feedback: feedback.clone(),
                });
            }
            for id in inbox_ids {
                events.push(MissionEvent::InboxAnswered {
                    item_id: id,
                    answer: answer.clone(),
                });
            }
            Ok(events)
        }
        Command::StartTournament {
            task_id,
            variants,
            mode,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            if s.status != STATUS_RUNNING {
                return Err(format!("mission is {}, expected running", s.status));
            }
            let task = s
                .tasks
                .iter()
                .find(|t| &t.id == task_id)
                .ok_or_else(|| format!("task not found: {task_id}"))?;
            if !matches!(task.status.as_str(), "ready" | "blocked" | "planned") {
                return Err(format!(
                    "task {task_id} is {}, cannot start tournament",
                    task.status
                ));
            }
            let deps_done = task
                .card
                .depends_on
                .iter()
                .all(|d| s.tasks.iter().any(|t| &t.id == d && t.status == "merged"));
            if !deps_done {
                return Err(format!("task {task_id} dependencies are not merged"));
            }
            if s.tournaments.iter().any(|t| {
                t.task_id == *task_id && matches!(t.status.as_str(), "running" | "judging")
            }) {
                return Err(format!("task {task_id} already has an active tournament"));
            }
            let resolved = tournament::resolve_variants(s, task_id, variants)?;
            let (est_tokens, est_cost) = tournament::estimate(&task.card);
            let total_tokens = est_tokens * resolved.len() as i64;
            let total_cost = est_cost * resolved.len() as f64;
            if !scheduler::budget_allows(s, total_tokens, total_cost) {
                return Err("insufficient budget for tournament".into());
            }
            let tournament_id = format!("tour-{}", s.tournaments.len() + 1);
            let stage_id = s.active_stage().map(|st| st.id.clone()).unwrap_or_default();
            let profile = if task.card.profile.is_empty() {
                "worker".to_string()
            } else {
                task.card.profile.clone()
            };
            let mut events = vec![MissionEvent::TournamentStarted {
                tournament_id,
                task_id: task_id.clone(),
                mode: tournament::competition_mode(s, mode.as_deref()),
                variants: resolved.clone(),
            }];
            events.push(MissionEvent::TaskStarted {
                task_id: task_id.clone(),
            });
            for v in &resolved {
                events.push(MissionEvent::AttemptQueued {
                    attempt: super::events::AttemptSeed {
                        id: v.attempt_id.clone(),
                        task_id: task_id.clone(),
                        stage_id: stage_id.clone(),
                        role: "worker".into(),
                        profile: profile.clone(),
                        model: v.model.clone(),
                        variant: Some(v.label.clone()),
                    },
                });
                events.push(MissionEvent::BudgetReserved {
                    attempt_id: v.attempt_id.clone(),
                    tokens: est_tokens,
                    cost_usd: est_cost,
                });
            }
            Ok(events)
        }
        Command::JudgeTournament {
            tournament_id,
            ranking,
            rationale,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let tour = s
                .tournaments
                .iter()
                .find(|t| &t.id == tournament_id)
                .ok_or_else(|| format!("tournament not found: {tournament_id}"))?;
            if !matches!(tour.status.as_str(), "running" | "judging") {
                return Err(format!(
                    "tournament {tournament_id} is already {}",
                    tour.status
                ));
            }
            if ranking.is_empty() {
                return Err("ranking must not be empty".into());
            }
            let submitted: Vec<&str> = tour
                .variants
                .iter()
                .filter_map(|v| {
                    let att = s.attempts.iter().find(|a| a.id == v.attempt_id)?;
                    if att.status == "submitted" {
                        Some(v.label.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            if submitted.is_empty() {
                return Err("no submitted variants to judge".into());
            }
            for label in ranking {
                if !submitted.contains(&label.as_str()) {
                    return Err(format!("variant {label} is not a submitted candidate"));
                }
            }
            let winner_label = &ranking[0];
            let winner = tour
                .variants
                .iter()
                .find(|v| &v.label == winner_label)
                .ok_or_else(|| format!("unknown variant label: {winner_label}"))?;
            let task_id = tour.task_id.clone();
            let mut events = vec![
                MissionEvent::TournamentJudged {
                    tournament_id: tournament_id.clone(),
                    ranking: ranking.clone(),
                    winner_attempt_id: winner.attempt_id.clone(),
                    rationale: rationale.clone(),
                },
                MissionEvent::AttemptAccepted {
                    attempt_id: winner.attempt_id.clone(),
                },
                MissionEvent::TaskMerged { task_id },
            ];
            for v in &tour.variants {
                if v.attempt_id != winner.attempt_id {
                    if let Some(att) = s.attempts.iter().find(|a| a.id == v.attempt_id) {
                        if att.status == "submitted" {
                            events.push(MissionEvent::AttemptSuperseded {
                                attempt_id: v.attempt_id.clone(),
                            });
                        }
                    }
                }
            }
            Ok(events)
        }
        Command::SubmitRedteamReport { gate_id, report } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            let gate = s
                .gates
                .iter()
                .find(|g| &g.id == gate_id)
                .ok_or_else(|| format!("gate not found: {gate_id}"))?;
            if gate.name != "redteam" {
                return Err(format!("gate {gate_id} is not a redteam gate"));
            }
            if gate.status != "waiting_review" {
                return Err(format!(
                    "redteam gate is {}, expected waiting_review",
                    gate.status
                ));
            }
            match redteam::validate_report(report)? {
                RedteamVerdict::Pass { total } => Ok(vec![MissionEvent::GateFinished {
                    gate_id: gate_id.clone(),
                    status: "passed".into(),
                    result: Some(json!({"attacks": total, "breaches": 0})),
                    decided_by: Some("redteam".into()),
                }]),
                RedteamVerdict::WaitingHuman(uncertain) => Ok(vec![
                    MissionEvent::GateWaitingHuman {
                        gate_id: gate_id.clone(),
                    },
                    MissionEvent::InboxOpened {
                        item: InboxSeed {
                            id: format!("inbox-{gate_id}-rt"),
                            kind: "redteam".into(),
                            blocking: true,
                            payload: json!({"gateId": gate_id, "uncertain": uncertain}),
                        },
                    },
                ]),
                RedteamVerdict::Breaches(breaches) => {
                    let mut events = Vec::new();
                    let mut staled: Vec<String> = Vec::new();
                    let mut finding_ids: Vec<String> = Vec::new();
                    for (idx, attack) in breaches.iter().enumerate() {
                        let target_task = attack.target_ac.as_ref().and_then(|ac| {
                            s.tasks
                                .iter()
                                .find(|t| {
                                    t.card.ac_ids.iter().any(|a| a == ac)
                                        && !matches!(t.status.as_str(), "stale" | "superseded")
                                })
                                .map(|t| t.id.clone())
                        });
                        let finding_id = format!("finding-{}", s.findings.len() + idx + 1);
                        finding_ids.push(finding_id.clone());
                        events.push(MissionEvent::FindingOpened {
                            finding: FindingSeed {
                                id: finding_id,
                                source: "redteam".into(),
                                category: attack.kind.clone(),
                                severity: "blocker".into(),
                                target: attack.target_ac.clone(),
                                message: attack
                                    .message
                                    .clone()
                                    .unwrap_or_else(|| format!("redteam breach ({})", attack.kind)),
                                evidence: attack.repro.clone(),
                            },
                        });
                        events.push(MissionEvent::RegressionTestAdded {
                            test: RegressionTestSeed {
                                id: format!("reg-{}", s.regression_tests.len() + idx + 1),
                                attack_id: Some(attack.id.clone()),
                                task_id: target_task.clone(),
                                kind: attack.kind.clone(),
                                repro: attack.repro.clone(),
                            },
                        });
                        if let Some(tid) = target_task {
                            if !staled.contains(&tid) {
                                staled.push(tid);
                            }
                        }
                    }
                    for tid in &staled {
                        events.push(MissionEvent::TaskStaled {
                            task_id: tid.clone(),
                            reason: format!("redteam breach ({})", breaches.len()),
                        });
                    }
                    events.push(MissionEvent::GateFinished {
                        gate_id: gate_id.clone(),
                        status: "failed".into(),
                        result: Some(json!({
                            "breaches": breaches.iter().map(|b| b.id.clone()).collect::<Vec<_>>(),
                            "findings": finding_ids,
                        })),
                        decided_by: Some("redteam".into()),
                    });
                    Ok(events)
                }
            }
        }
        Command::AdoptFork { child_id, snapshot } => {
            if child_id.trim().is_empty() {
                return Err("childId is required".into());
            }
            if serde_json::from_value::<MissionState>(snapshot.clone()).is_err() {
                return Err("invalid fork snapshot".into());
            }
            Ok(vec![MissionEvent::ForkAdopted {
                child_id: child_id.clone(),
                snapshot: snapshot.clone(),
            }])
        }
        Command::RecordAttemptVerification {
            attempt_id,
            verification,
        } => {
            let s = state.ok_or_else(|| "mission not found".to_string())?;
            find_attempt(s, attempt_id)?;
            Ok(vec![MissionEvent::AttemptVerificationRecorded {
                attempt_id: attempt_id.clone(),
                verification: verification.clone(),
            }])
        }
    }
}

fn is_tournament_attempt(state: &MissionState, attempt_id: &str) -> bool {
    state.tournaments.iter().any(|t| {
        matches!(t.status.as_str(), "running" | "judging")
            && t.variants.iter().any(|v| v.attempt_id == attempt_id)
    })
}

fn tournament_after_change(
    state: &MissionState,
    attempt_id: &str,
    new_status: &str,
) -> Vec<MissionEvent> {
    let Some(tour) = state
        .tournaments
        .iter()
        .find(|t| t.variants.iter().any(|v| v.attempt_id == attempt_id))
    else {
        return vec![];
    };
    if !matches!(tour.status.as_str(), "running" | "judging") {
        return vec![];
    }
    let terminal = ["submitted", "rejected", "aborted", "superseded", "lost"];
    let mut any_submitted = false;
    let mut all_terminal = true;
    for v in &tour.variants {
        let st = if v.attempt_id == attempt_id {
            new_status
        } else {
            state
                .attempts
                .iter()
                .find(|a| a.id == v.attempt_id)
                .map(|a| a.status.as_str())
                .unwrap_or("missing")
        };
        if st == "submitted" {
            any_submitted = true;
        }
        if !terminal.contains(&st) {
            all_terminal = false;
        }
    }
    if !all_terminal {
        return vec![];
    }
    if any_submitted {
        if tour.status == "running" {
            vec![MissionEvent::TournamentJudging {
                tournament_id: tour.id.clone(),
            }]
        } else {
            vec![]
        }
    } else {
        vec![MissionEvent::TaskFailed {
            task_id: tour.task_id.clone(),
            reason: "all tournament variants failed".into(),
        }]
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
