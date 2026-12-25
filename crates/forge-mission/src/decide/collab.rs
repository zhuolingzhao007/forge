use serde_json::json;

use super::Command;
use crate::blackboard;
use crate::events::{InboxSeed, MissionEvent};
use crate::plan;
use crate::scheduler;
use crate::state::{is_terminal, MissionState, STATUS_RUNNING};
use crate::tournament;

pub(super) fn handle(
    state: Option<&MissionState>,
    cmd: &Command,
) -> Result<Vec<MissionEvent>, String> {
    match cmd {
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
                    attempt: crate::events::AttemptSeed {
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
        _ => unreachable!("command routed to wrong decide submodule"),
    }
}
