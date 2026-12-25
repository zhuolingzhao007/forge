use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, STATUS_RUNNING};

use super::{MissionRunner, WorkerGuard};
use crate::review;

static REVIEWERS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

impl MissionRunner {
    pub(super) fn maybe_review(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            return;
        }
        for gate in state
            .gates
            .iter()
            .filter(|g| g.status == "waiting_review" && matches!(g.name.as_str(), "architect_review" | "redteam"))
        {
            let key = format!("{}:{}", state.id, gate.id);
            if !REVIEWERS.lock().unwrap().insert(key.clone()) {
                continue;
            }
            let runner = self.clone();
            let forge_c = forge.clone();
            let mission_id = state.id.clone();
            let gate_id = gate.id.clone();
            let gate_name = gate.name.clone();
            let rt_clone = rt.clone();
            rt.spawn(async move {
                let _worker_guard = WorkerGuard::enter(&mission_id);
                let svc = MissionService::new(&forge_c);
                if let Err(err) = review::run_review_gate(
                    &forge_c,
                    &runner.hooks,
                    &mission_id,
                    &gate_id,
                    &gate_name,
                )
                .await
                {
                    let reason = review::review_pause_reason(&gate_name, &err);
                    runner
                        .hooks
                        .on_trace(&forge_c, &mission_id, &gate_id, "status", None, &reason);
                    if let Ok(cur) = svc.state(&mission_id) {
                        if cur.status == STATUS_RUNNING {
                            let _ = svc.execute(
                                &mission_id,
                                Command::Pause {
                                    reason: Some(reason),
                                },
                                "reviewer",
                                None,
                            );
                        }
                    }
                }
                REVIEWERS.lock().unwrap().remove(&key);
                if let Ok(st) = svc.state(&mission_id) {
                    runner.schedule_on(&rt_clone, &forge_c, &st);
                }
            });
        }
    }
}
