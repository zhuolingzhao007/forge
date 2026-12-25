//! Desktop adapter over the unified `forge-mission-runner` engine.
//!
//! Supplies desktop-specific hooks (`shared_runtime`, `ui-settings`, `MissionApprovalGate`,
//! `MissionWriteGuard`, cached workspace context, and detached observation/evolution triggers)
//! while delegating all planning, scheduling, isolation, verification, and review execution to
//! `forge_mission_runner::MissionRunner`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use forge_application::Forge;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, TaskState};
use forge_mission_runner::{ExecutionProfile, IsolationMode, MissionRunner, RunnerHooks};
use forge_runtime::PiRuntime;
use forge_tools::{SandboxTier, SessionToolRouter, WriteGuard, WritePolicy};
use serde_json::Value;

use super::approval::{self, MissionApprovalGate, MissionWriteGuard};
use crate::services::context::rendered_workspace_context;
use crate::services::profile::resolve_execution;
use crate::{shared_runtime, tokio_rt, tool_router};

static ENABLED: AtomicBool = AtomicBool::new(false);

#[derive(Hash, PartialEq, Eq)]
struct ContextCacheKey {
    root: PathBuf,
    mission_id: String,
    plan_version: i64,
    message_count: usize,
}

static WORKSPACE_CONTEXT_CACHE: LazyLock<Mutex<HashMap<ContextCacheKey, Arc<String>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct DesktopRunnerHooks;

#[async_trait]
impl RunnerHooks for DesktopRunnerHooks {
    async fn runtime(&self, data_dir: &Path) -> Result<Arc<PiRuntime>, String> {
        shared_runtime(data_dir).await
    }

    fn tool_router(&self) -> Arc<SessionToolRouter> {
        tool_router().clone()
    }

