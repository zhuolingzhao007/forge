use forge_domain::*;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExecutionIdentity {
    pub run_id: RunId,
    pub task_id: TaskId,
    pub attempt_id: AttemptId,
    pub session_id: SessionId,
    pub invocation_id: InvocationId,
    pub runtime_generation: u64,
}

#[derive(Debug, Clone)]
pub struct ExecutionEvent {
    pub identity: ExecutionIdentity,
    pub sequence: u64,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct ActiveExecution {
    pub identity: ExecutionIdentity,
    pub last_sequence: u64,
    pub terminal: bool,
    pub cancelled: bool,
}

impl ActiveExecution {
    pub fn new(identity: ExecutionIdentity) -> Self {
        Self { identity, last_sequence: 0, terminal: false, cancelled: false }
    }

    /// INV-002/003/004: enforce identity, ordering, single terminal state, and no new work after cancel.
    pub fn accepts_event(&mut self, event: &ExecutionEvent) -> Result<(), String> {
        if self.identity != event.identity {
            return Err("stale execution identity".into());
        }
        if self.terminal {
            return Err("execution already terminal".into());
        }
        if event.sequence <= self.last_sequence {
            return Err(format!("stale or duplicate sequence {} (last {})", event.sequence, self.last_sequence));
        }
        if self.cancelled {
            return Err("execution cancelled; no new tool or completion events accepted".into());
        }
        self.last_sequence = event.sequence;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        if self.terminal {
            return Err("terminal state already recorded".into());
        }
        self.terminal = true;
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }
}

/// INV-002: at most one active invocation per session.
#[derive(Default)]
pub struct InvocationRegistry {
    active: HashMap<SessionId, InvocationId>,
}

impl InvocationRegistry {
    pub fn register(&mut self, session: SessionId, invocation: InvocationId) -> Result<(), String> {
        if let Some(existing) = self.active.get(&session) {
            return Err(format!("session {session} already has active invocation {existing}"));
        }
        self.active.insert(session, invocation);
        Ok(())
    }
    pub fn release(&mut self, session: &SessionId, invocation: &InvocationId) -> bool {
        if self.active.get(session) == Some(invocation) {
            self.active.remove(session);
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancellationStage {
    Requested,
    InvocationAborting,
    ToolsStopping,
    ProcessesStopping,
    Reconciling,
    ReleasingResources,
    Completed,
}

pub fn next_cancel_stage(stage: CancellationStage) -> Result<CancellationStage, String> {
    use CancellationStage::*;
    Ok(match stage {
        Requested => InvocationAborting,
        InvocationAborting => ToolsStopping,
        ToolsStopping => ProcessesStopping,
        ProcessesStopping => Reconciling,
        Reconciling => ReleasingResources,
        ReleasingResources => Completed,
        Completed => return Err("cancellation already completed".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> ExecutionIdentity {
        ExecutionIdentity {
            run_id: RunId::from("r"),
            task_id: TaskId::from("t"),
            attempt_id: AttemptId::from("a"),
            session_id: SessionId::from("s"),
            invocation_id: InvocationId::from("i"),
            runtime_generation: 1,
        }
    }
    fn ev(seq: u64) -> ExecutionEvent {
        ExecutionEvent { identity: id(), sequence: seq, payload: serde_json::json!({}) }
    }

    #[test]
    fn rejects_stale_duplicate_and_post_cancel_events() {
        let mut active = ActiveExecution::new(id());
        assert!(active.accepts_event(&ev(1)).is_ok());
        assert!(active.accepts_event(&ev(1)).is_err());
        let mut stale = ev(2);
        stale.identity.runtime_generation = 2;
        assert!(active.accepts_event(&stale).is_err());
        active.cancel();
        assert!(active.accepts_event(&ev(2)).is_err());
    }

    #[test]
    fn terminal_once_and_single_active_invocation() {
        let mut active = ActiveExecution::new(id());
        active.finish().unwrap();
        assert!(active.finish().is_err());
        let mut reg = InvocationRegistry::default();
        reg.register(SessionId::from("s"), InvocationId::from("i1")).unwrap();
        assert!(reg.register(SessionId::from("s"), InvocationId::from("i2")).is_err());
        assert!(reg.release(&SessionId::from("s"), &InvocationId::from("i1")));
        reg.register(SessionId::from("s"), InvocationId::from("i2")).unwrap();
    }

    #[test]
    fn cancellation_stage_progresses_to_completed_once() {
        let mut stage = CancellationStage::Requested;
        for _ in 0..6 {
            stage = next_cancel_stage(stage).unwrap();
        }
        assert_eq!(stage, CancellationStage::Completed);
        assert!(next_cancel_stage(stage).is_err());
    }
}
