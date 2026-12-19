use forge_knowledge::KnowledgeService;
use forge_verification::VerificationEngine;
use forge_domain::ForgeError;
use forge_domain::*;
use forge_store::Storage;
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl Forge {
    pub fn knowledge(&self) -> KnowledgeService {
        KnowledgeService::new(self.storage.clone())
    }
}

pub struct Forge {
    pub storage: Arc<Storage>,
    pub projects: Arc<ProjectService>,
    pub runs: Arc<RunService>,
    pub verification: Arc<VerificationEngine>,
}

impl Forge {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, ForgeError> {
        let storage = Arc::new(Storage::open(data_dir.as_ref().join("forge.db"))?);
        Ok(Self::with_storage(storage))
    }

    pub fn with_storage(storage: Arc<Storage>) -> Self {
        Self {
            projects: Arc::new(ProjectService { storage: storage.clone() }),
            runs: Arc::new(RunService { storage: storage.clone() }),
            verification: Arc::new(VerificationEngine::new(Some(storage.clone()))),
            storage,
        }
    }
}

pub struct ProjectService {
    storage: Arc<Storage>,
}

impl ProjectService {
    pub fn open_project(&self, root: impl AsRef<Path>) -> Result<Project, ForgeError> {
        let root = root.as_ref().canonicalize().map_err(|e| {
            ForgeError::InvalidInput(format!("cannot open project {}: {e}", root.as_ref().display()))
        })?;
        if !root.is_dir() {
            return Err(ForgeError::InvalidInput(format!("not a directory: {}", root.display())));
        }
        let root_str = root.to_string_lossy().into_owned();
        if let Some(existing) = self.storage.find_project_by_root(&root_str)? {
            return Ok(existing);
        }
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let now = now_millis();
        let project = Project {
            id: ProjectId::new(),
            name,
            root: root_str,
            created_at: now,
            updated_at: now,
        };
        self.storage.upsert_project(&project)?;
        Ok(project)
    }

    pub fn list(&self) -> Result<Vec<Project>, ForgeError> {
        Ok(self.storage.list_projects()?)
    }
}

pub struct RunService {
    storage: Arc<Storage>,
}

impl RunService {
    pub fn create_run(
        &self,
        project_id: &ProjectId,
        request: &str,
        strategy: ExecutionStrategy,
        risk: RiskLevel,
        base_revision: Option<String>,
    ) -> Result<Run, ForgeError> {
        let now = now_millis();
        let run = Run {
            id: RunId::new(),
            project_id: project_id.clone(),
            request: request.to_string(),
            strategy,
            status: RunStatus::Created,
            risk,
            base_revision,
            plan_revision: 0,
            created_at: now,
            updated_at: now,
        };
        let payload = serde_json::json!({"strategy": run.strategy.as_str()}).to_string();
        self.storage.insert_run_with_event(&run, &payload)?;
        Ok(run)
    }

    pub fn transition(&self, run: &mut Run, status: RunStatus) -> Result<(), ForgeError> {
        run.status = status;
        run.updated_at = now_millis();
        let event_type = format!("run.{}", status.as_str());
        let payload = serde_json::json!({"status": status.as_str()}).to_string();
        self.storage.transition_run_with_event(run, &event_type, &payload)?;
        Ok(())
    }

    pub fn list_runs(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<Run>, ForgeError> {
        Ok(self.storage.list_runs(project_id, limit)?)
    }

    pub fn events(&self, run_id: &str, after_seq: i64, limit: usize) -> Result<Vec<forge_store::EventRecord>, ForgeError> {
        Ok(self.storage.list_events(Some(run_id), after_seq, limit)?)
    }

}

/// Default application data directory.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FORGE_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".forge")
}
