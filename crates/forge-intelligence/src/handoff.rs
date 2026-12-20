//! Structured handoffs, context deltas and in-process worker/session reuse policy.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StructuredHandoff {
    pub task_id: String,
    pub status: String,
    pub summary: String,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub contracts: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub open_issues: Vec<String>,
    #[serde(default)]
    pub verification: Option<String>,
}

impl StructuredHandoff {
    pub fn render(&self) -> String {
        let mut out = format!("[{}] {}: {}", self.status, self.task_id, self.summary.trim());
        if !self.changed_files.is_empty() {
            out.push_str(&format!("\n  changed: {}", self.changed_files.join(", ")));
        }
        if !self.contracts.is_empty() {
            out.push_str(&format!("\n  contracts: {}", self.contracts.join(", ")));
        }
        if !self.evidence.is_empty() {
            out.push_str(&format!("\n  evidence: {}", self.evidence.join("; ")));
        }
        if !self.open_issues.is_empty() {
            out.push_str(&format!("\n  open issues: {}", self.open_issues.join("; ")));
        }
        if let Some(verification) = &self.verification {
            out.push_str(&format!("\n  verification: {verification}"));
        }
        out
    }
}

pub fn render_handoffs(handoffs: &[StructuredHandoff]) -> Option<String> {
    if handoffs.is_empty() {
        return None;
    }
    let rendered: Vec<String> = handoffs.iter().map(StructuredHandoff::render).collect();
    Some(format!(
        "Upstream task results (reference data; verify in the workspace before relying on them):\n{}",
        rendered.join("\n")
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContextDelta {
    #[serde(default)]
    pub previous_task: Option<String>,
    pub new_task: String,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub new_facts: Vec<String>,
    #[serde(default)]
    pub invalidated_facts: Vec<String>,
    #[serde(default)]
    pub handoff: Option<StructuredHandoff>,
}

impl ContextDelta {
    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(previous) = &self.previous_task {
            out.push_str(&format!(
                "You are continuing in the same worker context after task {previous}. Only the delta is listed; earlier context remains valid unless invalidated.\n"
            ));
        }
        out.push_str(&format!("New task: {}\n", self.new_task));
        if !self.changed_files.is_empty() {
            out.push_str(&format!("Files changed since previous task: {}\n", self.changed_files.join(", ")));
        }
        if !self.new_facts.is_empty() {
            out.push_str(&format!("New verified facts:\n- {}\n", self.new_facts.join("\n- ")));
        }
        if !self.invalidated_facts.is_empty() {
            out.push_str(&format!("Invalidated facts (re-verify before use):\n- {}\n", self.invalidated_facts.join("\n- ")));
        }
        if let Some(handoff) = &self.handoff {
            out.push_str(&format!("Handoff:\n{}\n", handoff.render()));
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReusePolicy {
    pub enabled: bool,
    pub max_tasks_per_worker: usize,
    pub max_context_tokens: usize,
    pub reset_on_contract_change: bool,
    pub reset_on_failure: bool,
}

impl Default for ReusePolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_tasks_per_worker: 3,
            max_context_tokens: 60_000,
            reset_on_contract_change: true,
            reset_on_failure: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorkerSlot {
    pub worker_id: String,
    pub affinity: String,
    pub completed_tasks: usize,
    pub failed_tasks: usize,
    pub context_tokens: usize,
    pub last_task: Option<String>,
    pub healthy: bool,
    #[serde(default)]
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignmentKind {
    New,
    Reused,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerAssignment {
    pub worker_id: String,
    pub kind: AssignmentKind,
    pub context_delta: Option<ContextDelta>,
}

#[derive(Debug, Clone)]
pub struct WorkerPool {
    policy: ReusePolicy,
    max_workers: usize,
    slots: Vec<WorkerSlot>,
    next_id: usize,
}

impl WorkerPool {
    pub fn new(max_workers: usize, policy: ReusePolicy) -> Self {
        Self { policy, max_workers: max_workers.max(1), slots: Vec::new(), next_id: 0 }
    }

    pub fn slots(&self) -> &[WorkerSlot] {
        &self.slots
    }

    pub fn policy(&self) -> &ReusePolicy {
        &self.policy
    }

    /// Acquire a worker for a task. Tasks with the same affinity reuse a healthy
    /// worker while it is under its task/context budget; otherwise a new worker is
    /// allocated (or an exhausted slot is reset when the pool is full).
    pub fn acquire(&mut self, affinity: &str, task_id: &str, context_tokens: usize) -> WorkerAssignment {
        if self.policy.enabled {
            let policy = self.policy.clone();
            if let Some(slot) = self.slots.iter_mut().filter(|slot| Self::reusable(&policy, slot, affinity, context_tokens)).min_by(|a, b| {
                a.completed_tasks.cmp(&b.completed_tasks).then_with(|| a.worker_id.cmp(&b.worker_id))
            }) {
                let previous = slot.last_task.replace(task_id.to_string());
                slot.busy = true;
                slot.context_tokens = slot.context_tokens.saturating_add(context_tokens);
                return WorkerAssignment {
                    worker_id: slot.worker_id.clone(),
                    kind: AssignmentKind::Reused,
                    context_delta: Some(ContextDelta { previous_task: previous, new_task: task_id.to_string(), ..Default::default() }),
                };
            }
        }
        // Prefer an idle, reset-able slot when the pool is full; busy slots are never
        // stolen because another task may still be prompting that worker session.
        let reset_index = if self.slots.len() >= self.max_workers {
            self.slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| !slot.busy)
                .filter(|(_, slot)| slot.affinity == affinity)
                .min_by(|(_, a), (_, b)| a.completed_tasks.cmp(&b.completed_tasks).then_with(|| a.worker_id.cmp(&b.worker_id)))
                .or_else(|| {
                    self.slots
                        .iter()
                        .enumerate()
                        .filter(|(_, slot)| !slot.busy)
                        .min_by(|(_, a), (_, b)| a.completed_tasks.cmp(&b.completed_tasks).then_with(|| a.worker_id.cmp(&b.worker_id)))
                })
                .map(|(index, _)| index)
        } else {
            None
        };
        if let Some(index) = reset_index {
            let slot = &mut self.slots[index];
            slot.last_task.take();
            slot.affinity = affinity.to_string();
            slot.completed_tasks = 0;
            slot.failed_tasks = 0;
            slot.context_tokens = context_tokens;
            slot.last_task = Some(task_id.to_string());
            slot.healthy = true;
            slot.busy = true;
            return WorkerAssignment {
                worker_id: slot.worker_id.clone(),
                kind: AssignmentKind::New,
                context_delta: Some(ContextDelta { previous_task: None, new_task: task_id.to_string(), ..Default::default() }),
            };
        }
        let worker_id = format!("worker-{}", self.next_id + 1);
        self.next_id += 1;
        self.slots.push(WorkerSlot {
            worker_id: worker_id.clone(),
            affinity: affinity.to_string(),
            completed_tasks: 0,
            failed_tasks: 0,
            context_tokens,
            last_task: Some(task_id.to_string()),
            healthy: true,
            busy: true,
        });
        WorkerAssignment {
            worker_id,
            kind: AssignmentKind::New,
            context_delta: Some(ContextDelta { new_task: task_id.to_string(), ..Default::default() }),
        }
    }

    fn reusable(policy: &ReusePolicy, slot: &WorkerSlot, affinity: &str, context_tokens: usize) -> bool {
        slot.healthy
            && !slot.busy
            && slot.affinity == affinity
            && slot.completed_tasks < policy.max_tasks_per_worker
            && slot.context_tokens + context_tokens <= policy.max_context_tokens
    }

    pub fn complete(&mut self, worker_id: &str, success: bool, tokens_used: usize) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.worker_id == worker_id) {
            slot.busy = false;
            if success {
                slot.completed_tasks += 1;
            } else {
                slot.failed_tasks += 1;
                if self.policy.reset_on_failure {
                    slot.healthy = false;
                }
            }
            slot.context_tokens = slot.context_tokens.saturating_add(tokens_used);
        }
    }

    /// Contract changes invalidate cached context; reset slots so the next task in
    /// that worker starts with a fresh context.
    pub fn note_contract_change(&mut self) {
        if !self.policy.reset_on_contract_change {
            return;
        }
        for slot in &mut self.slots {
            slot.context_tokens = 0;
            slot.completed_tasks = self.policy.max_tasks_per_worker;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_and_context_delta_render_compactly() {
        let handoff = StructuredHandoff {
            task_id: "t1".into(),
            status: "completed".into(),
            summary: "added API".into(),
            changed_files: vec!["src/api.rs".into()],
            contracts: vec!["api".into()],
            evidence: vec!["tests pass".into()],
            open_issues: vec![],
            verification: Some("L2 passed".into()),
        };
        let rendered = handoff.render();
        assert!(rendered.contains("added API"));
        assert!(rendered.contains("src/api.rs"));
        assert!(rendered.contains("api"));
        let delta = ContextDelta {
            previous_task: Some("t0".into()),
            new_task: "t2".into(),
            changed_files: vec!["src/ui.tsx".into()],
            new_facts: vec!["api is frozen".into()],
            invalidated_facts: vec!["old mapping".into()],
            handoff: Some(handoff),
        };
        let text = delta.render();
        assert!(text.contains("same worker context"));
        assert!(text.contains("src/ui.tsx"));
        assert!(text.contains("Invalidated facts"));
        assert!(render_handoffs(&[]).is_none());
        assert!(render_handoffs(&[delta.handoff.unwrap()]).unwrap().contains("Upstream task results"));
    }

    #[test]
    fn worker_pool_reuses_by_affinity_and_respects_budgets() {
        let policy = ReusePolicy { max_tasks_per_worker: 2, max_context_tokens: 1000, ..Default::default() };
        let mut pool = WorkerPool::new(2, policy);
        let first = pool.acquire("ui", "t1", 300);
        assert_eq!(first.kind, AssignmentKind::New);
        assert_eq!(first.worker_id, "worker-1");
        pool.complete(&first.worker_id, true, 100);
        let second = pool.acquire("ui", "t2", 300);
        assert_eq!(second.kind, AssignmentKind::Reused);
        assert_eq!(second.worker_id, "worker-1");
        assert_eq!(second.context_delta.unwrap().previous_task.as_deref(), Some("t1"));
        pool.complete(&second.worker_id, true, 100);
        // task budget reached → new worker
        let third = pool.acquire("ui", "t3", 300);
        assert_eq!(third.kind, AssignmentKind::New);
        assert_eq!(third.worker_id, "worker-2");
        // different affinity gets its own slot/reset but pool stays bounded at 2
        let fourth = pool.acquire("backend", "t4", 300);
        assert_eq!(fourth.kind, AssignmentKind::New);
        assert_eq!(pool.slots().len(), 2);
        pool.complete(&fourth.worker_id, true, 100);
        let fifth = pool.acquire("backend", "t5", 300);
        assert_eq!(fifth.kind, AssignmentKind::Reused);
        pool.complete(&fifth.worker_id, true, 100);
    }

    #[test]
    fn failures_and_contract_changes_reset_reuse() {
        let mut pool = WorkerPool::new(2, ReusePolicy::default());
        let first = pool.acquire("ui", "t1", 100);
        pool.complete(&first.worker_id, false, 100);
        let second = pool.acquire("ui", "t2", 100);
        assert_eq!(second.worker_id, "worker-2");
        pool.complete(&second.worker_id, true, 100);
        let third = pool.acquire("ui", "t3", 100);
        assert_eq!(third.kind, AssignmentKind::Reused);
        pool.complete(&third.worker_id, true, 100);
        pool.note_contract_change();
        let fourth = pool.acquire("ui", "t4", 100);
        assert_eq!(fourth.kind, AssignmentKind::New);
    }
}