    fn resolve_execution(
        &self,
        forge: &Arc<Forge>,
        state: &MissionState,
        _task: Option<&TaskState>,
    ) -> ExecutionProfile {
        let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
        let mut profile = resolve_execution(&settings, Some(&state.policy), None, None);
        crate::services::profile::apply_evolved_model_preference(
            &forge.data_dir,
            Some(&state.policy),
            &mut profile,
        );
        let isolation = state
            .policy
            .get("isolation")
            .and_then(|v| v.as_str())
            .and_then(|s| IsolationMode::parse(s).ok())
            .unwrap_or(IsolationMode::Slot);
        let explicit_policy_model = state
            .policy
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
            .is_some();
        let workspace = PathBuf::from(
            forge
                .storage
                .list_projects()
                .ok()
                .and_then(|list| list.into_iter().find(|p| p.id.as_str() == state.project_id))
                .map(|p| p.root)
                .unwrap_or_default(),
        );
        let env_config = forge_environment::load_config(&workspace).unwrap_or_default();
        let has_tiered_models = !env_config.models.is_empty();
        let mut chosen_model = profile.model;
        if !explicit_policy_model && has_tiered_models {
            let mut router = forge_intelligence::ModelRouter::load(&forge.data_dir.join("model-stats.json"));
            router.candidates = env_config
                .models
                .iter()
                .filter_map(|m| {
                    Some(forge_intelligence::ModelCandidate {
                        tier: forge_intelligence::ModelTier::parse(&m.tier)?,
                        provider: m.provider.clone(),
                        id: m.model.clone(),
                    })
                })
                .collect();
            let tier = if _task.map(|t| t.risk.as_str()) == Some("high") {
                forge_intelligence::ModelTier::Strong
            } else if _task.is_none() {
                forge_intelligence::ModelTier::Strong
            } else {
                forge_intelligence::ModelTier::Fast
            };
            if let Some(c) = router.choose(tier) {
                chosen_model = forge_runtime::model_ref(&c.provider, &c.id);
            }
        }
        let fallback_models = forge_mission_runner::runtime::discover_fallback_models(
            &forge.data_dir,
            chosen_model.as_ref(),
        );
        let skills = if _task.is_some() {
            crate::skills::load_registry(&forge.data_dir)
                .map(|reg| reg.task_skill_ids("implement", &[]))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        ExecutionProfile {
            model: chosen_model,
            fallback_models,
            thinking_level: profile.thinking_level,
            approval_policy: profile.approval_policy,
            sandbox_tier: SandboxTier::parse(&profile.sandbox_tier),
            isolation,
            extra_instructions: None,
            tools_override: None,
            skills,
        }
    }

    fn workspace_context(&self, workspace: &Path, state: &MissionState) -> String {
        cached_workspace_context(workspace, state).to_string()
    }

    fn write_policy(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        attempt_id: &str,
        profile: &ExecutionProfile,
    ) -> WritePolicy {
        match profile.approval_policy.as_str() {
            "readonly" => WritePolicy::Deny,
            "ask" => WritePolicy::Ask(Arc::new(MissionApprovalGate::new(
                forge.clone(),
                mission_id.to_string(),
                attempt_id.to_string(),
            ))),
            _ => WritePolicy::Allow,
        }
    }

    fn write_guard(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        attempt_id: &str,
    ) -> Option<Arc<dyn WriteGuard>> {
        Some(Arc::new(MissionWriteGuard::new(
            forge.clone(),
            mission_id.to_string(),
            attempt_id.to_string(),
        )))
    }

    fn on_release_mission(&self, mission_id: &str) {
        approval::release_for_mission(mission_id);
    }

    fn on_release_attempt(&self, mission_id: &str, attempt_id: &str) {
        approval::release_for_attempt(mission_id, attempt_id);
    }

    fn on_attempt_finished(&self, forge: &Arc<Forge>, mission_id: &str, attempt_id: &str) {
        observe_terminal_attempt(forge, mission_id, attempt_id);
    }
}

static DESKTOP_RUNNER: LazyLock<MissionRunner> =
    LazyLock::new(|| MissionRunner::new(Arc::new(DesktopRunnerHooks)));

pub(crate) fn active_worker_count(mission_id: &str) -> usize {
    forge_mission_runner::active_worker_count(mission_id)
}

/// Enable automatic Pi worker spawning (called once when the desktop app boots).
pub fn enable() {
    ENABLED.store(true, Ordering::SeqCst);
    forge_mission::set_schedule_hook(|forge, state| schedule(forge, state));
}

/// Runs kernel recovery once and re-schedules queued attempts of running missions.
pub fn ensure_recovered(forge: &Arc<Forge>) -> Result<(), String> {
    forge_mission::service::ensure_recovered(forge)?;
    for state in forge_mission::service::running_states(forge)? {
        auto_schedule(forge, &state);
    }
    Ok(())
}

/// Auto-schedule queued attempts only when the app has enabled the runner.
pub fn auto_schedule(forge: &Arc<Forge>, state: &MissionState) {
    if ENABLED.load(Ordering::SeqCst) {
        schedule(forge, state);
    }
}

/// Spawn Pi SDK workers/planners/reviewers for every ready item. Idempotent per id.
pub fn schedule(forge: &Arc<Forge>, state: &MissionState) {
    DESKTOP_RUNNER.schedule_on(tokio_rt().handle(), forge, state);
}

fn cached_workspace_context(workspace: &Path, state: &MissionState) -> Arc<String> {
    let canonical = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let key = ContextCacheKey {
        root: canonical.clone(),
        mission_id: state.id.clone(),
        plan_version: state.plan_version,
        message_count: state.messages.len(),
    };
    if let Ok(map) = WORKSPACE_CONTEXT_CACHE.lock() {
        if let Some(hit) = map.get(&key) {
            return hit.clone();
        }
    }
    let mut relevant: Vec<String> = Vec::new();
    for t in state
        .tasks
        .iter()
        .filter(|t| !matches!(t.status.as_str(), "stale" | "superseded"))
    {
        relevant.extend(t.card.write_scope.iter().cloned());
        relevant.extend(t.card.read_scope.iter().cloned());
    }
    let mut prompt_text = state.objective.clone();
    for m in &state.messages {
        prompt_text.push('\n');
        prompt_text.push_str(&m.text);
    }
    let attachments: Vec<Value> = state
        .policy
        .get("attachments")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let rendered = Arc::new(rendered_workspace_context(
        &canonical,
        &prompt_text,
        &relevant,
        &attachments,
        8000,
    ));
    if let Ok(mut map) = WORKSPACE_CONTEXT_CACHE.lock() {
        if map.len() >= 32 {
            map.clear();
        }
        map.insert(key, rendered.clone());
    }
    rendered
}

/// Collect deterministic observations for a finished attempt (idempotent per attempt id)
/// and trigger coalesced background proposal drafting.
fn observe_terminal_attempt(forge: &Arc<Forge>, mission_id: &str, attempt_id: &str) {
    let svc = MissionService::new(forge);
    let Ok(st) = svc.state(mission_id) else {
        return;
    };
    let Some(attempt) = st.attempts.iter().find(|a| {
        a.id == attempt_id && !matches!(a.status.as_str(), "queued" | "running" | "submitted")
    }) else {
        return;
    };
    let attempt_number = st
        .attempts
        .iter()
        .filter(|a| a.task_id == attempt.task_id)
        .position(|a| a.id == attempt_id)
        .map(|i| (i + 1) as i64)
        .unwrap_or(1);
    let mut tool_events: Vec<(String, String)> = Vec::new();
    if let Ok(rows) = forge.storage.mission_trace_list(mission_id, 0, 20_000) {
        for row in rows {
            if row.get("attemptId").and_then(|v| v.as_str()) != Some(attempt_id) {
                continue;
            }
            if let Some(tool) = row
                .get("tool")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                tool_events.push((
                    tool.to_string(),
                    row.get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                ));
            }
        }
    }
    let input = forge_application::MissionAttemptObservationInput {
        mission_id: st.id.clone(),
        project_id: st.project_id.clone(),
        task_id: attempt.task_id.clone().unwrap_or_default(),
        attempt_id: attempt.id.clone(),
        attempt_number,
        status: attempt.status.clone(),
        reason: attempt.reason.clone(),
        summary: attempt.summary.clone(),
        changed_files_count: attempt.changed_files.len(),
        tokens: attempt.tokens,
        cost_usd: attempt.cost,
        started_at: attempt.started_at,
        ended_at: attempt.ended_at,
        verification_passed: attempt.verification.as_ref().map(|v| v.passed),
        verification_summary: attempt.verification.as_ref().map(|v| v.summary.clone()),
        model: attempt.model.clone(),
        profile: attempt.profile.clone(),
        tool_events,
    };
    if let Err(err) = forge.observations().collect_mission_attempt(&input) {
        eprintln!("[mission-observe] collect failed for {attempt_id}: {err}");
        return;
    }
    if let Err(err) = forge.evolution().aggregate_opportunities() {
        eprintln!("[mission-observe] aggregate failed: {err}");
    }
    crate::evolution_auto::schedule_auto_draft();
}
