//! Fenced submission and installation checks share the lifecycle command writer.
use super::MissionService;
use crate::decide::{Command, decide};
use crate::scheduler;
use crate::state::{MissionState, STATUS_RUNNING};
use forge_store::MissionMerge;

impl MissionService {
    /// Pin the verified slot contents in the same transaction as AttemptSubmitted.
    pub fn submit_merge(
        &self,
        submit: Command,
        workspace: forge_store::WorkspaceMerge,
    ) -> Result<MissionMerge, String> {
        let lease = self.lease.as_ref().ok_or("missing execution lease")?;
        let Command::SubmitAttempt {
            attempt_id,
            changed_files,
            ..
        } = &submit
        else {
            return Err("expected a submission".into());
        };
        if !workspace
            .files
            .iter()
            .map(|f| &f.path)
            .eq(changed_files.iter())
        {
            return Err("merge paths differ from submission".into());
        }
        let merge = MissionMerge {
            mission_id: lease.mission_id.clone(),
            attempt_id: attempt_id.clone(),
            project_id: self.state(&lease.mission_id)?.project_id,
            generation: lease.generation,
            workspace,
        };
        let state = self.execute_inner(&lease.mission_id, submit, "runner", None, Some(&merge))?;
        self.check_merge(&state, &merge)?;
        Ok(merge)
    }

    pub fn check_merge(&self, state: &MissionState, merge: &MissionMerge) -> Result<(), String> {
        let lease = self.lease.as_ref().ok_or("missing execution lease")?;
        let attempt = state
            .attempts
            .iter()
            .find(|a| a.id == merge.attempt_id)
            .ok_or("merge attempt missing")?;
        let digest = merge.id().map_err(|e| e.to_string())?.to_hex();
        if state.id != lease.mission_id
            || merge.mission_id != state.id
            || merge.project_id != state.project_id
            || merge.generation <= 0
            || merge.generation > lease.generation
            || attempt.merge_id.as_ref() != Some(&digest)
            || !merge
                .workspace
                .files
                .iter()
                .map(|f| &f.path)
                .eq(attempt.changed_files.iter())
        {
            return Err("merge identity mismatch".into());
        }
        let task = state
            .tasks
            .iter()
            .find(|t| Some(&t.id) == attempt.task_id.as_ref())
            .ok_or("merge task missing")?;
        crate::guard::check_changes(
            &attempt.profile,
            &task.card.write_scope,
            &attempt.changed_files,
            &scheduler::locked_patterns(state),
        )?;
        decide(
            Some(state),
            &Command::AcceptAttempt {
                attempt_id: merge.attempt_id.clone(),
            },
        )?;
        Ok(())
    }

    pub fn accept_merge(&self, merge: &MissionMerge) -> Result<MissionState, String> {
        self.execute_inner(
            &merge.mission_id,
            Command::AcceptAttempt {
                attempt_id: merge.attempt_id.clone(),
            },
            "runner",
            None,
            Some(merge),
        )
    }

    pub fn check_attempt(&self, id: &str, attempt_id: &str) -> Result<(), String> {
        let state = self.state(id)?;
        if state.status != STATUS_RUNNING
            || !state
                .attempts
                .iter()
                .any(|a| a.id == attempt_id && matches!(a.status.as_str(), "running" | "takeover"))
        {
            return Err(format!(
                "mission {id} attempt {attempt_id} no longer active"
            ));
        }
        Ok(())
    }
}
