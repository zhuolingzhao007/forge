//! Promote an approved conversation plan into the existing Mission state machine.
use std::collections::HashMap;

use forge_domain::{
    RunFence,
    planning::{ProposedPlan, validate_plan},
};
use forge_protocol::desktop::{ExecutionMode, PlanSource};
use serde_json::{Value, json};

use crate::events::TaskCard;
use crate::service::MissionService;
use crate::state::MissionState;
use crate::{guard, pipeline, scheduler};

#[cfg(test)]
#[path = "delegation_tests.rs"]
mod tests;

pub struct DelegationRequest {
    pub project: String,
    pub thread: String,
    pub objective: String,
    pub mode: ExecutionMode,
    pub pipeline: Option<String>,
    pub policy: Value,
}

pub(crate) struct Handoff<'a> {
    pub fence: &'a RunFence,
    pub source: Option<&'a PlanSource>,
    pub cards: Vec<TaskCard>,
}

/// Keep the planner's existing five-task limit for automatic fan-out. A chat
/// plan can also contain analysis, unresolved scopes and external resources.
/// Such plans are useful for the main agent but cannot be scheduled as writes.
fn ready_cards(plan: &ProposedPlan) -> Option<Vec<TaskCard>> {
    if !(1..=5).contains(&plan.tasks.len()) || !validate_plan(plan).is_empty() {
        return None;
    }
    let mut cards = Vec::new();
    for task in &plan.tasks {
        if !matches!(task.kind.as_deref(), None | Some("implement" | "integrate"))
            || !task.resources.is_empty()
            || task.isolation.is_some()
            || task.write_scope.is_empty()
            || task.write_scope.iter().any(|path| {
                path.contains(['\\', ':'])
                    || path.trim_start().starts_with('/')
                    || matches!(path.trim(), "*" | "**" | "**/*")
                    || guard::normalize_rel(path).as_deref() != Ok(path.as_str())
            })
            || !task
                .local_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return None;
        }
        let criteria: Vec<_> = plan
            .acceptance_criteria
            .iter()
            .filter(|ac| task.acceptance_ids.contains(&ac.id))
            .collect();
        let card: TaskCard = serde_json::from_value(json!({
            "id": task.local_id, "objective": task.objective, "kind": task.kind.as_deref().unwrap_or("implement"),
            "dependsOn": task.depends_on, "writeScope": task.write_scope,
            "acIds": task.acceptance_ids, "contracts": {"acceptance": criteria, "skills": task.skills},
        })).ok()?;
        if guard::is_verification_only(&card) {
            return None;
        }
        cards.push(card);
    }
    scheduler::validate_plan(&cards, &[], &[]).ok()?;
    Some(cards)
}

fn parallel_work(cards: &[TaskCard]) -> bool {
    let map: HashMap<_, _> = cards.iter().map(|c| (c.id.as_str(), c)).collect();
    cards.iter().enumerate().any(|(i, a)| {
        cards[i + 1..].iter().any(|b| {
            !scheduler::depends_on_transitively(&a.id, &b.id, &map)
                && !scheduler::depends_on_transitively(&b.id, &a.id, &map)
                && !guard::scopes_overlap(&a.write_scope, &b.write_scope)
        })
    })
}

impl DelegationRequest {
    fn cards(&self, plan: &ProposedPlan) -> Option<Vec<TaskCard>> {
        let cards = ready_cards(plan)?;
        match self.mode {
            ExecutionMode::Team => Some(cards),
            ExecutionMode::Auto
                if self.policy["maxAgents"].as_u64().unwrap_or(1) > 1
                    && self.policy["approvalPolicy"] != "readonly"
                    && parallel_work(&cards) =>
            {
                Some(cards)
            }
            _ => None,
        }
    }

    pub fn will_delegate(&self, plan: &ProposedPlan) -> bool {
        self.cards(plan).is_some()
    }
}

impl MissionService {
    pub fn should_delegate(
        &self,
        run_id: &str,
        req: &DelegationRequest,
        plan: &ProposedPlan,
    ) -> Result<bool, String> {
        if !req.will_delegate(plan) {
            return Ok(false);
        }
        let edits = self
            .storage()
            .list_edit_journal_for_run(run_id, Some("applied"))
            .map_err(|e| e.to_string())?;
        Ok(edits.is_empty())
    }

    pub fn terminal_state(&self, id: &str) -> Result<Option<MissionState>, String> {
        let status = self
            .storage()
            .mission_status(id)
            .map_err(|e| e.to_string())?;
        if crate::state::is_terminal(&status) {
            return self.state(id).map(Some);
        }
        Ok(None)
    }

    pub fn last_delegation(&self, req: &DelegationRequest) -> Result<Option<Value>, String> {
        let id = self
            .storage()
            .latest_thread_mission(&req.project, &req.thread)
            .map_err(|e| e.to_string())?;
        id.map(|id| self.state(&id).map(|state| outcome(&state)))
            .transpose()
    }

