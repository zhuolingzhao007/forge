//! Unified Mission/Team DAG runner (`MissionRunner`).
//!
//! Drives planning, parallel worker execution, fixed-slot CoW isolation, warm session retry,
//! pre-merge VerificationEngine checks, and review/redteam gates for BOTH Desktop and CLI.

mod attempt;
mod planner;
mod review_gate;
mod warm;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, STATUS_RUNNING};

use crate::RunnerHooks;

pub use warm::evict_warm_sessions_for_mission;

static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static MISSION_WORKERS: LazyLock<Mutex<HashMap<String, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) struct WorkerGuard(String);

impl WorkerGuard {
    pub(super) fn enter(mission_id: &str) -> Self {
        *MISSION_WORKERS
            .lock()
            .unwrap()
            .entry(mission_id.to_string())
            .or_insert(0) += 1;
        Self(mission_id.to_string())
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = MISSION_WORKERS.lock() {
            if let Some(count) = map.get_mut(&self.0) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    map.remove(&self.0);
                }
            }
        }
    }
}

/// In-flight attempt/planner/reviewer tasks currently running for a mission.
pub fn active_worker_count(mission_id: &str) -> usize {
    MISSION_WORKERS
        .lock()
        .ok()
        .and_then(|m| m.get(mission_id).copied())
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct MissionRunner {
    hooks: Arc<dyn RunnerHooks>,
}

impl MissionRunner {
    pub fn new(hooks: Arc<dyn RunnerHooks>) -> Self {
        Self { hooks }
    }

    /// Spawn workers/planners/reviewers for every ready item on `state`. Idempotent per id.
    /// Must be called inside a Tokio runtime context (or supply a `Handle` via `schedule_on`).
    pub fn schedule(&self, forge: &Arc<Forge>, state: &MissionState) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            self.schedule_on(&handle, forge, state);
        }
    }

    pub fn schedule_on(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            evict_warm_sessions_for_mission(
                self.hooks.clone(),
                forge.data_dir.clone(),
                &state.id,
            );
            return;
        }
        self.maybe_plan(rt, forge, state);
        self.maybe_review(rt, forge, state);

        for attempt in &state.attempts {
            if attempt.status != "queued" {
                continue;
            }
            if state.tournaments.iter().any(|t| {
                matches!(t.status.as_str(), "running" | "judging")
                    && t.variants.iter().any(|v| v.attempt_id == attempt.id)
            }) {
                continue;
            }
            let key = attempt.id.clone();
            if !RUNNING.lock().unwrap().insert(key.clone()) {
                continue;
            }
            let runner = self.clone();
            let forge_c = forge.clone();
            let mission_id = state.id.clone();
            let attempt_id = attempt.id.clone();
            let rt_clone = rt.clone();
            rt.spawn(async move {
                let _worker_guard = WorkerGuard::enter(&mission_id);
                let svc = MissionService::new(&forge_c);
                if let Err(err) = runner
                    .run_attempt(forge_c.clone(), mission_id.clone(), attempt_id.clone())
                    .await
                {
                    let still_active = svc
                        .state(&mission_id)
                        .ok()
                        .and_then(|st| {
                            st.attempts
                                .into_iter()
                                .find(|a| a.id == attempt_id)
                                .map(|a| {
                                    st.status == STATUS_RUNNING
                                        && matches!(a.status.as_str(), "queued" | "running")
                                })
                        })
                        .unwrap_or(false);
                    if still_active {
                        let _ = svc.execute(
                            &mission_id,
                            Command::FailAttempt {
                                attempt_id: attempt_id.clone(),
                                reason: err.chars().take(240).collect::<String>(),
                            },
                            "runner",
                            None,
                        );
                    }
                }
                runner.hooks.on_release_attempt(&mission_id, &attempt_id);
                RUNNING.lock().unwrap().remove(&attempt_id);
                if let Ok(st) = svc.state(&mission_id) {
                    runner.schedule_on(&rt_clone, &forge_c, &st);
                }
                let hooks_bg = runner.hooks.clone();
                rt_clone.spawn(async move {
                    hooks_bg.on_attempt_finished(&forge_c, &mission_id, &attempt_id);
                });
            });
        }
    }

    /// Drives a started mission to terminal state (`completed` / `failed` / `paused` / `cancelled`)
    /// or returns an error on timeout. Used by CLI `forge team` and headless automation.
    pub async fn run_to_completion(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        timeout: Duration,
    ) -> Result<MissionState, String> {
        let svc = MissionService::new(forge);
        let handle = tokio::runtime::Handle::current();
        let started = Instant::now();
        loop {
            let st = svc.state(mission_id)?;
            if matches!(
                st.status.as_str(),
                "completed" | "failed" | "paused" | "cancelled"
            ) {
                evict_warm_sessions_for_mission(
                    self.hooks.clone(),
                    forge.data_dir.clone(),
                    mission_id,
                );
                return Ok(st);
            }
            self.schedule_on(&handle, forge, &st);
            if started.elapsed() > timeout {
                return Err(format!(
                    "mission {mission_id} timed out after {}s (status={})",
                    timeout.as_secs(),
                    st.status
                ));
            }
            // Wait if all workers are idle and mission has no queued/running work left (e.g. failed task waiting triage).
            let has_open_work = st.attempts.iter().any(|a| matches!(a.status.as_str(), "queued" | "running"))
                || st.gates.iter().any(|g| g.status == "waiting_review")
                || st.active_stage().map(|s| s.kind == "plan").unwrap_or(false)
                || active_worker_count(mission_id) > 0;
            if !has_open_work {
                // Give a brief grace tick for state transitions to settle before declaring stall.
                tokio::time::sleep(Duration::from_millis(120)).await;
                let st2 = svc.state(mission_id)?;
                if st2.last_seq == st.last_seq && active_worker_count(mission_id) == 0 {
                    return Ok(st2);
                }
            } else {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        }
    }
}
