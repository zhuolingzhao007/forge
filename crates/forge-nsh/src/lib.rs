use forge_application::Forge;
use forge_domain::{ExecutionStrategy, RiskLevel, RunStatus};
use forge_protocol::app::*;
use forge_store::Storage;
use std::sync::Arc;

/// NSH bridge: converts the Application API to DTOs so NSH never touches Rust internals.
#[derive(Clone)]
pub struct NshBridge {
    storage: Arc<Storage>,
    projects: Arc<forge_application::ProjectService>,
    runs: Arc<forge_application::RunService>,
}

impl NshBridge {
    pub fn new(forge: &Forge) -> Self {
        Self { storage: forge.storage.clone(), projects: forge.projects.clone(), runs: forge.runs.clone() }
    }

    /// Snapshot cursor + rows read under one SQLite lock/transaction for consistency.
    pub fn snapshot(&self, run_limit: usize) -> Result<AppSnapshot, String> {
        let (cursor, projects, runs) = self
            .storage
            .read_snapshot(run_limit)
            .map_err(|e| e.to_string())?;
        Ok(AppSnapshot {
            cursor,
            projects: projects
                .into_iter()
                .map(|p| ProjectDto { id: p.id.to_string(), name: p.name, root: p.root, updated_at: p.updated_at })
                .collect(),
            runs: runs
                .into_iter()
                .map(|r| RunDto {
                    id: r.id.to_string(),
                    project_id: r.project_id.to_string(),
                    request: r.request,
                    strategy: r.strategy.as_str().to_string(),
                    status: r.status.as_str().to_string(),
                    risk: r.risk.as_str().to_string(),
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                })
                .collect(),
        })
    }

    pub fn events_since(&self, cursor: i64, limit: usize) -> Result<Vec<EventDto>, String> {
        let events = self.storage.list_events(None, cursor, limit).map_err(|e| e.to_string())?;
        Ok(events
            .into_iter()
            .map(|e| EventDto {
                seq: e.seq,
                event_type: e.event_type,
                payload: serde_json::from_str(&e.payload_json).unwrap_or(serde_json::Value::Null),
                created_at: e.created_at,
            })
            .collect())
    }

    pub async fn dispatch(&self, envelope: CommandEnvelope) -> CommandReceipt {
        let command_id = envelope.command_id.clone();
        let result: Result<Option<String>, String> = match envelope.command {
            AppCommand::OpenProject { path } => self
                .projects
                .open_project(&path)
                .map(|p| Some(p.id.to_string()))
                .map_err(|e| e.to_string()),
            AppCommand::CreateRun { project_id, request } => {
                let pid = forge_domain::ProjectId::from(project_id.as_str());
                self.runs
                    .create_run(&pid, &request, ExecutionStrategy::Focused, RiskLevel::Low, None)
                    .map(|run| Some(run.id.to_string()))
                    .map_err(|e| e.to_string())
            }
            AppCommand::CancelRun { run_id } => {
                let run = self.storage.get_run(&run_id).map_err(|e| e.to_string());
                match run {
                    Ok(Some(mut run)) => self
                        .runs
                        .transition(&mut run, RunStatus::Cancelled)
                        .map(|_| Some(run_id))
                        .map_err(|e| e.to_string()),
                    Ok(None) => Err("run not found".into()),
                    Err(e) => Err(e),
                }
            }
            AppCommand::RecoverRun { run_id } | AppCommand::ResumeRun { run_id } => {
                match self.storage.get_run(&run_id) {
                    Ok(Some(mut run)) => {
                        if run.status.is_terminal() {
                            Err(format!("run {run_id} is already terminal ({})", run.status.as_str()))
                        } else {
                            self.runs
                                .transition(&mut run, RunStatus::Paused)
                                .map(|_| Some(run_id))
                                .map_err(|e| e.to_string())
                        }
                    }
                    Ok(None) => Err("run not found".into()),
                    Err(e) => Err(e.to_string()),
                }
            }
            AppCommand::ResolveApproval { approval_id, .. } => {
                // approvals are resolved through CLI prompts today; the bridge reports it untracked
                Err(format!("approval {approval_id} is not registered in this bridge"))
            }
        };
        match result {
            Ok(entity_id) => CommandReceipt { command_id, accepted: true, entity_id, error: None },
            Err(error) => CommandReceipt { command_id, accepted: false, entity_id: None, error: Some(error) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_domain::now_millis;

    #[tokio::test]
    async fn bridge_snapshot_cursor_matches_events_and_dispatch_creates_run() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let forge = Forge::with_storage(storage);
        let project = forge.projects.open_project(std::env::temp_dir()).unwrap();
        let bridge = NshBridge::new(&forge);
        let receipt = bridge
            .dispatch(CommandEnvelope {
                command_id: "c1".into(),
                client_id: "ns1".into(),
                expected_revision: None,
                command: AppCommand::CreateRun { project_id: project.id.to_string(), request: "fix".into() },
            })
            .await;
        assert!(receipt.accepted);
        let snapshot = bridge.snapshot(10).unwrap();
        assert_eq!(snapshot.runs.len(), 1);
        assert!(snapshot.cursor > 0);
        let events = bridge.events_since(snapshot.cursor, 10).unwrap();
        assert!(events.is_empty());
        let _ = now_millis();
    }
}