    pub fn conversation_plan(
        &self,
        project: &str,
        thread: &str,
        source: &PlanSource,
    ) -> Result<ProposedPlan, String> {
        let raw = self
            .storage()
            .plan_for_delegation(project, thread, &source.run_id, source.revision)
            .map_err(|e| e.to_string())?;
        let plan: ProposedPlan = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        if let Some(err) = validate_plan(&plan).first() {
            return Err(format!("{}: {}", err.path, err.message));
        }
        Ok(plan)
    }

    /// Only a persisted, approved revision can be used as an automatic assignment.
    /// A manual request without a schedulable plan takes the normal planner path.
    pub fn delegate(
        &self,
        fence: &RunFence,
        req: &DelegationRequest,
        source: Option<&PlanSource>,
    ) -> Result<MissionState, String> {
        if req.mode == ExecutionMode::Single {
            return Err("delegation disabled for this turn".into());
        }
        let run = self
            .storage()
            .get_run(&fence.run_id)
            .map_err(|e| e.to_string())?
            .ok_or("missing run")?;
        let thread = self
            .storage()
            .get_run_thread_id(&fence.run_id)
            .map_err(|e| e.to_string())?;
        if thread.as_deref() != Some(req.thread.as_str()) || run.project_id.as_str() != req.project
        {
            return Err("delegation belongs to another conversation".into());
        }
        let mut policy = req.policy.clone();
        let mut cards = Vec::new();
        let mut objective = req.objective.clone();
        if let Some(source) = source {
            let plan = self.conversation_plan(&req.project, &req.thread, source)?;
            objective = plan.objective.clone();
            let edits = self
                .storage()
                .list_edit_journal_for_run(&source.run_id, Some("applied"))
                .map_err(|e| e.to_string())?;
            if edits.is_empty() {
                cards = req.cards(&plan).unwrap_or_default();
            } else {
                policy["previousEdits"] = json!(
                    edits
                        .iter()
                        .map(|edit| &edit.path)
                        .take(64)
                        .collect::<Vec<_>>()
                );
            }
            policy["approvedPlan"] = json!(plan);
        }
        if req.mode == ExecutionMode::Auto
            && (cards.is_empty() || source.is_none_or(|s| s.run_id != fence.run_id))
        {
            return Err("this plan requires direct execution".into());
        }
        if cards.is_empty() {
            policy["alwaysPlan"] = json!(true);
        }
        let mode = policy["confirmMode"].as_str().unwrap_or("key");
        let autonomy = pipeline::confirmation_autonomy(mode)?;
        policy["conversation"] = self.conversation_context(req, &fence.run_id)?;
        self.create_inner(
            req.project.clone(),
            String::new(),
            objective,
            req.pipeline.clone(),
            Some(autonomy),
            policy,
            pipeline::default_budget(),
            "conversation",
            None,
            true,
            Some(Handoff {
                fence,
                source,
                cards,
            }),
        )
    }

    fn conversation_context(
        &self,
        req: &DelegationRequest,
        current: &str,
    ) -> Result<Value, String> {
        let runs = self
            .storage()
            .list_runs_for_task(&req.thread, 5)
            .map_err(|e| e.to_string())?;
        let mut turns = Vec::new();
        for (run, thread) in runs.into_iter().rev() {
            if run.id.as_str() == current
                || thread != req.thread
                || run.project_id.as_str() != req.project
            {
                continue;
            }
            let (_, event, _) = self
                .storage()
                .run_detail_transcript(run.id.as_str())
                .map_err(|e| e.to_string())?;
            let transcript = event
                .and_then(|e| serde_json::from_str::<Value>(&e.payload_json).ok())
                .unwrap_or_default();
            turns.push(json!({
                "request": clipped(&run.request, 700), "status": run.status.as_str(),
                "answer": clipped(transcript["text"].as_str().unwrap_or_default(), 1000),
            }));
        }
        Ok(json!({"history": turns, "request": clipped(&req.objective, 4000)}))
    }
}

fn clipped(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// A bounded tool result for the primary model and for restoring interrupted sessions.
pub fn outcome(state: &MissionState) -> Value {
    let tasks: Vec<_> = state.tasks.iter().filter(|t| !matches!(t.status.as_str(), "stale" | "superseded"))
        .take(16).map(|task| {
            let attempt = state.attempts.iter().rev().find(|a| a.task_id.as_deref() == Some(task.id.as_str()));
            json!({
                "id": task.id, "status": task.status, "objective": clipped(&task.card.objective, 300),
                "summary": attempt.map(|a| clipped(&a.summary, 600)),
                "reason": attempt.and_then(|a| a.reason.as_ref()).map(|s| clipped(s, 300)),
                "files": attempt.map(|a| a.changed_files.iter().take(32).collect::<Vec<_>>()),
                "verification": attempt.and_then(|a| a.verification.as_ref()).map(|v| json!({
                    "level": v.level, "passed": v.passed, "skipped": v.skipped, "outcome": v.outcome,
                })),
            })
        }).collect();
    json!({"missionId": state.id, "status": state.status, "tasks": tasks,
           "spentTokens": state.budget_ledger.spent_tokens, "spentCostUsd": state.budget_ledger.spent_cost_usd})
}
