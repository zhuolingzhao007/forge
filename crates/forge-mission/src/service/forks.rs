//! What-if branches reuse the same lifecycle writer and persistence projections.
use super::{MissionService, lock_for, new_mission_id, row_from_state};
use crate::decide::Command;
use crate::events::MissionEvent;
use crate::now_ms;
use crate::state::{MissionState, reduce};
use forge_store::{MissionProjections, NewMissionEvent};
use serde_json::{Value, json};

impl MissionService {
    /// §8.4 what-if fork: copy the parent's event stream into a child mission with an
    /// independent budget share and a variant tag, then continue independently.
    pub fn fork(
        &self,
        parent_id: &str,
        at_stage_id: Option<String>,
        variant: String,
        reason: Option<String>,
    ) -> Result<MissionState, String> {
        if !matches!(
            variant.as_str(),
            "plan_override" | "model_override" | "constraint_change"
        ) {
            return Err(format!("unsupported fork variant: {variant}"));
        }
        let lock = lock_for(parent_id);
        let _guard = lock.lock().unwrap();
        let storage = self.storage();
        let rows = storage
            .mission_list(None, 1000)
            .map_err(|e| e.to_string())?;
        let children: Vec<_> = rows
            .iter()
            .filter(|r| r.parent_id.as_deref() == Some(parent_id))
            .collect();
        let active_children = children.iter().filter(|r| r.archived_at.is_none()).count();
        if active_children >= 3 {
            return Err("fork limit reached (max 3 active forks)".into());
        }
        let parent_state = self.load_state(parent_id)?;
        parent_state.require_forkable()?;
        if let Some(target) = &at_stage_id {
            if !parent_state
                .stages
                .iter()
                .any(|s| &s.id == target && s.status == "passed")
            {
                return Err(format!("fork stage must be a passed stage: {target}"));
            }
        }
        let fork_seq = children
            .iter()
            .filter_map(|r| r.fork_seq)
            .max()
            .unwrap_or(0)
            + 1;
        let parent_events = storage
            .mission_load_events(parent_id, 0)
            .map_err(|e| e.to_string())?;
        if parent_events.is_empty() {
            return Err(format!("parent mission has no events: {parent_id}"));
        }
        if parent_events.last().map(|e| e.seq) != Some(parent_state.last_seq) {
            return Err(format!("parent mission {parent_id} changed while forking"));
        }
        let child_id = new_mission_id();
        let mut child = MissionState {
            id: child_id.clone(),
            ..Default::default()
        };
        for e in &parent_events {
            let ev: MissionEvent = serde_json::from_value(e.payload.clone())
                .map_err(|err| format!("invalid parent event {}: {err}", e.seq))?;
            reduce(&mut child, &ev, e.seq, e.ts);
        }
        child.id = child_id.clone();
        let shared_budget = if let Some(max) = parent_state.budget_ledger.max_cost_usd {
            let remaining = (max
                - parent_state.budget_ledger.spent_cost_usd
                - parent_state.budget_ledger.reserved_cost_usd)
                .max(0.0);
            let share = (remaining * 0.25 * 100.0).round() / 100.0;
            let mut b = if parent_state.budget.is_object() {
                parent_state.budget.clone()
            } else {
                json!({})
            };
            b["maxCostUsd"] = json!(share);
            b["costUsd"] = json!(share);
            b
        } else {
            parent_state.budget.clone()
        };
        let ts = now_ms();
        let fork_event = MissionEvent::MissionForked {
            parent_id: parent_id.to_string(),
            fork_seq,
            variant,
            reason,
            at_stage_id,
            budget: shared_budget,
        };
        let next_seq = parent_events.last().map(|e| e.seq).unwrap_or(0) + 1;
        reduce(&mut child, &fork_event, next_seq, ts);
        child.created_at = ts;
        child.updated_at = ts;
        let mut new_events: Vec<NewMissionEvent> = parent_events
            .iter()
            .map(|e| NewMissionEvent {
                ts: e.ts,
                actor: e.actor.clone(),
                event_type: e.event_type.clone(),
                payload: e.payload.clone(),
                idem_key: None,
                causation: None,
                correlation: None,
            })
            .collect();
        new_events.push(NewMissionEvent {
            ts,
            actor: "user".into(),
            event_type: fork_event.event_type().to_string(),
            payload: serde_json::to_value(&fork_event).map_err(|e| e.to_string())?,
            idem_key: None,
            causation: None,
            correlation: None,
        });
        let row = row_from_state(&child, None);
        let stored = storage
            .mission_commit(&row, &new_events, &MissionProjections::default())
            .map_err(|e| e.to_string())?;
        if let Some(last) = stored.last() {
            child.last_seq = last.seq;
        }
        self.cache_put(&child);
        Ok(child)
    }

    /// §8.4 adopt a fork: copy the child's progress into the parent and archive the child.
    pub fn adopt_fork(&self, child_id: &str) -> Result<MissionState, String> {
        let child = self.load_state(child_id)?;
        let parent_id = child
            .parent_id
            .clone()
            .ok_or_else(|| "mission is not a fork".to_string())?;
        let snapshot = serde_json::to_value(&child).map_err(|e| e.to_string())?;
        let result = self.execute(
            &parent_id,
            Command::AdoptFork {
                child_id: child_id.to_string(),
                snapshot,
            },
            "user",
            None,
        );
        // A repeated adoption, including a legacy one without an idempotency key,
        // returns current parent progress. A manually archived fork is different.
        if result.is_err()
            && self
                .storage()
                .mission_fork_adopted(&parent_id, child_id, child.last_seq)
                .map_err(|e| e.to_string())?
        {
            return self.load_state(&parent_id);
        }
        result
    }

    pub fn compare(&self, parent_id: &str, child_id: &str) -> Result<Value, String> {
        let p = self.load_state(parent_id)?;
        let c = self.load_state(child_id)?;
        let summarize = |s: &MissionState| {
            json!({
                "id": s.id,
                "status": s.status,
                "planVersion": s.plan_version,
                "tasks": s.tasks.len(),
                "mergedTasks": s.tasks.iter().filter(|t| t.status == "merged").count(),
                "attempts": s.attempts.len(),
                "spentCostUsd": s.budget_ledger.spent_cost_usd,
                "findings": s.findings.len(),
                "regressionTests": s.regression_tests.len(),
            })
        };
        Ok(json!({
            "parent": summarize(&p),
            "child": summarize(&c),
            "delta": {
                "planVersion": c.plan_version - p.plan_version,
                "tasks": c.tasks.len() as i64 - p.tasks.len() as i64,
                "spentCostUsd": c.budget_ledger.spent_cost_usd - p.budget_ledger.spent_cost_usd,
            }
        }))
    }
}
