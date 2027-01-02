//! Desktop binding between one leased conversation turn and its optional Mission.
//! The Mission scheduler owns all worker state. Pi only receives the terminal result.
use async_trait::async_trait;
use crate::{mission, ui_sync};
use crate::ui_live::{UiPlanGate, is_cancelled, update_live};
use crate::ui_settings::UiSettings;
use forge_application::Forge;
use forge_domain::RunStatus;
use forge_tools::{PlanApprovalGate, PlanDecision};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use forge_domain::RunFence;
use forge_domain::planning::ProposedPlan;
use forge_mission::delegation::{DelegationRequest, outcome};
use forge_mission::service::MissionService;
use forge_mission::state::{STATUS_CANCELLED, STATUS_FAILED, is_terminal};
use forge_protocol::desktop::{ExecutionMode, PlanSource};

/// Apply the same project defaults and concurrency cap to both entry points.
pub(super) fn configure(
    forge: &Forge,
    settings: &UiSettings,
    params: &mut Value,
) -> Result<(), String> {
    let mode = params["confirmMode"]
        .as_str()
        .or(settings.mission_confirm_mode.as_deref())
        .unwrap_or("key")
        .to_owned();
    let autonomy = mission::pipeline::confirmation_autonomy(&mode)?;
    if !params["policy"].is_object() {
        params["policy"] = json!({});
    }
    params["policy"]["confirmMode"] = json!(mode);
    if params.get("autonomy").is_none() {
        params["autonomy"] = json!(autonomy);
    }
    if params["pipeline"]
        .as_str()
        .is_none_or(|s| s.trim().is_empty())
    {
        let workflow = forge
            .evolution()
            .workflow_policy_for_project(params["projectId"].as_str());
        params["pipeline"] = json!(workflow.pipeline);
    }
    mission::pipeline::resolve_pipeline(params["pipeline"].as_str())?;
    let requested = params["policy"]["maxAgents"]
        .as_u64()
        .or(settings.default_max_agents)
        .unwrap_or(3);
    let cap = forge
        .evolution()
        .max_concurrency_cap()
        .unwrap_or(16)
        .clamp(1, 16);
    params["policy"]["maxAgents"] = json!(requested.clamp(1, cap as u64));
    Ok(())
}

pub(super) fn validate(
    forge: &Arc<Forge>,
    mode: ExecutionMode,
    project: &str,
    thread: &str,
    source: Option<&PlanSource>,
    agent: Option<&forge_domain::AgentRevision>,
) -> Result<ExecutionMode, String> {
    if let Some(source) = source {
        if mode != ExecutionMode::Team {
            return Err("planSource requires team execution".into());
        }
        MissionService::new(forge).conversation_plan(project, thread, source)?;
    }
    if agent.is_some_and(|rev| !rev.collaboration.can_delegate) {
        if mode == ExecutionMode::Team {
            return Err("the selected agent cannot delegate".into());
        }
        return Ok(ExecutionMode::Single);
    }
    Ok(mode)
}

#[derive(Default)]
struct Dispatch {
    closed: bool,
    mission_id: Option<String>,
    error: Option<String>,
}

pub(super) struct Turn {
    forge: Arc<Forge>,
    fence: RunFence,
    request: DelegationRequest,
    // Serializes the short synchronous handoff with run teardown. Never held across await.
    dispatch: Mutex<Dispatch>,
}

impl Turn {
    pub(super) fn new(forge: Arc<Forge>, fence: RunFence, request: DelegationRequest) -> Self {
        Self {
            forge,
            fence,
            request,
            dispatch: Mutex::default(),
        }
    }

    pub(super) fn previous_result(&self) -> Result<Option<Value>, String> {
        if self.fence.run_id == self.request.thread {
            return Ok(None);
        }
        MissionService::new(&self.forge).last_delegation(&self.request)
    }

    fn start(&self, source: Option<&PlanSource>) -> Result<String, String> {
        let mut dispatch = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        if dispatch.closed || dispatch.mission_id.is_some() || is_cancelled(&self.fence.run_id) {
            return Err("turn already delegated or stopped".into());
        }
        let service = MissionService::new(&self.forge);
        let state = service
            .delegate(&self.fence, &self.request, source)
            .inspect_err(|e| {
                dispatch.error = Some(e.clone());
            })?;
        dispatch.mission_id = Some(state.id.clone());
        update_live(&self.fence.run_id, |live| {
            live.mission_id = Some(state.id.clone())
        });
        mission::runner::schedule(&self.forge, &state);
        Ok(state.id)
    }

