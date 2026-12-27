use crate::events::MissionEvent;

use super::{AttemptState, MissionState, TournamentState};

pub(super) fn apply(state: &mut MissionState, event: &MissionEvent, ts: i64) {
    match event {
        MissionEvent::AttemptSteered {
            attempt_id,
            message,
        } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.steered.push(message.clone());
            }
        }
        MissionEvent::AttemptTakeoverStarted { attempt_id } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.status = "takeover".to_string();
            }
        }
        MissionEvent::AttemptTakeoverEnded {
            attempt_id,
            summary,
        } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.status = "running".to_string();
                a.takeover_summary = summary.clone();
                if let Some(s) = summary {
                    if !s.trim().is_empty() {
                        a.steered.push(format!("[takeover] {s}"));
                    }
                }
            }
        }
        MissionEvent::AttemptQueued { attempt } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| t.id == attempt.task_id) {
                task.attempts += 1;
            }
            state.attempts.push(AttemptState {
                id: attempt.id.clone(),
                task_id: Some(attempt.task_id.clone()),
                stage_id: if attempt.stage_id.is_empty() {
                    None
                } else {
                    Some(attempt.stage_id.clone())
                },
                role: attempt.role.clone(),
                profile: attempt.profile.clone(),
                model: attempt.model.clone(),
                variant: attempt.variant.clone(),
                status: "queued".to_string(),
                run_id: None,
                snap_start: None,
                snap_end: None,
                tokens: 0,
                cost: 0.0,
                started_at: None,
                ended_at: None,
                reserved_tokens: 0,
                reserved_cost_usd: 0.0,
                changed_files: Vec::new(),
                merge_id: None,
                summary: String::new(),
                reason: None,
                steered: Vec::new(),
                takeover_summary: None,
                verification: None,
            });
        }
        MissionEvent::AttemptStarted {
            attempt_id,
            run_id,
            snap_start,
        } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "running".to_string();
                attempt.run_id = run_id.clone();
                attempt.snap_start = snap_start.clone();
                attempt.started_at = Some(ts);
            }
        }
        MissionEvent::AttemptSubmitted {
            attempt_id,
            changed_files,
            summary,
            merge_id,
        } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "submitted".to_string();
                attempt.changed_files = changed_files.clone();
                attempt.merge_id = merge_id.clone();
                attempt.summary = summary.clone();
                attempt.ended_at = Some(ts);
                if let Some(task_id) = attempt.task_id.clone() {
                    let in_tournament = state.tournaments.iter().any(|t| {
                        t.task_id == task_id && matches!(t.status.as_str(), "running" | "judging")
                    });
                    if let Some(task) = state.tasks.iter_mut().find(|t| t.id == task_id) {
                        if !in_tournament {
                            task.status = "verifying".to_string();
                        }
                    }
                }
            }
        }
        MissionEvent::AttemptAccepted { attempt_id } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "accepted".to_string();
            }
        }
        MissionEvent::AttemptRejected { attempt_id, reason } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "rejected".to_string();
                attempt.reason = Some(reason.clone());
            }
        }
        MissionEvent::AttemptAborted { attempt_id, reason } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.status = "aborted".to_string();
                attempt.reason = Some(reason.clone());
            }
        }
        MissionEvent::AttemptVerificationRecorded {
            attempt_id,
            verification,
        } => {
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.verification = Some(verification.clone());
            }
        }
        MissionEvent::BudgetReserved {
            attempt_id,
            tokens,
            cost_usd,
        } => {
            state.budget_ledger.reserved_tokens += tokens;
            state.budget_ledger.reserved_cost_usd += cost_usd;
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.reserved_tokens += tokens;
                attempt.reserved_cost_usd += cost_usd;
            }
        }
        MissionEvent::BudgetSpent {
            attempt_id,
            tokens,
            cost_usd,
        } => {
            state.budget_ledger.spent_tokens += tokens;
            state.budget_ledger.spent_cost_usd += cost_usd;
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.tokens += tokens;
                attempt.cost += cost_usd;
            }
        }
        MissionEvent::BudgetReleased {
            attempt_id,
            tokens,
            cost_usd,
        } => {
            state.budget_ledger.reserved_tokens =
                (state.budget_ledger.reserved_tokens - tokens).max(0);
            state.budget_ledger.reserved_cost_usd =
                (state.budget_ledger.reserved_cost_usd - cost_usd).max(0.0);
            if let Some(attempt) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                attempt.reserved_tokens = (attempt.reserved_tokens - tokens).max(0);
                attempt.reserved_cost_usd = (attempt.reserved_cost_usd - cost_usd).max(0.0);
            }
        }
        MissionEvent::TournamentStarted {
            tournament_id,
            task_id,
            mode,
            variants,
        } => {
            state.tournaments.push(TournamentState {
                id: tournament_id.clone(),
                task_id: task_id.clone(),
                mode: mode.clone(),
                variants: variants.clone(),
                status: "running".into(),
                ranking: Vec::new(),
                winner_attempt_id: None,
                rationale: None,
                created_at: ts,
            });
        }
        MissionEvent::TournamentJudging { tournament_id } => {
            if let Some(t) = state
                .tournaments
                .iter_mut()
                .find(|t| &t.id == tournament_id)
            {
                if t.status == "running" {
                    t.status = "judging".into();
                }
            }
        }
        MissionEvent::TournamentJudged {
            tournament_id,
            ranking,
            winner_attempt_id,
            rationale,
        } => {
            if let Some(t) = state
                .tournaments
                .iter_mut()
                .find(|t| &t.id == tournament_id)
            {
                t.status = "judged".into();
                t.ranking = ranking.clone();
                t.winner_attempt_id = Some(winner_attempt_id.clone());
                t.rationale = rationale.clone();
            }
        }
        MissionEvent::AttemptSuperseded { attempt_id } => {
            if let Some(a) = state.attempts.iter_mut().find(|a| &a.id == attempt_id) {
                a.status = "superseded".into();
            }
        }
        _ => unreachable!("state::attempts::apply called with non-matching event"),
    }
}
