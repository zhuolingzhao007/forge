//! Mission 2.0 kernel: event-sourced mission state, decisions, gates, scheduler,
//! blackboard/plan/triage/tournament/redteam, persistence service and learning.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use forge_application::Forge;
use state::MissionState;

pub mod api;
pub mod blackboard;
pub mod decide;
pub mod delegation;
pub mod events;
pub mod gates;
pub mod guard;
pub mod judge;
pub mod learning;
pub mod org;
pub mod org_api;
pub mod org_message;
pub mod org_sched;
pub mod pipeline;
pub mod plan;
pub mod plan_lint;
pub mod profiles;
pub mod redteam;
pub mod scheduler;
pub mod service;
pub mod state;
pub mod tournament;
pub mod triage;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;


/// Runtime hook installed by the desktop host to spawn queued attempts after
/// commands/reconciliation. Kernel stays independent from any specific runner.
static SCHEDULE_HOOK: OnceLock<Mutex<Option<fn(&Arc<Forge>, &MissionState)>>> = OnceLock::new();

pub fn set_schedule_hook(hook: fn(&Arc<Forge>, &MissionState)) {
    if let Ok(mut slot) = SCHEDULE_HOOK.get_or_init(|| Mutex::new(None)).lock() {
        *slot = Some(hook);
    }
}

pub fn auto_schedule(forge: &Arc<Forge>, state: &MissionState) {
    let hook = SCHEDULE_HOOK
        .get()
        .and_then(|slot| slot.lock().ok().and_then(|guard| *guard));
    if let Some(hook) = hook {
        hook(forge, state);
    }
}
