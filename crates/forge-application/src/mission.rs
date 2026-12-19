use forge_domain::{now_millis, ForgeError};
use forge_store::{HandoffRecord, MissionRecord, Storage};
use std::sync::Arc;

pub struct MissionService {
    storage: Arc<Storage>,
}

impl MissionService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }
    pub fn create(&self, project_id: &str, objective: &str) -> Result<MissionRecord, ForgeError> {
        if objective.trim().is_empty() {
            return Err(ForgeError::InvalidInput("mission objective required".into()));
        }
        let now = now_millis();
        let record = MissionRecord {
            id: format!("mission-{}", uuid::Uuid::new_v4()),
            project_id: project_id.to_string(),
            objective: objective.to_string(),
            status: "active".to_string(),
            milestones_json: "[]".into(),
            decisions_json: "[]".into(),
            unresolved_json: "[]".into(),
            created_at: now,
            updated_at: now,
        };
        self.storage.upsert_mission(&record)?;
        Ok(record)
    }
    pub fn list(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<MissionRecord>, ForgeError> {
        Ok(self.storage.list_missions(project_id, limit)?)
    }
    pub fn add_handoff(
        &self,
        mission_id: &str,
        run_id: Option<&str>,
        completed: &str,
        remaining: &str,
        workspace_revision: &str,
    ) -> Result<HandoffRecord, ForgeError> {
        let mut mission = self
            .storage
            .get_mission(mission_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("mission not found: {mission_id}")))?;
        let remaining_list: Vec<String> = if remaining.trim().is_empty() {
            vec![]
        } else {
            remaining.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
        };
        let handoff = HandoffRecord {
            id: format!("handoff-{}", uuid::Uuid::new_v4()),
            mission_id: mission_id.to_string(),
            run_id: run_id.map(|s| s.to_string()),
            completed_json: serde_json::to_string(&vec![completed.to_string()]).unwrap_or_default(),
            remaining_json: serde_json::to_string(&remaining_list).unwrap_or_default(),
            decisions_json: "[]".into(),
            contracts_json: "[]".into(),
            evidence_json: "[]".into(),
            workspace_revision: workspace_revision.to_string(),
            created_at: now_millis(),
        };
        self.storage.insert_handoff(&handoff)?;
        mission.unresolved_json = handoff.remaining_json.clone();
        mission.updated_at = now_millis();
        mission.status = if remaining_list.is_empty() { "completed".into() } else { "active".into() };
        self.storage.upsert_mission(&mission)?;
        Ok(handoff)
    }
    /// Build the bounded context for the next Run without replaying any chat history.
    pub fn resume_context(&self, mission_id: &str) -> Result<String, ForgeError> {
        let mission = self
            .storage
            .get_mission(mission_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("mission not found: {mission_id}")))?;
        let handoff = self.storage.latest_handoff(mission_id)?;
        let mut out = format!("# Mission {}\nObjective: {}\nStatus: {}\n", mission.id, mission.objective, mission.status);
        if let Some(h) = handoff {
            out.push_str(&format!(
                "\n## Latest Handoff\nCompleted: {}\nRemaining: {}\nWorkspace revision: {}\n",
                h.completed_json, h.remaining_json, h.workspace_revision
            ));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mission_handoff_resume_context_is_bounded_and_persistent() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let svc = MissionService::new(storage);
        let m = svc.create("p1", "migrate billing").unwrap();
        svc.add_handoff(&m.id, Some("run-1"), "ported invoices", "port refunds\nadd e2e", "rev-1").unwrap();
        let ctx = svc.resume_context(&m.id).unwrap();
        assert!(ctx.contains("migrate billing"));
        assert!(ctx.contains("port refunds"));
        assert_eq!(svc.list(Some("p1"), 5).unwrap().len(), 1);
        let done = svc.add_handoff(&m.id, Some("run-2"), "done", "", "rev-2").unwrap();
        assert_eq!(done.mission_id, m.id);
        assert_eq!(svc.resume_context(&m.id).unwrap().contains("Status: completed"), true);
    }
}
