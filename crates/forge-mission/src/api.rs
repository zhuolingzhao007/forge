use std::sync::Arc;

use forge_application::Forge;
use forge_protocol::desktop::{
    MissionDetailRequest, MissionEventsRequest, MissionListRequest, MissionTraceRequest, decode,
};
use serde_json::{Value, json};

use super::decide::Command;
use super::events::{RedteamReport, TaskCard, TournamentVariantInput};
use super::pipeline;
use super::service::{MissionService, event_json, mission_summary};
use super::state::{STATUS_RUNNING, is_failure_inbox};

fn str_field(p: &Value, key: &str) -> Result<String, String> {
    p.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

fn id_field(p: &Value) -> Result<String, String> {
    let id = p
        .get("id")
        .or_else(|| p.get("missionId"))
        .and_then(Value::as_str);
    required_id(id.unwrap_or_default()).map(str::to_owned)
}

fn required_id(id: &str) -> Result<&str, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id is required".to_string());
    }
    Ok(id)
}

fn validate_approval_policy(value: &Value) -> Result<(), String> {
    let Some(raw) = value.as_str() else {
        return Err("approvalPolicy must be a string".into());
    };
    if !matches!(raw, "allow" | "ask" | "readonly") {
        return Err(format!("invalid approvalPolicy: {raw}"));
    }
    Ok(())
}

fn validate_policy_approval(policy: &Value) -> Result<(), String> {
    if let Some(value) = policy.get("approvalPolicy") {
        validate_approval_policy(value)?;
    }
    Ok(())
}

fn parse_tool_approval_decision(decision: Option<&Value>) -> Result<bool, String> {
    let raw = decision
        .and_then(|v| v.as_str())
        .ok_or_else(|| "decision is required for tool approval".to_string())?;
    match raw {
        "pass" | "passed" | "approve" | "approved" | "allow" | "allowed" => Ok(true),
        "fail" | "failed" | "reject" | "rejected" | "deny" | "denied" => Ok(false),
        other => Err(format!("invalid tool approval decision: {other}")),
    }
}

pub fn list_json(
    forge: &Arc<Forge>,
    project_id: Option<&str>,
    limit: usize,
) -> Result<Value, String> {
    let svc = MissionService::new(forge);
    let rows = svc.list(project_id, limit.clamp(1, 500))?;
    let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
    let links = svc.thread_links(&ids)?;
    let missions = rows.iter().map(|row| {
        let mut summary = mission_summary(row);
        if let Some((run, thread)) = links.get(&row.id) {
            summary["runId"] = json!(run);
            summary["threadId"] = json!(thread);
        }
        // Only running missions can be waiting on the user; skip loading the rest.
        if row.status == STATUS_RUNNING {
            summary["attention"] = json!(svc.state(&row.id)?.attention());
        }
        Ok(summary)
    });
    Ok(Value::Array(missions.collect::<Result<_, String>>()?))
}

