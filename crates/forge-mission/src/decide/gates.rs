use serde_json::json;

use super::Command;
use crate::events::{
    FindingSeed, GateSeed, InboxSeed, MissionEvent, RegressionTestSeed,
};
use crate::judge::{self, Verdict};
use crate::redteam::{self, RedteamVerdict};
use crate::state::{is_failure_inbox, is_terminal, MissionState, STATUS_PAUSED, STATUS_RUNNING};

pub(super) fn handle(
    state: Option<&MissionState>,
    cmd: &Command,
) -> Result<Vec<MissionEvent>, String> {
    match cmd {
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
            if is_failure_inbox(&item.kind) {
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
                        let reason = if note.is_empty() {
                            "人工处理选择暂停任务"
                        } else {
                            note
                        };
                        let pause = Command::Pause {
                            reason: Some(reason.into()),
                        };
                        events.extend(super::lifecycle::handle(state, &pause)?);
                    }
                } else if matches!(lower.as_str(), "abort" | "cancel" | "reject" | "取消" | "终止") {
                    if !is_terminal(&s.status) {
                        let reason = if note.is_empty() {
                            "人工处理选择终止任务"
                        } else {
                            note
                        };
                        let cancel = Command::Cancel {
                            reason: Some(reason.into()),
                        };
                        events.extend(super::lifecycle::handle(state, &cancel)?);
                    }
                } else if matches!(lower.as_str(), "skip" | "跳过") {
                    if let Some(tid) = task_id {
                        if s.tasks.iter().any(|t| t.id == tid && t.status == "failed") {
                            if !s.can_skip(&tid) {
                                return Err(format!("task {tid} cannot be skipped: retry it or stop the mission"));
                            }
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
                // Retrying or skipping settles the task: close its other failure reports too.
                if !matches!(lower.as_str(), "pause" | "暂停" | "abort" | "cancel" | "reject" | "取消" | "终止") {
                    let task = item.payload.get("taskId").and_then(|v| v.as_str());
                    events.extend(
                        s.inbox
                            .iter()
                            .filter(|i| i.id != item.id && i.status == "open" && is_failure_inbox(&i.kind))
                            .filter(|i| task.is_some() && i.payload.get("taskId").and_then(|v| v.as_str()) == task)
                            .map(|i| MissionEvent::InboxAnswered {
                                item_id: i.id.clone(),
                                answer: answer.clone(),
                            }),
                    );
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
        _ => unreachable!("command routed to wrong decide submodule"),
    }
}
