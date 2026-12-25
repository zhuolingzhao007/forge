use crate::events::MissionEvent;

use super::{
    BudgetLedger, MessageState, MissionState, StageState, STATUS_CANCELLED, STATUS_COMPLETED,
    STATUS_DRAFT, STATUS_FAILED, STATUS_PAUSED, STATUS_RUNNING,
};

pub(super) fn apply(state: &mut MissionState, event: &MissionEvent, ts: i64) {
    match event {
        MissionEvent::MissionCreated {
            project_id,
            title,
            objective,
            pipeline,
            autonomy,
            policy,
            budget,
            stages,
        } => {
            state.project_id = project_id.clone();
            state.title = title.clone();
            state.objective = objective.clone();
            state.pipeline = pipeline.clone();
            state.autonomy = *autonomy;
            state.status = STATUS_DRAFT.to_string();
            state.policy = policy.clone();
            state.budget = budget.clone();
            state.budget_ledger = BudgetLedger::default();
            state.budget_ledger.max_tokens = budget
                .get("maxTokens")
                .or_else(|| budget.get("tokens"))
                .and_then(|v| v.as_i64());
            state.budget_ledger.max_cost_usd = budget
                .get("maxCostUsd")
                .or_else(|| budget.get("costUsd"))
                .and_then(|v| v.as_f64());
            state.stages = stages
                .iter()
                .map(|s| StageState {
                    id: s.id.clone(),
                    kind: s.kind.clone(),
                    seq: s.seq,
                    status: "pending".to_string(),
                    iteration: 0,
                    checkpoint: None,
                })
                .collect();
            state.created_at = ts;
        }
        MissionEvent::MissionStarted => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
        }
        MissionEvent::MissionPaused { reason } => {
            state.status = STATUS_PAUSED.to_string();
            state.pause_reason = Some(reason.clone());
        }
        MissionEvent::MissionResumed => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
            state.finished_at = None;
            for stage in &mut state.stages {
                if stage.status == "cancelled" {
                    stage.status = "pending".to_string();
                }
            }
        }
        MissionEvent::MissionMessage {
            text,
            model,
            thinking_level,
            approval_policy,
        } => {
            state.messages.push(MessageState {
                role: "user".to_string(),
                text: text.clone(),
                ts,
            });
            if let Some(policy) = state.policy.as_object_mut() {
                if let Some(m) = model {
                    policy.insert("model".into(), serde_json::json!(m));
                }
                if let Some(t) = thinking_level {
                    policy.insert("thinkingLevel".into(), serde_json::json!(t));
                }
                if let Some(a) = approval_policy {
                    policy.insert("approvalPolicy".into(), serde_json::json!(a));
                }
            }
        }
        MissionEvent::MissionFollowUpStarted { objective } => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
            state.finished_at = None;
            state.plan_version += 1;
            state.pending_followup = Some(objective.clone());
            // Keep the approved plan stage and merged tasks intact. Re-open implementation
            // and subsequent stages in a fresh iteration once delta tasks are appended.
            for stage in &mut state.stages {
                if matches!(stage.kind.as_str(), "implement" | "verify" | "deliver") {
                    stage.status = "pending".to_string();
                    stage.iteration += 1;
                }
            }
        }
        MissionEvent::MissionReopened { .. } => {
            state.status = STATUS_RUNNING.to_string();
            state.pause_reason = None;
            state.finished_at = None;
            for stage in &mut state.stages {
                stage.status = "pending".to_string();
                stage.iteration += 1;
            }
            for task in &mut state.tasks {
                if !matches!(task.status.as_str(), "stale" | "superseded") {
                    task.status = "stale".to_string();
                }
            }
        }
        MissionEvent::PolicyUpdated { policy } => {
            state.policy = policy.clone();
        }
        MissionEvent::MissionFollowUpFailed { reason } => {
            state.status = "failed".to_string();
            state.pause_reason = Some(reason.clone());
            state.finished_at = Some(state.updated_at);
            state.pending_followup = None;
        }
        MissionEvent::MissionCancelled { .. } => {
            state.status = STATUS_CANCELLED.to_string();
            state.pause_reason = None;
            state.finished_at = Some(ts);
            for stage in &mut state.stages {
                if stage.status == "running" || stage.status == "gating" {
                    stage.status = "cancelled".to_string();
                }
            }
        }
        MissionEvent::MissionCompleted => {
            state.status = STATUS_COMPLETED.to_string();
            state.pause_reason = None;
            state.finished_at = Some(ts);
        }
        MissionEvent::MissionRolledBack {
            target_stage_id, ..
        } => {
            if let Some(tidx) = state.stages.iter().position(|s| &s.id == target_stage_id) {
                let target_seq = state.stages[tidx].seq;
                let implement_seq = state
                    .stages
                    .iter()
                    .find(|s| s.kind == "implement")
                    .map(|s| s.seq);
                for st in state.stages.iter_mut() {
                    if st.seq > target_seq {
                        st.status = "stale".to_string();
                    }
                }
                state.stages[tidx].status = "pending".to_string();
                state.stages[tidx].iteration += 1;
                let stale_stage_ids: Vec<String> = state
                    .stages
                    .iter()
                    .filter(|s| s.seq >= target_seq)
                    .map(|s| s.id.clone())
                    .collect();
                for g in state.gates.iter_mut() {
                    if stale_stage_ids.contains(&g.stage_id) && g.status != "stale" {
                        g.status = "stale".to_string();
                    }
                }
                if let Some(impl_seq) = implement_seq {
                    if target_seq <= impl_seq {
                        let mut stale_tasks = std::collections::HashSet::new();
                        for t in state.tasks.iter_mut() {
                            if t.status != "stale" {
                                t.status = "stale".to_string();
                            }
                            stale_tasks.insert(t.id.clone());
                        }
                        for a in state.attempts.iter_mut() {
                            let tid = a.task_id.clone().unwrap_or_default();
                            if stale_tasks.contains(&tid)
                                && !matches!(a.status.as_str(), "aborted" | "rejected" | "stale")
                            {
                                a.status = "stale".to_string();
                            }
                        }
                    }
                }
                state.status = STATUS_RUNNING.to_string();
                state.pause_reason = None;
                state.finished_at = None;
            }
        }
        MissionEvent::MissionFailed { .. } => {
            state.status = STATUS_FAILED.to_string();
            state.pause_reason = None;
            state.finished_at = Some(ts);
            for stage in &mut state.stages {
                if stage.status == "running" || stage.status == "gating" {
                    stage.status = "failed".to_string();
                }
            }
        }
        MissionEvent::StageStarted { stage_id } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                if stage.status == "stale" {
                    stage.iteration += 1;
                }
                stage.status = "running".to_string();
            }
        }
        MissionEvent::StageGating { stage_id } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                stage.status = "gating".to_string();
            }
        }
        MissionEvent::StagePassed { stage_id } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                stage.status = "passed".to_string();
            }
        }
        MissionEvent::StageFailed { stage_id, .. } => {
            if let Some(stage) = state.stages.iter_mut().find(|s| &s.id == stage_id) {
                stage.status = "failed".to_string();
            }
        }
        MissionEvent::MissionForked {
            parent_id,
            fork_seq,
            variant,
            reason,
            at_stage_id,
            budget,
        } => {
            state.parent_id = Some(parent_id.clone());
            state.fork_seq = Some(*fork_seq);
            state.fork_variant = Some(variant.clone());
            state.fork_reason = reason.clone();
            state.budget = budget.clone();
            if !state.policy.is_object() {
                state.policy = serde_json::json!({});
            }
            state.policy["forkVariant"] = serde_json::json!(variant);
            if let Some(at) = at_stage_id {
                state.policy["forkAtStage"] = serde_json::json!(at);
            }
            let ledger = &mut state.budget_ledger;
            ledger.max_tokens = budget
                .get("maxTokens")
                .and_then(|v| v.as_i64())
                .or_else(|| budget.get("tokens").and_then(|v| v.as_i64()));
            ledger.max_cost_usd = budget
                .get("maxCostUsd")
                .and_then(|v| v.as_f64())
                .or_else(|| budget.get("costUsd").and_then(|v| v.as_f64()));
            ledger.reserved_tokens = 0;
            ledger.spent_tokens = 0;
            ledger.reserved_cost_usd = 0.0;
            ledger.spent_cost_usd = 0.0;
            if matches!(state.status.as_str(), "completed" | "failed" | "cancelled") {
                state.status = STATUS_PAUSED.into();
                state.pause_reason = Some("forked".into());
                state.finished_at = None;
            }
        }
        MissionEvent::ForkAdopted { snapshot, .. } => {
            if let Ok(child) = serde_json::from_value::<MissionState>(snapshot.clone()) {
                state.stages = child.stages;
                state.tasks = child.tasks;
                state.attempts = child.attempts;
                state.gates = child.gates;
                state.inbox = child.inbox;
                state.blackboard = child.blackboard;
                state.plan_version = child.plan_version;
                state.plan_proposals = child.plan_proposals;
                state.triage = child.triage;
                state.findings = child.findings;
                state.regression_tests = child.regression_tests;
                state.tournaments = child.tournaments;
                state.budget = child.budget;
                state.budget_ledger = child.budget_ledger;
                state.policy = child.policy;
                state.autonomy = child.autonomy;
                state.status = child.status;
                state.pause_reason = child.pause_reason;
                state.finished_at = child.finished_at;
            }
        }
        _ => unreachable!("state::mission::apply called with non-matching event"),
    }
}
