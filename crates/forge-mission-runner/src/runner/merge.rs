use super::{Command, Execution, Forge, MissionService, MissionState};
use forge_workspace::{Integration, MergeWorkspace};
use std::sync::Arc;

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;

pub(super) fn submit_integration(
    forge: &Forge,
    service: &MissionService,
    mut integration: Integration,
    mut submit: Command,
) -> Result<MissionState, String> {
    let Command::SubmitAttempt { changed_files, .. } = &mut submit else {
        return Err("expected a submission".into());
    };
    let workspace = MergeWorkspace::new(&forge.data_dir, forge.storage.clone());
    let (prepared, gc_guard) = workspace
        .prepare(&integration.path, &integration.root, &integration.files)
        .map_err(|e| e.to_string())?;
    *changed_files = prepared.files.iter().map(|f| f.path.clone()).collect();
    // The object store now holds every byte; unmount before the mission can finish.
    integration.release_mounts();
    let merge = service.submit_merge(submit, prepared)?;
    drop(gc_guard);
    // The integration lock stays held until the write-back is in the user's tree.
    let result = finish_merge(forge, service, &merge.mission_id, &merge.attempt_id);
    drop(integration);
    result
}

pub(super) fn finish_merge(
    forge: &Forge,
    service: &MissionService,
    id: &str,
    attempt: &str,
) -> Result<MissionState, String> {
    let apply = || -> Result<MissionState, String> {
        let merge = forge
            .storage
            .mission_merge(id, attempt)
            .map_err(|e| e.to_string())?
            .ok_or("missing merge manifest")?;
        let check = || service.check_merge(&service.state(id)?, &merge);
        check()?;
        let project = forge
            .projects
            .project_for_workspace(&merge.project_id)
            .map_err(|e| e.to_string())?;
        let mut installed = Vec::new();
        let result = MergeWorkspace::new(&forge.data_dir, forge.storage.clone())
            .apply_with_progress(
                &merge,
                check,
                || service.accept_merge(&merge),
                |path| installed.push(path.to_owned()),
            );
        if !installed.is_empty() {
            if let Ok(graph) = forge.workspace_graph(&project) {
                graph.invalidate(&installed);
            }
        }
        result.map_err(|e| e.to_string())
    };
    match apply() {
        Ok(state) => Ok(state),
        Err(error) => {
            let state = service.state(id)?;
            if state
                .attempts
                .iter()
                .any(|a| a.id == attempt && a.pending_merge())
            {
                service.execute(
                    id,
                    Command::Pause {
                        reason: Some(format!("合并 {attempt} 中断，请检查工作区后继续：{error}")),
                    },
                    "runner",
                    None,
                )?;
            }
            Err(error)
        }
    }
}

impl Execution {
    pub(super) fn resume_merge(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        id: &str,
        attempt: &str,
    ) {
        // A live worker holds this key until the normal submission path returns.
        let Some(guard) = self.reserve(id, format!("attempt:{attempt}")) else {
            return;
        };
        let forge = forge.clone();
        let execution = self.clone();
        let handle = rt.clone();
        let id = id.to_owned();
        let attempt = attempt.to_owned();
        rt.spawn_blocking(move || {
            let result = finish_merge(&forge, &execution.svc, &id, &attempt);
            drop(guard);
            match result {
                Ok(state) => {
                    execution.schedule_on(&handle, &forge, &state);
                    execution.hooks.on_attempt_finished(&forge, &id, &attempt);
                }
                Err(error) => eprintln!("mission {id} merge {attempt}: {error}"),
            }
        });
    }
}