    pub(super) async fn execute(
        &self,
        source: Option<&PlanSource>,
        mut heartbeat: impl FnMut() -> Result<(), String>,
    ) -> Result<Value, String> {
        let id = self.start(source)?;
        let svc = MissionService::new(&self.forge);
        let mut changes = ui_sync::subscribe();
        loop {
            let version = changes.borrow_and_update().mission;
            if is_cancelled(&self.fence.run_id) || self.dispatch.lock().unwrap().closed {
                return Err("turn stopped".into());
            }
            heartbeat()?;
            if let Some(state) = svc.terminal_state(&id)? {
                return Ok(outcome(&state));
            }
            // Trace frames and chat deltas do not require loading the Mission. The
            // timeout covers out-of-process updates and keeps the parent lease alive.
            let changed = changes.wait_for(|v| v.mission != version);
            let _ = tokio::time::timeout(Duration::from_secs(2), changed).await;
        }
    }

    pub(super) fn finish(&self, result: Result<RunStatus, String>) -> Result<RunStatus, String> {
        let (id, failure) = {
            let mut dispatch = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
            dispatch.closed = true;
            (dispatch.mission_id.clone(), dispatch.error.take())
        };
        let cancelled =
            is_cancelled(&self.fence.run_id) || matches!(result, Ok(RunStatus::Cancelled));
        if let Some(id) = id {
            let service = MissionService::new(&self.forge);
            let state = service.state(&id)?;
            if !is_terminal(&state.status) {
                stop(&service, &id)?;
                if !cancelled && result.is_ok() {
                    return Err("primary session ended before delegated work finished".into());
                }
            } else if state.status == STATUS_CANCELLED {
                return Ok(RunStatus::Cancelled);
            } else if state.status == STATUS_FAILED {
                return Err(result
                    .err()
                    .unwrap_or_else(|| "delegated execution failed".into()));
            }
        }
        if cancelled {
            return Ok(RunStatus::Cancelled);
        }
        failure.map_or(result, Err)
    }
}

pub(super) fn stop(svc: &MissionService, id: &str) -> Result<(), String> {
    if !is_terminal(&svc.state(id)?.status) {
        let cancel = mission::decide::Command::Cancel {
            reason: Some("conversation stopped".into()),
        };
        if let Err(err) = svc.execute(id, cancel, "user", None) {
            if !is_terminal(&svc.state(id)?.status) {
                return Err(err);
            }
        }
    }
    mission::approval::release_for_mission(id);
    Ok(())
}

#[async_trait]
impl PlanApprovalGate for Turn {
    async fn review(&self, plan: &Value, run_id: Option<&str>) -> PlanDecision {
        let mut preview = plan.clone();
        if self.request.mode == ExecutionMode::Auto {
            if let Ok(parsed) = serde_json::from_value::<ProposedPlan>(plan.clone()) {
                let service = MissionService::new(&self.forge);
                preview["delegates"] = json!(
                    service
                        .should_delegate(&self.fence.run_id, &self.request, &parsed)
                        .unwrap_or(false)
                );
            }
        }
        UiPlanGate {
            run_id: self.fence.run_id.clone(),
        }
        .review(&preview, run_id)
        .await
    }

    async fn after_approval(
        &self,
        plan: &ProposedPlan,
        revision: i64,
    ) -> Result<Option<Value>, String> {
        let service = MissionService::new(&self.forge);
        if self.request.mode != ExecutionMode::Auto
            || !service.should_delegate(&self.fence.run_id, &self.request, plan)?
        {
            return Ok(None);
        }
        let source = PlanSource {
            run_id: self.fence.run_id.clone(),
            revision,
        };
        // The already-running prompt loop renews the lease while this tool is pending.
        self.execute(Some(&source), || Ok(())).await.map(Some)
    }

    fn tools_closed(&self) -> bool {
        let dispatch = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        dispatch.closed
            || dispatch.mission_id.is_some()
            || dispatch.error.is_some()
            || is_cancelled(&self.fence.run_id)
    }
}
