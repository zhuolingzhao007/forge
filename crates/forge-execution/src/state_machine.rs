use forge_domain::{TaskStatus, TaskTransition};

/// Typed Task state machine: business code cannot assign arbitrary statuses.
pub fn transition(current: TaskStatus, action: TaskTransition) -> Result<TaskStatus, String> {
    use TaskStatus::*;
    use TaskTransition::*;
    let next = match (current, action) {
        (Pending, DependenciesSatisfied) => Ready,
        (Ready, ResourcesUnavailable) => WaitingResources,
        (Ready | WaitingResources, ResourcesAcquired) => Running,
        (Ready | Running, ApprovalRequired) => WaitingApproval,
        (WaitingApproval, ApprovalGranted) => Ready,
        (Running, ImplementationFinished) => Verifying,
        (Verifying, VerificationPassed) => Succeeded,
        (Verifying, VerificationFailed) => Failed,
        (Running, ExecutionFailed) => Failed,
        (Pending | Ready, DependencyFailed) => Blocked,
        (Failed | Blocked, RetryRequested) => Pending,
        (Pending | Ready | Blocked, SkipApproved) => Skipped,
        (
            Pending | Ready | WaitingResources | WaitingApproval | Running | Verifying | Blocked,
            CancelRequested,
        ) => Cancelling,
        (Cancelling, CancelCompleted) => Cancelled,
        (current, action) => {
            return Err(format!(
                "invalid task transition: {} --{:?}-->",
                current.as_str(),
                action
            ))
        }
    };
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_domain::TaskStatus::*;

    #[test]
    fn task_cannot_succeed_before_verification() {
        assert!(transition(Running, TaskTransition::VerificationPassed).is_err());
        assert_eq!(
            transition(Verifying, TaskTransition::VerificationPassed).unwrap(),
            Succeeded
        );
    }

    #[test]
    fn terminal_states_need_explicit_paths() {
        assert!(transition(Cancelled, TaskTransition::ResourcesAcquired).is_err());
        assert!(transition(Succeeded, TaskTransition::CancelRequested).is_err());
        assert_eq!(
            transition(Running, TaskTransition::CancelRequested).unwrap(),
            Cancelling
        );
        assert_eq!(
            transition(Cancelling, TaskTransition::CancelCompleted).unwrap(),
            Cancelled
        );
        assert_eq!(
            transition(Failed, TaskTransition::RetryRequested).unwrap(),
            Pending
        );
    }
}
