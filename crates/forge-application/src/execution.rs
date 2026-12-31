//! Single-turn lifecycle. The host prepares input and renders progress. Only the
//! execution holding the lease can checkpoint or publish a terminal result.
use std::time::{Duration, Instant};

use forge_domain::{ExecutionStrategy, ForgeError, Project, RiskLevel, Run, RunStatus};
use serde_json::{Value, json};

use crate::{Forge, RecoveryService, RunLeaseGuard, RunService};

const LEASE_TTL_MS: i64 = 30_000;

/// Reserve identifiers before staging attachments or opening a Pi session.
pub struct PreparedTurn {
    run: Run,
    workspace: String,
    thread_id: String,
    session_id: String,
}

impl PreparedTurn {
    pub fn new(project: &Project, prompt: &str, thread_id: Option<String>) -> Self {
        let run = RunService::new_run(
            &project.id,
            prompt,
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        );
        let thread_id = thread_id.unwrap_or_else(|| run.id.to_string());
        Self {
            run,
            workspace: project.root.clone(),
            session_id: format!("session-{thread_id}"),
            thread_id,
        }
    }

    pub fn run_id(&self) -> &str {
        self.run.id.as_str()
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn start(
        mut self,
        forge: &Forge,
        resume_payload: &Value,
    ) -> Result<RunExecution, ForgeError> {
        let owner = format!("pid:{}:{}", std::process::id(), uuid::Uuid::new_v4());
        self.run.status = RunStatus::Executing;
        forge.storage.start_run_execution(
            &self.run,
            &self.thread_id,
            &self.session_id,
            &self.workspace,
            resume_payload,
            &owner,
            LEASE_TTL_MS,
        )?;
        Ok(RunExecution {
            lease: RunLeaseGuard::new(forge.storage.clone(), self.run.id.to_string(), owner, 1),
            recovery: forge.recovery(),
        })
    }
}

pub struct RunExecution {
    lease: RunLeaseGuard,
    recovery: RecoveryService,
}

impl RunExecution {
    pub fn fence(&self) -> forge_domain::RunFence {
        forge_domain::RunFence {
            run_id: self.run_id().to_owned(),
            owner: self.lease.owner().to_owned(),
            generation: self.lease.generation(),
        }
    }

    pub fn run_id(&self) -> &str {
        self.lease.run_id()
    }

    pub fn checkpoint(&self, phase: &str, payload: &Value) -> Result<(), ForgeError> {
        self.recovery.checkpoint_fenced(
            self.run_id(),
            self.lease.owner(),
            self.lease.generation(),
            phase,
            None,
            None,
            None,
            payload,
        )?;
        Ok(())
    }

    pub fn tool_finished(
        &self,
        name: &str,
        call_id: &str,
        is_error: bool,
    ) -> Result<(), ForgeError> {
        if matches!(
            name,
            "write_file" | "edit_file" | "replace_symbol_body" | "run_command"
        ) {
            self.checkpoint(
                "tool_finished",
                &json!({
                    "tool": name, "tool_call_id": call_id, "is_error": is_error,
                }),
            )?;
        }
        Ok(())
    }

    /// Called on runtime ticks, including during continuous token output.
    pub fn heartbeat(&self) -> impl FnMut() -> Result<(), ForgeError> + '_ {
        let mut last_attempt = Instant::now();
        let mut last_success = last_attempt;
        move || {
            if last_attempt.elapsed() < Duration::from_secs(5) {
                return Ok(());
            }
            last_attempt = Instant::now();
            match self.recovery.renew_lease(
                self.run_id(),
                self.lease.owner(),
                self.lease.generation(),
                LEASE_TTL_MS,
            ) {
                Ok(true) => last_success = last_attempt,
                Ok(false) => return Err(ForgeError::Other("租约丢失，已停止执行".into())),
                Err(err) if last_success.elapsed() < Duration::from_millis(LEASE_TTL_MS as u64) => {
                    eprintln!(
                        "[forge] lease renewal failed for run {}: {err}",
                        self.run_id()
                    );
                }
                Err(err) => return Err(err),
            }
            Ok(())
        }
    }

    pub async fn complete(
        self,
        status: RunStatus,
        transcript: &Value,
        source: &str,
    ) -> Result<(), ForgeError> {
        let status = status.as_str();
        let mut retries = 2;
        loop {
            let result = self.recovery.commit_completion_fenced(
                self.run_id(),
                self.lease.owner(),
                self.lease.generation(),
                status,
                status,
                transcript,
                &json!({"status": status}),
                &json!({"source": source}),
            );
            if retries == 0 || !matches!(result, Err(ForgeError::Storage(_))) {
                return result;
            }
            retries -= 1;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::Storage;
    use std::sync::Arc;

    #[tokio::test]
    async fn active_turn_owns_the_thread_and_terminal_write() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let forge = Forge::with_storage(storage.clone());
        let project = forge.projects.open_project(std::env::temp_dir()).unwrap();
        let prepare = || PreparedTurn::new(&project, "test", Some("shared".into()));
        let turn = prepare().start(&forge, &json!({})).unwrap();
        assert!(prepare().start(&forge, &json!({})).is_err());
        let mut run = storage.get_run(turn.run_id()).unwrap().unwrap();
        assert!(forge
            .runs
            .transition(&mut run, RunStatus::Completed)
            .is_err());
        assert_eq!(run.status, RunStatus::Executing);
        turn.tool_finished("read_file", "r", false).unwrap();
        turn.tool_finished("edit_file", "w", false).unwrap();
        let saved = storage.list_run_checkpoints(turn.run_id(), 20).unwrap();
        assert_eq!(saved.len(), 2);
        let transcript = json!({"text": "done"});
        let id = turn.run_id().to_string();
        turn.complete(RunStatus::Completed, &transcript, "test")
            .await
            .unwrap();
        assert_eq!(
            storage.get_run_resume_state(&id).unwrap().unwrap().status,
            "completed"
        );
        assert!(storage.get_run_lease(&id).unwrap().is_none());
        assert!(prepare().start(&forge, &json!({})).is_ok());
    }
}
