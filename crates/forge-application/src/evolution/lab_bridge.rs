//! Evolution → Lab bridge: send a proposal's workspace into Forge Lab as a
//! forked candidate so it can be edited, built, evaluated and promoted as a
//! Forge source change (the self-modification loop).

use super::*;
use crate::lab::LabService;
use forge_artifacts::{CaptureOptions, ObjectStore};
use std::path::Path;

impl EvolutionService {
    /// Capture the given workspace into a Fabric snapshot and fork it into a Lab
    /// candidate. The proposal records `lab_candidate_id` / `lab_snapshot_id`
    /// so the two centers stay linked.
    pub fn send_to_lab(&self, proposal_id: &str, workspace: &Path) -> Result<LabCandidate, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let root = workspace
            .canonicalize()
            .map_err(|e| ForgeError::InvalidInput(format!("workspace: {e}")))?;
        if !root.is_dir() {
            return Err(ForgeError::InvalidInput("workspace is not a directory".into()));
        }
        let now = now_millis();
        let project = match self.storage.find_project_by_root(&root.to_string_lossy())? {
            Some(project) => project,
            None => {
                let project = Project {
                    id: forge_domain::ProjectId::new(),
                    name: root
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "workspace".into()),
                    root: root.to_string_lossy().into_owned(),
                    created_at: now,
                    updated_at: now,
                };
                self.storage.upsert_project(&project)?;
                project
            }
        };
        let store = ObjectStore::new(&self.data_dir, self.storage.clone());
        let snapshot = store.capture_snapshot(&project.id, &root, &CaptureOptions::default())?;
        let lab = LabService::new(self.storage.clone(), &self.data_dir);
        let candidate = lab.create_candidate(Some(project.id.as_str()), snapshot.id.as_str(), None)?;
        let mut change = proposal.proposed_change.clone();
        if let Some(obj) = change.as_object_mut() {
            obj.insert("lab_candidate_id".into(), json!(candidate.id.as_str()));
            obj.insert("lab_snapshot_id".into(), json!(snapshot.id.as_str()));
        }
        self.storage.set_evolution_proposal_change(
            proposal.id.as_str(),
            &change.to_string(),
            now_millis(),
        )?;
        Ok(candidate)
    }
}
