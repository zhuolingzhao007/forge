use std::sync::Arc;

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::state::{MissionState, STATUS_RUNNING};

use super::Execution;
use crate::review;

impl Execution {
    pub(super) fn maybe_review(
        self: &Arc<Self>,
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
            let Some(guard) = self.reserve(&state.id, format!("review:{}", gate.id)) else {
                continue;
            };
            let runner = self.clone();
            let forge_c = forge.clone();
            let mission_id = state.id.clone();
            let gate_id = gate.id.clone();
            let gate_name = gate.name.clone();
            let rt_clone = rt.clone();
            rt.spawn(async move {
                let svc = &runner.svc;
                if let Err(err) = review::run_review_gate(
                    &forge_c,
                    svc,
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
                drop(guard);
                if let Ok(st) = svc.state(&mission_id) {
                    runner.schedule_on(&rt_clone, &forge_c, &st);
                }
            });
        }
    }
}
