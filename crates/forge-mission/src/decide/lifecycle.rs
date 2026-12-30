use serde_json::{json, Value};

use super::Command;
use crate::events::MissionEvent;
use crate::pipeline;
use crate::state::{
    is_failure_inbox, MissionState, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_DRAFT,
    STATUS_FAILED, STATUS_PAUSED, STATUS_RUNNING,
};

pub(super) fn handle(
    state: Option<&MissionState>,
    cmd: &Command,
) -> Result<Vec<MissionEvent>, String> {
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
                // Resume the same verified result, including partially installed files.
                !a.pending_merge()
                    && matches!(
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
        _ => unreachable!("command routed to wrong decide submodule"),
    }
}

/// Requeues `failed` tasks that have no active attempt when a user explicitly resumes
/// or sends follow-up instructions on a paused/cancelled mission. `scheduler::reconcile_events`
/// then dispatches fresh attempts in the same transaction (each human trigger yields at most
/// one retry round; subsequent verification failures hit triage pause again instead of looping).
fn requeue_failed_tasks_events(s: &MissionState) -> Vec<MissionEvent> {
    let mut out = Vec::new();
    let mut requeued = Vec::new();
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
            requeued.push(t.id.as_str());
            out.push(MissionEvent::TaskReady {
                task_id: t.id.clone(),
            });
        }
    }
    for item in s.inbox.iter().filter(|i| {
        i.status == "open"
            && is_failure_inbox(&i.kind)
            && i.payload
                .get("taskId")
                .and_then(|v| v.as_str())
                .is_some_and(|id| requeued.contains(&id))
    }) {
        out.push(MissionEvent::InboxAnswered {
            item_id: item.id.clone(),
            answer: json!({"decision": "resume"}),
        });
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
