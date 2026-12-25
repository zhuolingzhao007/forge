use crate::events::MissionEvent;

use super::{MissionState, PlanProposalState, TaskState};

pub(super) fn apply(state: &mut MissionState, event: &MissionEvent, ts: i64) {
    match event {
        MissionEvent::TaskAdded { plan_version, task } => {
            state.plan_version = (*plan_version).max(state.plan_version);
            if state.pending_followup.is_some() && *plan_version >= state.plan_version {
                state.pending_followup = None;
            }
            let prior_attempts = state
                .attempts
                .iter()
                .filter(|a| a.task_id.as_deref() == Some(task.id.as_str()))
                .count() as i64;
            if let Some(pos) = state.tasks.iter().position(|t| t.id == task.id) {
                state.tasks.remove(pos);
            }
            let status = if task.depends_on.is_empty() {
                "ready"
            } else {
                "blocked"
            };
            state.tasks.push(TaskState {
                id: task.id.clone(),
                plan_version: *plan_version,
                card: task.clone(),
                status: status.to_string(),
                risk: task.risk.clone(),
                verify_level: task.verify_level as i64,
                attempts: prior_attempts,
                branch: None,
                est: task.est.clone(),
            });
        }
        MissionEvent::TaskReady { task_id } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                if !matches!(task.status.as_str(), "merged" | "stale" | "superseded") {
                    task.status = "ready".to_string();
                }
            }
        }
        MissionEvent::TaskStarted { task_id } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "running".to_string();
            }
        }
        MissionEvent::TaskMerged { task_id } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "merged".to_string();
            }
        }
        MissionEvent::TaskFailed { task_id, .. } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "failed".to_string();
            }
        }
        MissionEvent::TaskStaled { task_id, .. } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "stale".to_string();
            }
        }
        MissionEvent::TaskSuperseded { task_id, .. } => {
            if let Some(task) = state.tasks.iter_mut().find(|t| &t.id == task_id) {
                task.status = "superseded".to_string();
            }
        }
        MissionEvent::PlanVersioned { version } => {
            state.plan_version = (*version).max(state.plan_version);
        }
        MissionEvent::PlanChangeProposed {
            proposal_id,
            proposal,
        } => {
            if !state.plan_proposals.iter().any(|p| &p.id == proposal_id) {
                state.plan_proposals.push(PlanProposalState {
                    id: proposal_id.clone(),
                    proposal: proposal.clone(),
                    status: "pending".to_string(),
                    created_at: ts,
                    feedback: None,
                });
            }
        }
        MissionEvent::PlanChangeApplied {
            proposal_id,
            version,
        } => {
            if let Some(p) = state
                .plan_proposals
                .iter_mut()
                .find(|p| &p.id == proposal_id)
            {
                p.status = "applied".to_string();
            }
            state.plan_version = (*version).max(state.plan_version);
        }
        MissionEvent::PlanChangeRejected {
            proposal_id,
            feedback,
        } => {
            if let Some(p) = state
                .plan_proposals
                .iter_mut()
                .find(|p| &p.id == proposal_id)
            {
                p.status = "rejected".to_string();
                p.feedback = feedback.clone();
            }
        }
        _ => unreachable!("state::planning::apply called with non-matching event"),
    }
}
