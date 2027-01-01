use super::Command;
use crate::events::{MissionEvent, TaskCard};
use crate::guard;
use crate::scheduler;
use crate::state::{is_terminal, MissionState, STATUS_RUNNING};
use crate::triage;

pub(super) fn handle(
    state: Option<&MissionState>,
    cmd: &Command,
) -> Result<Vec<MissionEvent>, String> {
    match cmd {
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
            let check_result = if changed_files.is_empty()
                && (guard::is_verification_only(&task.card)
                    || task.card.output_kind.map(|k| k.is_report()).unwrap_or(false))
            {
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
                            merge_id: None,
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
                        false,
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
            if attempt.pending_merge() {
                return Err(format!(
                    "attempt {attempt_id} has a pending workspace merge"
                ));
            }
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
                false,
            ));
            Ok(events)
        }
        Command::FailAttempt {
            attempt_id,
            reason,
            infra,
        } => {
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
                *infra,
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
            s.require_no_pending_merge()?;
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
        Command::AdoptFork { child_id, snapshot } => {
            let parent = state.ok_or_else(|| "mission not found".to_string())?;
            parent.require_forkable()?;
            if child_id.trim().is_empty() {
                return Err("childId is required".into());
            }
            let child = serde_json::from_value::<MissionState>(snapshot.clone())
                .map_err(|_| "invalid fork snapshot".to_string())?;
            if &child.id != child_id
                || child.parent_id.as_ref() != Some(&parent.id)
                || child.project_id != parent.project_id
            {
                return Err("invalid fork snapshot".into());
            }
            child.require_forkable()?;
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
        _ => unreachable!("command routed to wrong decide submodule"),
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
) -> Result<&'a crate::state::AttemptState, String> {
    s.attempts
        .iter()
        .find(|a| a.id == attempt_id)
        .ok_or_else(|| format!("attempt not found: {attempt_id}"))
}