pub fn dispatch(forge: &Arc<Forge>, route: &str, p: &Value) -> Result<Value, String> {
    let svc = MissionService::new(forge);
    match route {
        "/mission/trace" => {
            let MissionTraceRequest { id, since, limit } = decode(p)?;
            let limit = limit.unwrap_or(300).min(1000);
            let trace = forge
                .storage
                .mission_trace_list(required_id(&id)?, since, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "trace": trace }))
        }
        "/mission/advise" => {
            let objective = p.get("objective").and_then(|v| v.as_str()).unwrap_or("");
            Ok(json!({ "advice": pipeline::advise(objective) }))
        }
        "/mission/list" => {
            let MissionListRequest { project_id, limit } = decode(p)?;
            let missions = list_json(forge, project_id.as_deref(), limit.unwrap_or(100))?;
            Ok(json!({ "missions": missions }))
        }
        "/mission/create" => {
            let project_id = str_field(p, "projectId")?;
            forge
                .projects
                .project_for_workspace(&project_id)
                .map_err(|e| format!("project not found or unavailable: {project_id} ({e})"))?;
            let objective = str_field(p, "objective")?;
            let title = p
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let pipeline = p
                .get("pipeline")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let autonomy = p.get("autonomy").and_then(|v| v.as_u64()).map(|n| n as u8);
            let policy = p.get("policy").cloned().unwrap_or_else(|| json!({}));
            validate_policy_approval(&policy)?;
            let budget = p.get("budget").cloned().unwrap_or_else(|| json!({}));
            let idem = p.get("idemKey").and_then(|v| v.as_str());
            let state = svc.create_started(
                project_id, title, objective, pipeline, autonomy, policy, budget, "user", idem,
            )?;
            super::auto_schedule(forge, &state);
            Ok(json!({ "mission": state }))
        }
        "/mission/detail" => {
            let MissionDetailRequest { id, since_seq } = decode(p)?;
            let id = required_id(&id)?;
            if let Some(since_seq) = since_seq {
                let res = svc.detail_if_changed(id, Some(since_seq))?;
                if res.get("changed").and_then(|v| v.as_bool()) == Some(false) {
                    return Ok(res);
                }
                return Ok(json!({ "changed": true, "mission": res }));
            }
            Ok(json!({ "mission": svc.detail(id)? }))
        }
        "/mission/events" => {
            let MissionEventsRequest { id, since } = decode(p)?;
            let events: Vec<Value> = svc
                .events(required_id(&id)?, since)?
                .iter()
                .map(event_json)
                .collect();
            Ok(json!({ "events": events }))
        }
        "/mission/start" => run_command(&svc, p, Command::Start),
        "/mission/confirm-mode" => {
            let mode = str_field(p, "mode")?;
            let id = id_field(p)?;
            let mut state = run_command(&svc, p, Command::SetConfirmMode { mode: mode.clone() })?;
            if mode != "strict" {
                let current_state = svc.state(&id)?;
                let to_pass: Vec<String> = current_state
                    .gates
                    .iter()
                    .filter(|g| g.status == "waiting_human")
                    .filter(|g| {
                        let stage_kind = current_state
                            .stages
                            .iter()
                            .find(|st| st.id == g.stage_id)
                            .map(|st| st.kind.as_str())
                            .unwrap_or("");
                        super::pipeline::auto_pass_human_gate(&current_state, stage_kind, &g.name)
                    })
                    .map(|g| g.id.clone())
                    .collect();
                if !to_pass.is_empty() {
                    for gid in to_pass {
                        let _ = svc.execute(
                            &id,
                            Command::DecideGate {
                                gate_id: gid,
                                decision: "pass".to_string(),
                                result: Some(json!({"autoApprovedByPolicy": mode})),
                                decided_by: "policy".to_string(),
                            },
                            "policy",
                            None,
                        );
                    }
                    let next_state = svc.state(&id)?;
                    super::auto_schedule(svc.forge(), &next_state);
                    state = json!({ "mission": next_state });
                }
            }
            Ok(state)
        }
        "/mission/pause" => {
            let reason = p.get("reason").and_then(|v| v.as_str()).map(str::to_string);
            run_command(&svc, p, Command::Pause { reason })
        }
        "/mission/resume" => run_command(&svc, p, Command::Resume),
        "/mission/cancel" => {
            let reason = p.get("reason").and_then(|v| v.as_str()).map(str::to_string);
            run_command(&svc, p, Command::Cancel { reason })
        }
        "/mission/archive" => {
            let id = id_field(p)?;
            svc.archive(&id)?;
            Ok(json!({ "ok": true }))
        }
        "/mission/answer" => {
            let item_id = p
                .get("itemId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "itemId is required".to_string())?
                .to_string();
            let answer = p.get("answer").cloned().unwrap_or(Value::Null);
            run_command(&svc, p, Command::AnswerInbox { item_id, answer })
        }
        "/mission/tasks/add" => {
            let plan_version = p.get("planVersion").and_then(|v| v.as_i64()).unwrap_or(1);
            let tasks_value = p.get("tasks").cloned().unwrap_or(Value::Array(vec![]));
            let tasks: Vec<TaskCard> =
                serde_json::from_value(tasks_value).map_err(|e| format!("invalid tasks: {e}"))?;
            run_command(
                &svc,
                p,
                Command::AddTasks {
                    plan_version,
                    tasks,
                },
            )
        }
        "/mission/attempt/start" => {
            let attempt_id = p
                .get("attemptId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "attemptId is required".to_string())?
                .to_string();
            let run_id = p.get("runId").and_then(|v| v.as_str()).map(str::to_string);
            let snap_start = p
                .get("snapStart")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            run_command(
                &svc,
                p,
                Command::StartAttempt {
                    attempt_id,
                    run_id,
                    snap_start,
                },
            )
        }
        "/mission/attempt/submit" => {
            let attempt_id = p
                .get("attemptId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "attemptId is required".to_string())?
                .to_string();
            let changed_files: Vec<String> = p
                .get("changedFiles")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let summary = p
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let tokens = p.get("tokens").and_then(|v| v.as_i64()).unwrap_or(0);
            let cost_usd = p.get("costUsd").and_then(|v| v.as_f64()).unwrap_or(0.0);
            run_command(
                &svc,
                p,
                Command::SubmitAttempt {
                    attempt_id,
                    changed_files,
                    summary,
                    tokens,
                    cost_usd,
                },
            )
        }
        "/mission/attempt/accept" => {
            let attempt_id = p
                .get("attemptId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "attemptId is required".to_string())?
                .to_string();
            run_command(&svc, p, Command::AcceptAttempt { attempt_id })
        }
        "/mission/attempt/reject" => {
            let attempt_id = p
                .get("attemptId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "attemptId is required".to_string())?
                .to_string();
            let reason = p
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("rejected")
                .to_string();
            run_command(&svc, p, Command::RejectAttempt { attempt_id, reason })
        }
        "/mission/attempt/fail" => {
            let attempt_id = p
                .get("attemptId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "attemptId is required".to_string())?
                .to_string();
            let reason = p
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("failed")
                .to_string();
            let infra = p.get("infra").and_then(Value::as_bool).unwrap_or(false);
            run_command(
                &svc,
                p,
                Command::FailAttempt {
                    attempt_id,
                    reason,
                    infra,
                },
            )
        }
        "/mission/attempt/steer" => {
            let attempt_id = str_field(p, "attemptId")?;
            let message = str_field(p, "message")?;
            run_command(
                &svc,
                p,
                Command::SteerAttempt {
                    attempt_id,
                    message,
                },
            )
        }
        "/mission/attempt/takeover" => {
            let attempt_id = str_field(p, "attemptId")?;
            run_command(&svc, p, Command::TakeoverStart { attempt_id })
        }
        "/mission/attempt/handback" => {
            let attempt_id = str_field(p, "attemptId")?;
            let summary = p
                .get("summary")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            run_command(
                &svc,
                p,
                Command::TakeoverEnd {
                    attempt_id,
                    summary,
                },
            )
        }
        "/mission/trigger/list" => {
            let project_id = p.get("projectId").and_then(|v| v.as_str());
            Ok(json!({ "triggers": svc.trigger_list(project_id)? }))
        }
        "/mission/trigger/save" => {
            let project_id = str_field(p, "projectId")?;
            let name = str_field(p, "name")?;
            let spec_val = p.get("spec").cloned().unwrap_or_else(|| json!({}));
            let spec = serde_json::from_value::<super::learning::TriggerSpec>(spec_val)
                .map_err(|e| format!("invalid trigger spec: {e}"))?;
            let id = p.get("id").and_then(|v| v.as_str());
            Ok(json!({ "trigger": svc.trigger_save(&project_id, &name, spec, id)? }))
        }
        "/mission/trigger/toggle" => {
            let id = str_field(p, "id")?;
            let enabled = p.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            Ok(json!({ "trigger": svc.trigger_toggle(&id, enabled)? }))
        }
        "/mission/trigger/fire" => {
            let id = str_field(p, "id")?;
            let dedupe = p.get("dedupeKey").and_then(|v| v.as_str());
            let params = p.get("params").cloned().unwrap_or_else(|| json!({}));
            svc.trigger_fire(&id, dedupe, &params)
        }
        "/mission/playbook/save" => {
            let mission_id = str_field(p, "missionId")?;
            let name = str_field(p, "name")?;
            let tags: Vec<String> = p
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            Ok(json!({ "playbook": svc.playbook_save(&mission_id, &name, tags)? }))
        }
        "/mission/playbook/list" => {
            let project_id = p.get("projectId").and_then(|v| v.as_str());
            Ok(json!({ "playbooks": svc.playbook_list(project_id)? }))
        }
        "/mission/playbook/apply" => {
            let playbook_id = str_field(p, "playbookId")?;
            let project_id = p.get("projectId").and_then(|v| v.as_str());
            let objective = p.get("objective").and_then(|v| v.as_str());
            let mission = svc.playbook_apply(&playbook_id, project_id, objective)?;
            Ok(json!({ "mission": mission }))
        }
        "/mission/calibration/list" => Ok(json!({ "calibration": svc.calibration_list()? })),
        "/mission/tournament/start" => {
            let task_id = str_field(p, "taskId")?;
            let variants: Vec<TournamentVariantInput> = p
                .get("variants")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| format!("invalid variants: {e}"))?
                .unwrap_or_default();
            let mode = p.get("mode").and_then(|v| v.as_str()).map(str::to_string);
            run_command(
                &svc,
                p,
                Command::StartTournament {
                    task_id,
                    variants,
                    mode,
                },
            )
        }
        "/mission/tournament/judge" => {
            let tournament_id = str_field(p, "tournamentId")?;
            let ranking: Vec<String> = p
                .get("ranking")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let rationale = p
                .get("rationale")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            run_command(
                &svc,
                p,
                Command::JudgeTournament {
                    tournament_id,
                    ranking,
                    rationale,
                },
            )
        }
        "/mission/redteam/report" => {
            let gate_id = str_field(p, "gateId")?;
            let report: RedteamReport = if let Some(r) = p.get("report") {
                serde_json::from_value(r.clone()).map_err(|e| format!("invalid report: {e}"))?
            } else {
                serde_json::from_value(
                    json!({ "attacks": p.get("attacks").cloned().unwrap_or(json!([])) }),
                )
                .map_err(|e| format!("invalid report: {e}"))?
            };
            run_command(&svc, p, Command::SubmitRedteamReport { gate_id, report })
        }
        "/mission/fork" => {
            let parent_id = id_field(p)?;
            let at_stage_id = p
                .get("atStageId")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let variant = p
                .get("variant")
                .and_then(|v| v.as_str())
                .unwrap_or("plan_override")
                .to_string();
            let reason = p.get("reason").and_then(|v| v.as_str()).map(str::to_string);
            let child = svc.fork(&parent_id, at_stage_id, variant, reason)?;
            super::auto_schedule(svc.forge(), &child);
            Ok(json!({ "mission": child }))
        }
        "/mission/fork/adopt" => {
            let child_id = id_field(p)?;
            let parent = svc.adopt_fork(&child_id)?;
            Ok(json!({ "mission": parent }))
        }
        "/mission/compare" => {
            let parent_id = str_field(p, "parentId")?;
            let child_id = str_field(p, "childId")?;
            Ok(svc.compare(&parent_id, &child_id)?)
        }
        "/mission/message" => {
            let text = str_field(p, "text")?;
            let model = p.get("model").and_then(|v| v.as_str()).map(str::to_string);
            let thinking_level = p
                .get("thinkingLevel")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let approval_policy = p
                .get("approvalPolicy")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if let Some(value) = p.get("approvalPolicy") {
                validate_approval_policy(value)?;
            }
            run_command(&svc, p, crate::org_message::command_from_message(text, model, thinking_level, approval_policy, p.get("toSlot").and_then(|v| v.as_str()).map(str::to_string), p.get("fromSlot").and_then(|v| v.as_str()).map(str::to_string)))
        }
        "/mission/directed-notes" => crate::org_api::directed_notes(&svc, p),
        "/mission/rollback" => {
            let target_stage_id = p
                .get("targetStageId")
                .or_else(|| p.get("stageId"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "targetStageId is required".to_string())?
                .to_string();
            let reason = p.get("reason").and_then(|v| v.as_str()).map(str::to_string);
            run_command(
                &svc,
                p,
                Command::Rollback {
                    target_stage_id,
                    reason,
                },
            )
        }
        "/mission/blackboard/post" => {
            let kind = str_field(p, "kind")?;
            let key = str_field(p, "key")?;
            let value = p.get("value").cloned().unwrap_or(Value::Null);
            let author = p
                .get("author")
                .and_then(|v| v.as_str())
                .unwrap_or("user")
                .to_string();
            let evidence = p
                .get("evidence")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let expected_version = p.get("expectedVersion").and_then(|v| v.as_i64());
            run_command(
                &svc,
                p,
                Command::PostBlackboard {
                    kind,
                    key,
                    value,
                    author,
                    evidence,
                    expected_version,
                },
            )
        }
        "/mission/plan/change" => {
            let proposal = serde_json::from_value::<super::events::PlanProposal>(
                p.get("proposal").cloned().unwrap_or_else(|| json!({})),
            )
            .map_err(|e| format!("invalid plan proposal: {e}"))?;
            run_command(&svc, p, Command::ProposePlanChange { proposal })
        }
        "/mission/gate" => {
            let gate_id = str_field(p, "gateId")?;
            let decision = p
                .get("decision")
                .and_then(|v| v.as_str())
                .unwrap_or("pass")
                .to_string();
            let result = p.get("result").cloned().filter(|v| !v.is_null());
            let decided_by = p
                .get("decidedBy")
                .and_then(|v| v.as_str())
                .unwrap_or("user")
                .to_string();
            run_command(
                &svc,
                p,
                Command::DecideGate {
                    gate_id,
                    decision,
                    result,
                    decided_by,
                },
            )
        }
        "/mission/review" => {
            let gate_id = str_field(p, "gateId")?;
            let review = serde_json::from_value::<super::judge::ReviewInput>(
                p.get("review").cloned().unwrap_or_else(|| json!({})),
            )
            .map_err(|e| format!("invalid review payload: {e}"))?;
            let decided_by = p
                .get("decidedBy")
                .and_then(|v| v.as_str())
                .unwrap_or("reviewer")
                .to_string();
            run_command(
                &svc,
                p,
                Command::SubmitReview {
                    gate_id,
                    review,
                    decided_by,
                },
            )
        }
        "/mission/inbox/answer" => {
            let mission_id = id_field(p)?;
            let state = svc.detail(&mission_id)?;
            let inbox_id = str_field(p, "inboxId")?;
            let item = state["inbox"]
                .as_array()
                .and_then(|a| {
                    a.iter()
                        .find(|i| i["id"].as_str() == Some(inbox_id.as_str()))
                })
                .cloned()
                .ok_or_else(|| format!("inbox item not found: {inbox_id}"))?;
            if item["kind"].as_str() == Some("tool_approval") {
                if item["status"].as_str() != Some("open") {
                    return Err(format!("inbox item already {}", item["status"]));
                }
                if state["status"].as_str() != Some("running") {
                    return Err("mission is not running".into());
                }
                let attempt_id = item["payload"]["attemptId"]
                    .as_str()
                    .ok_or_else(|| "tool approval is missing attemptId".to_string())?;
                let attempt_active = state["attempts"]
                    .as_array()
                    .map(|attempts| {
                        attempts.iter().any(|a| {
                            a["id"].as_str() == Some(attempt_id)
                                && matches!(a["status"].as_str(), Some("running" | "takeover"))
                        })
                    })
                    .unwrap_or(false);
                if !attempt_active {
                    return Err(format!("attempt {attempt_id} is no longer active"));
                }
                if let Some(operation_id) = p.get("operationId").and_then(|v| v.as_str()) {
                    if item["payload"]["operationId"].as_str() != Some(operation_id) {
                        return Err("operationId does not match the pending approval".into());
                    }
                }
                let allow = parse_tool_approval_decision(p.get("decision"))?;
                let raw = p
                    .get("decision")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                return run_command(
                    &svc,
                    p,
                    Command::AnswerInbox {
                        item_id: inbox_id,
                        answer: json!({"allow": allow, "decision": raw}),
                    },
                );
            }
            let decision = p
                .get("decision")
                .and_then(|v| v.as_str())
                .unwrap_or("pass")
                .to_string();
            if item["kind"].as_str().is_some_and(is_failure_inbox) {
                if !matches!(decision.as_str(), "retry" | "skip") {
                    return Err(format!("a failed task takes retry or skip, not {decision}"));
                }
                return run_command(
                    &svc,
                    p,
                    Command::AnswerInbox {
                        item_id: inbox_id,
                        answer: json!({"decision": decision, "note": p.get("feedback")}),
                    },
                );
            }
            if let Some(gate_id) = item["payload"].get("gateId").and_then(|v| v.as_str()) {
                let decided_by = p
                    .get("decidedBy")
                    .and_then(|v| v.as_str())
                    .unwrap_or("user")
                    .to_string();
                let result = p
                    .get("feedback")
                    .and_then(|v| v.as_str())
                    .filter(|f| !f.trim().is_empty())
                    .map(|f| json!({"feedback": f}));
                return run_command(
                    &svc,
                    p,
                    Command::DecideGate {
                        gate_id: gate_id.to_string(),
                        decision,
                        result,
                        decided_by,
                    },
                );
            }
            if let Some(proposal_id) = item["payload"].get("proposalId").and_then(|v| v.as_str()) {
                let approved = matches!(
                    decision.as_str(),
                    "pass" | "passed" | "approve" | "approved"
                );
                let feedback = p
                    .get("feedback")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                return run_command(
                    &svc,
                    p,
                    Command::DecidePlanChange {
                        proposal_id: proposal_id.to_string(),
                        approved,
                        feedback,
                    },
                );
            }
            Err(format!("unsupported inbox item kind: {}", item["kind"]))
        }
        _ => Err(format!("unknown mission route: {route}")),
    }
}

fn run_command(svc: &MissionService, p: &Value, command: Command) -> Result<Value, String> {
    let id = id_field(p)?;
    if matches!(command, Command::Start | Command::Resume) {
        svc.forge()
            .projects
            .project_for_workspace(&svc.state(&id)?.project_id)
            .map_err(|e| e.to_string())?;
    }
    let idem = p.get("idemKey").and_then(|v| v.as_str());
    let state = svc.execute(&id, command, "user", idem)?;
    super::auto_schedule(svc.forge(), &state);
    Ok(json!({ "mission": state }))
}
