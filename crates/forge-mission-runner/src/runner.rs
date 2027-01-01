//! Mission DAG scheduling and execution. A database lease spans the complete worker tree.

mod attempt;
pub(crate) mod lander;
mod merge;
pub(crate) mod org_planner;
mod planner;
pub(crate) mod role_report;
mod review_gate;
pub(crate) mod workspace_ops;
mod warm;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::service::{MissionService, MISSION_LEASE_TTL_MS};
use forge_mission::state::{MissionState, STATUS_RUNNING};

use crate::RunnerHooks;

pub use warm::evict_warm_sessions_for_mission;

static MISSION_WORKERS: LazyLock<Mutex<HashMap<String, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct WorkerGuard {
    execution: Arc<Execution>,
    mission_id: String,
    key: String,
}

impl Execution {
    fn reserve(self: &Arc<Self>, mission_id: &str, key: String) -> Option<WorkerGuard> {
        if !self.workers.lock().unwrap().insert(key.clone()) {
            return None;
        }
        *MISSION_WORKERS
            .lock()
            .unwrap()
            .entry(mission_id.to_string())
            .or_insert(0) += 1;
        Some(WorkerGuard {
            execution: self.clone(),
            mission_id: mission_id.to_string(),
            key,
        })
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.execution.workers.lock().unwrap().remove(&self.key);
        if let Ok(mut map) = MISSION_WORKERS.lock() {
            if let Some(count) = map.get_mut(&self.mission_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    map.remove(&self.mission_id);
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

pub struct MissionRunner {
    hooks: Arc<dyn RunnerHooks>,
    active: Mutex<HashMap<(usize, String), Weak<Execution>>>,
}

// Task IDs are local to one Mission. A takeover creates a new set even in the same process.
struct Execution {
    hooks: Arc<dyn RunnerHooks>,
    svc: Arc<MissionService>,
    workers: Mutex<HashSet<String>>,
}

impl MissionRunner {
    pub fn new(hooks: Arc<dyn RunnerHooks>) -> Self {
        Self {
            hooks,
            active: Mutex::new(HashMap::new()),
        }
    }

    pub fn recover_on(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        startup: bool,
    ) -> Result<(), String> {
        let ids = forge
            .storage
            .mission_recovery_ids(startup)
            .map_err(|e| e.to_string())?;
        for id in ids {
            if let Err(err) = self.dispatch(rt, forge, &id) {
                eprintln!("mission {id} recovery failed: {err}");
            }
        }
        Ok(())
    }

    pub fn schedule_on(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            evict_warm_sessions_for_mission(self.hooks.clone(), forge.data_dir.clone(), &state.id);
            return;
        }
        if let Err(err) = self.dispatch(rt, forge, &state.id) {
            eprintln!("mission {} scheduling failed: {err}", state.id);
        }
    }

    fn dispatch(
        &self,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        id: &str,
    ) -> Result<(), String> {
        let key = (Arc::as_ptr(&forge.storage) as usize, id.to_string());
        let current = self
            .active
            .lock()
            .unwrap()
            .get(&key)
            .and_then(Weak::upgrade);
        let execution = match current {
            Some(active) if active.svc.check_execution(id).is_ok() => active,
            _ => {
                let Some(svc) = MissionService::claim(forge, id)? else {
                    return Ok(());
                };
                let execution = Arc::new(Execution {
                    hooks: self.hooks.clone(),
                    svc: Arc::new(svc),
                    workers: Mutex::new(HashSet::new()),
                });
                let mut active = self.active.lock().unwrap();
                active.retain(|_, entry| entry.strong_count() > 0);
                active.insert(key, Arc::downgrade(&execution));
                execution.heartbeat(rt, forge, id.to_string());
                execution
            }
        };
        let state = execution.svc.state(id)?;
        execution.schedule_on(rt, forge, &state);
        Ok(())
    }
}

impl Execution {
    fn heartbeat(self: &Arc<Self>, rt: &tokio::runtime::Handle, forge: &Arc<Forge>, id: String) {
        let weak = Arc::downgrade(self);
        let forge = Arc::downgrade(forge);
        let handle = rt.clone();
        rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(MISSION_LEASE_TTL_MS as u64 / 3)).await;
                let (Some(active), Some(forge)) = (weak.upgrade(), forge.upgrade()) else {
                    return;
                };
                match active.svc.renew() {
                    Ok(false) => return,
                    Err(err) => eprintln!("mission {id} heartbeat failed: {err}"),
                    Ok(true) => {
                        // A gate or a new task can be decided by another UI instance.
                        if let Ok(state) = active.svc.state(&id) {
                            active.schedule_on(&handle, &forge, &state);
                        }
                    }
                }
            }
        });
    }

    fn schedule_on(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) {
        if state.status != STATUS_RUNNING {
            return;
        }
        if let Some(attempt) = state.attempts.iter().find(|a| a.pending_merge()) {
            self.resume_merge(rt, forge, &state.id, &attempt.id);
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
            let Some(guard) = self.reserve(&state.id, format!("attempt:{}", attempt.id)) else {
                continue;
            };
            let runner = self.clone();
            let forge_c = forge.clone();
            let mission_id = state.id.clone();
            let attempt_id = attempt.id.clone();
            let rt_clone = rt.clone();
            rt.spawn(async move {
                let svc = &runner.svc;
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
                                infra: true,
                            },
                            "runner",
                            None,
                        );
                    }
                }
                runner.hooks.on_release_attempt(&mission_id, &attempt_id);
                drop(guard);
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

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExecutionProfile;
    use forge_mission::state::TaskState;
    use forge_runtime::PiRuntime;
    use forge_tools::SessionToolRouter;
    use serde_json::json;

    pub(super) struct TestHooks;

    #[async_trait::async_trait]
    impl RunnerHooks for TestHooks {
        async fn runtime(&self, _: &std::path::Path) -> Result<Arc<PiRuntime>, String> {
            unreachable!()
        }

        fn tool_router(&self) -> Arc<SessionToolRouter> {
            unreachable!()
        }

        fn resolve_execution(
            &self,
            _: &Arc<Forge>,
            _: &MissionState,
            _: Option<&TaskState>,
        ) -> ExecutionProfile {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn queued_attempts_deduplicate_per_mission_before_workers_start() {
        let forge = Arc::new(Forge::with_storage(Arc::new(
            forge_store::Storage::open_in_memory().unwrap(),
        )));
        let svc = MissionService::new(&forge);
        let runner = MissionRunner::new(Arc::new(TestHooks));
        let peer = MissionRunner::new(Arc::new(TestHooks));
        let rt = tokio::runtime::Handle::current();
        // No await here: both Missions must reserve their workers before either can finish.
        for _ in 0..2 {
            let mission = svc
                .create(
                    "p".into(),
                    String::new(),
                    "test".into(),
                    Some("quick".into()),
                    Some(2),
                    json!({"confirmMode": "auto"}),
                    json!({}),
                    "user",
                    None,
                )
                .unwrap();
            let task = serde_json::from_value(json!({
                "id": "T1", "objective": "add", "writeScope": ["src/lib.rs"], "risk": "low"
            }))
            .unwrap();
            svc.execute(
                &mission.id,
                Command::AddTasks {
                    plan_version: 1,
                    tasks: vec![task],
                },
                "user",
                None,
            )
            .unwrap();
            let state = svc
                .execute(&mission.id, Command::Start, "user", None)
                .unwrap();
            assert_eq!(state.attempts[0].id, "T1-a1");
            runner.schedule_on(&rt, &forge, &state);
            runner.schedule_on(&rt, &forge, &state);
            peer.recover_on(&rt, &forge, true).unwrap();
            assert_eq!(active_worker_count(&mission.id), 1);
            assert_eq!(svc.state(&mission.id).unwrap(), state);
        }
    }
}
