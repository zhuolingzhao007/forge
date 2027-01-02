use crate::agents::AgentRegistry;
use crate::collaboration::TeamCollaborationService;
use crate::conversations::ConversationService;
use crate::evolution::EvolutionService;
use crate::execution_manifest::ExecutionManifestService;
use crate::lab::LabService;
use crate::observations::ObservationService;
use crate::recovery::RecoveryService;
use crate::teams::TeamService;
use forge_domain::ForgeError;
use forge_domain::*;
use forge_knowledge::KnowledgeService;
use forge_store::Storage;
use forge_verification::VerificationEngine;
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl Forge {
    pub fn knowledge(&self) -> KnowledgeService {
        KnowledgeService::new(self.storage.clone())
    }

    pub fn agents(&self) -> AgentRegistry {
        AgentRegistry::new(self.storage.clone())
    }

    pub fn conversations(&self) -> ConversationService {
        ConversationService::new(self.storage.clone(), &self.data_dir)
    }

    pub fn teams(&self) -> TeamService {
        TeamService::new(self.storage.clone())
    }

    pub fn collaboration(&self) -> TeamCollaborationService {
        TeamCollaborationService::new(self.storage.clone())
    }

    pub fn manifests(&self) -> ExecutionManifestService {
        ExecutionManifestService::new(self.storage.clone())
    }

    pub fn observations(&self) -> ObservationService {
        ObservationService::new(self.storage.clone())
    }

    pub fn evolution(&self) -> EvolutionService {
        EvolutionService::new(self.storage.clone(), &self.data_dir)
    }

    pub fn lab(&self) -> LabService {
        LabService::new(self.storage.clone(), &self.data_dir)
    }

    pub fn recovery(&self) -> RecoveryService {
        RecoveryService::new(self.storage.clone(), &self.data_dir)
    }

    /// Collect deterministic observations for a finished run, refresh the
    /// Evolution Center opportunity aggregates and draft rule-based proposals
    /// (still approval-gated). Returns (observations, opportunities).
    pub fn observe_run(&self, run_id: &str) -> Result<(usize, usize), ForgeError> {
        let (obs, opps) = self.observe_run_facts(run_id)?;
        let open = self.evolution().list_opportunities(1_000)?;
        let _ = self
            .evolution()
            .auto_propose(&open, &forge_domain::AutoEvolutionPolicy::default());
        Ok((obs, opps))
    }

    /// Collect observations and aggregate opportunities WITHOUT drafting
    /// proposals, so an async LLM drafter can draft first (with deterministic
    /// fallback) instead of rule templates claiming `auto_key` first.
    pub fn observe_run_facts(&self, run_id: &str) -> Result<(usize, usize), ForgeError> {
        let observations = self.observations().collect_run(run_id)?;
        let opportunities = self.evolution().aggregate_opportunities()?;
        Ok((observations.len(), opportunities.len()))
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Persist what a prompt context assembly actually included and dropped
    /// (`context.manifest` event), so the Memory page can show what reached
    /// the model and what the budget discarded.
    #[allow(clippy::too_many_arguments)]
    pub fn record_context_manifest(
        &self,
        run_id: &str,
        project_id: Option<&str>,
        source: &str,
        budget: usize,
        used_tokens: usize,
        manifest: &[(String, String, usize)],
        dropped: &[(String, String, usize)],
    ) {
        let entry = |(kind, id, tokens): &(String, String, usize)| serde_json::json!({"kind": kind, "id": id, "tokens": tokens});
        let payload = serde_json::json!({
            "source": source,
            "budget": budget,
            "usedTokens": used_tokens,
            "items": manifest.iter().map(entry).collect::<Vec<_>>(),
            "dropped": dropped.iter().map(entry).collect::<Vec<_>>(),
        });
        let _ = self.storage.append_event(forge_store::NewEvent {
            project_id: project_id.map(str::to_string),
            run_id: Some(run_id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "context.manifest".into(),
            payload_json: payload.to_string(),
        });
    }

    pub fn ensure_builtin_agents(&self) -> Result<usize, ForgeError> {
        self.agents().ensure_builtins()
    }
}

pub struct Forge {
    pub storage: Arc<Storage>,
    pub projects: Arc<ProjectService>,
    pub workspaces: crate::workspaces::WorkspaceRegistry,
    pub runs: Arc<RunService>,
    pub verification: Arc<VerificationEngine>,
    pub data_dir: PathBuf,
}

impl Forge {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, ForgeError> {
        let dir = data_dir.as_ref();
        let storage = Arc::new(Storage::open(dir.join("forge.db"))?);
        AgentRegistry::new(storage.clone()).ensure_builtins()?;
        AgentRegistry::new(storage.clone()).ensure_org_builtin_roles()?;
        TeamService::new(storage.clone()).ensure_org_builtin_team()?;
        // Auto-expire transient Context Mode outputs older than 24h on open.
        let cutoff = forge_domain::now_millis().saturating_sub(24 * 60 * 60 * 1000);
        let _ = storage.purge_expired_context_sources(cutoff);
        Ok(Self {
            workspaces: Default::default(),
            projects: Arc::new(ProjectService::new(storage.clone())),
            runs: Arc::new(RunService {
                storage: storage.clone(),
            }),
            verification: Arc::new(
                VerificationEngine::new(Some(storage.clone())).with_data_dir(dir),
            ),
            storage,
            data_dir: dir.to_path_buf(),
        })
    }

    pub fn with_storage(storage: Arc<Storage>) -> Self {
        let data_dir = storage
            .path()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .unwrap_or_else(default_data_dir);
        Self {
            workspaces: Default::default(),
            projects: Arc::new(ProjectService::new(storage.clone())),
            runs: Arc::new(RunService {
                storage: storage.clone(),
            }),
            verification: Arc::new(VerificationEngine::new(Some(storage.clone()))),
            storage,
            data_dir,
        }
    }
}

pub struct ProjectService {
    storage: Arc<Storage>,
}

impl ProjectService {
    pub(crate) fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn open_project(&self, root: impl AsRef<Path>) -> Result<Project, ForgeError> {
        let project = Self::candidate(root.as_ref())?;
        Ok(self.storage.register_project(&project, None)?)
    }

    pub fn project_for_workspace(&self, id: &str) -> Result<Project, ForgeError> {
        Ok(self.storage.project_for_workspace(id)?)
    }

    pub fn rebind_project(&self, id: &str, root: impl AsRef<Path>) -> Result<Project, ForgeError> {
        let root = Self::canonical_root(root.as_ref())?;
        Ok(self.storage.rebind_project(id, &root)?)
    }

    /// Explicit confirmation that the directory now belongs to another project.
    pub fn open_replacement_project(
        &self,
        id: &str,
        root: impl AsRef<Path>,
    ) -> Result<Project, ForgeError> {
        let project = Self::candidate(root.as_ref())?;
        Ok(self.storage.register_project(&project, Some(id))?)
    }

    fn canonical_root(root: &Path) -> Result<String, ForgeError> {
        let root = root.canonicalize().map_err(|e| {
            ForgeError::InvalidInput(format!("cannot open project {}: {e}", root.display()))
        })?;
        if !root.is_dir() {
            return Err(ForgeError::InvalidInput(format!(
                "not a directory: {}",
                root.display()
            )));
        }
        root.into_os_string().into_string().map_err(|_| {
            ForgeError::InvalidInput("project path is not valid UTF-8".into())
        })
    }

    fn candidate(root: &Path) -> Result<Project, ForgeError> {
        let root = Self::canonical_root(root)?;
        let name = Path::new(&root)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let now = now_millis();
        Ok(Project {
            id: ProjectId::new(),
            name,
            root,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn list(&self) -> Result<Vec<Project>, ForgeError> {
        Ok(self.storage.list_projects()?)
    }
}

pub struct RunService {
    storage: Arc<Storage>,
}

impl RunService {
    pub(crate) fn new_run(
        project_id: &ProjectId,
        request: &str,
        strategy: ExecutionStrategy,
        risk: RiskLevel,
        base_revision: Option<String>,
    ) -> Run {
        let now = now_millis();
        Run {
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
        }
    }

    pub fn create_run(
        &self,
        project_id: &ProjectId,
        request: &str,
        strategy: ExecutionStrategy,
        risk: RiskLevel,
        base_revision: Option<String>,
    ) -> Result<Run, ForgeError> {
        let run = Self::new_run(project_id, request, strategy, risk, base_revision);
        let payload = serde_json::json!({"strategy": run.strategy.as_str()}).to_string();
        self.storage.insert_run_with_event(&run, &payload)?;
        Ok(run)
    }

    pub fn transition(&self, run: &mut Run, status: RunStatus) -> Result<(), ForgeError> {
        let mut next = run.clone();
        next.status = status;
        next.updated_at = now_millis();
        let event_type = format!("run.{}", status.as_str());
        let payload = serde_json::json!({"status": status.as_str()}).to_string();
        self.storage
            .transition_run_with_event(&next, &event_type, &payload)?;
        *run = next;
        Ok(())
    }

    pub fn list_runs(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Run>, ForgeError> {
        Ok(self.storage.list_runs(project_id, limit)?)
    }

    pub fn events(
        &self,
        run_id: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<forge_store::EventRecord>, ForgeError> {
        Ok(self.storage.list_events(Some(run_id), after_seq, limit)?)
    }

    pub fn get_run(&self, run_id: &str) -> Result<Option<Run>, ForgeError> {
        Ok(self.storage.get_run(run_id)?)
    }

    pub fn all_events(
        &self,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<forge_store::EventRecord>, ForgeError> {
        Ok(self.storage.list_events(None, after_seq, limit)?)
    }

    pub fn read_snapshot(
        &self,
        run_limit: usize,
    ) -> Result<(i64, Vec<Project>, Vec<Run>), ForgeError> {
        Ok(self.storage.read_snapshot(run_limit)?)
    }
}

/// Default application data directory.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FORGE_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".forge")
}
