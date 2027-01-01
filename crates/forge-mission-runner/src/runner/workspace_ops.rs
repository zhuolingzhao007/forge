//! Workspace lease operations (id, change refresh, submit/integrate/land).
//!
//! Kept separate from `attempt.rs` so each `TaskWorkspace` variant's lifecycle
//! lives next to its submit/merge policy rather than inside the agent turn loop.

use std::path::Path;
use std::sync::Arc;

use forge_application::Forge;
use forge_domain::Project;
use forge_mission::decide::Command;
use forge_mission::state::MissionState;
use forge_workspace::MergeWorkspace;

use super::{merge, Execution};
use crate::isolation::TaskWorkspace;
use crate::verification;

impl TaskWorkspace {
    pub(crate) fn workspace_id(
        &self,
        state_project_id: &str,
        project_domain_id: &str,
        mission_id: &str,
        attempt_id: &str,
    ) -> String {
        match self {
            Self::Direct(_) => state_project_id.to_string(),
            Self::LayerFs(work) => format!(
                "{}:layer-{}:{mission_id}:{attempt_id}:{}",
                project_domain_id,
                work.slot(),
                forge_domain::LeaseId::new()
            ),
            Self::GitWorktree(_) => {
                format!("{project_domain_id}:worktree:{mission_id}:{attempt_id}")
            }
        }
    }

    /// Refresh the exact changed file set after the worker turn finishes.
    pub(crate) async fn refresh_changes(
        self,
        changed: &mut Vec<String>,
    ) -> Result<Self, String> {
        match self {
            Self::LayerFs(mut work) => {
                let written = std::mem::take(changed);
                let (work, files) = tokio::task::spawn_blocking(move || {
                    let files = work.changes(&written);
                    (work, files)
                })
                .await
                .map_err(|e| e.to_string())?;
                *changed = files.map_err(|e| e.to_string())?;
                Ok(Self::LayerFs(work))
            }
            Self::GitWorktree(work) => {
                let files = work.collect_changes()?;
                *changed = files.into_iter().map(|(path, _)| path).collect();
                Ok(Self::GitWorktree(work))
            }
            other => Ok(other),
        }
    }
}

impl Execution {
    /// Submit, integrate, and land one attempt's workspace. Returns `Ok(None)`
    /// when an integration verification failed and the task was sent back.
    pub(super) async fn submit_workspace_and_land(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        attempt_id: &str,
        task_ws: TaskWorkspace,
        project: &Project,
        project_root: &Path,
        effective_level: u8,
        auto_verify: bool,
        mut submit: Command,
    ) -> Result<Option<MissionState>, String> {
        let svc = &self.svc;
        let accepted_state = match task_ws {
            TaskWorkspace::LayerFs(work) => {
                let integration = tokio::task::spawn_blocking(move || work.integrate())
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                // Work landed since this attempt forked, so the combined tree is unverified.
                if integration.rebased && auto_verify {
                    svc.check_attempt(mission_id, attempt_id)?;
                    self.hooks.on_trace(
                        forge,
                        mission_id,
                        attempt_id,
                        "status",
                        None,
                        "其他改动已先落盘，正在验证合并后的结果…",
                    );
                    let combined = forge
                        .slot_graph(
                            project,
                            &integration.path,
                            &format!("{}:merged:{}", project.id, forge_domain::LeaseId::new()),
                        )
                        .map_err(|e| e.to_string())?;
                    let files: Vec<String> =
                        integration.files.iter().map(|(path, _)| path.clone()).collect();
                    let vout = verification::verify_with_graph(
                        forge,
                        &integration.path,
                        project.id.as_str(),
                        effective_level,
                        &files,
                        combined,
                    )
                    .await?;
                    self.hooks.on_trace(
                        forge,
                        mission_id,
                        attempt_id,
                        "status",
                        None,
                        &vout.summary,
                    );
                    svc.execute(
                        mission_id,
                        Command::RecordAttemptVerification {
                            attempt_id: attempt_id.to_string(),
                            verification: vout.record,
                        },
                        "runner",
                        None,
                    )?;
                    if vout.ran_checks && !vout.passed {
                        // Code integration failure, not an environment error: send the task back like pre-merge checks do.
                        svc.execute(
                            mission_id,
                            Command::FailAttempt {
                                attempt_id: attempt_id.to_string(),
                                reason: vout.failure_reason,
                                infra: false,
                            },
                            "runner",
                            None,
                        )?;
                        return Ok(None);
                    }
                }
                let forge = forge.clone();
                let service = svc.clone();
                tokio::task::spawn_blocking(move || {
                    merge::submit_integration(&forge, &service, integration, submit)
                })
                .await
                .map_err(|e| e.to_string())??
            }
            TaskWorkspace::GitWorktree(mut work) => {
                let before_files = work.collect_changes()?;
                let forge_c = forge.clone();
                let service = svc.clone();
                let root = project_root.to_path_buf();
                let mid_c = mission_id.to_string();
                let aid_c = attempt_id.to_string();
                let result = tokio::task::spawn_blocking(move || -> Result<MissionState, String> {
                    let workspace = MergeWorkspace::new(&forge_c.data_dir, forge_c.storage.clone());
                    let (prepared, gc_guard) = workspace
                        .prepare(work.path(), &root, &before_files)
                        .map_err(|e| e.to_string())?;
                    let Command::SubmitAttempt { changed_files, .. } = &mut submit else {
                        return Err("expected a submission".into());
                    };
                    *changed_files = prepared.files.iter().map(|f| f.path.clone()).collect();
                    // Bytes are pinned in CAS; remove the linked worktree before landing.
                    work.cleanup();
                    let policy_org = service
                        .state(&mid_c)?
                        .policy
                        .get("org")
                        .filter(|v| v.is_object())
                        .cloned();
                    if let Some(policy_org) = policy_org {
                        super::lander::land_org_merge(
                            &forge_c,
                            &service,
                            &mid_c,
                            &aid_c,
                            policy_org,
                            submit,
                            prepared,
                            gc_guard,
                        )
                    } else {
                        let merge = service.submit_merge(submit, prepared)?;
                        drop(gc_guard);
                        merge::finish_merge(&forge_c, &service, &merge.mission_id, &merge.attempt_id)
                    }
                })
                .await
                .map_err(|e| e.to_string())??;
                result
            }
            TaskWorkspace::Direct(_) => {
                svc.execute(mission_id, submit, "runner", None)?;
                svc.execute(
                    mission_id,
                    Command::AcceptAttempt {
                        attempt_id: attempt_id.to_string(),
                    },
                    "runner",
                    None,
                )?
            }
        };
        Ok(Some(accepted_state))
    }
}
