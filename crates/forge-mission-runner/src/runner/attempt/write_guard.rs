use std::sync::{Arc, Weak};
use forge_mission::service::MissionService;
use forge_tools::WriteGuard;

pub(super) struct MissionWriteGuard {
    service: Weak<MissionService>,
    projects: Arc<forge_application::ProjectService>,
    project_id: String,
    mission_id: String,
    attempt_id: String,
}

impl MissionWriteGuard {
    pub(super) fn new(
        service: &Arc<MissionService>,
        projects: Arc<forge_application::ProjectService>,
        project_id: String,
        mission_id: String,
        attempt_id: String,
    ) -> Self {
        Self {
            service: Arc::downgrade(service),
            projects,
            project_id,
            mission_id,
            attempt_id,
        }
    }
}

impl WriteGuard for MissionWriteGuard {
    fn check_write(&self, _tool: &str, _path: &str) -> Result<(), String> {
        self.projects
            .project_for_workspace(&self.project_id)
            .map_err(|e| e.to_string())?;
        self.service
            .upgrade()
            .ok_or("mission execution ended")?
            .check_attempt(&self.mission_id, &self.attempt_id)
    }
}
