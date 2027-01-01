//! Desktop adapter over the unified `forge-mission-runner` engine.
//!
//! Supplies desktop-specific hooks (`shared_runtime`, `ui-settings`, `MissionApprovalGate`,
//! workspace rules, and detached observation/evolution triggers)
//! while delegating all planning, scheduling, isolation, verification, and review execution to
//! `forge_mission_runner::MissionRunner`.

use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use forge_application::Forge;
use forge_mission::service::{MISSION_LEASE_TTL_MS, MissionService};
use forge_mission::state::{MissionState, TaskState};
use forge_mission_runner::{ExecutionProfile, IsolationMode, MissionRunner, RunnerHooks};
use forge_runtime::PiRuntime;
use forge_tools::{SandboxTier, SessionToolRouter, WritePolicy};
use serde_json::Value;

use super::approval::{self, MissionApprovalGate};
use crate::services::context::rendered_workspace_context;
use crate::services::profile::resolve_execution;
use crate::{shared_runtime, tokio_rt, tool_router};

struct DesktopRunnerHooks;


pub(crate) fn resolve_role_execution(
    forge: &Arc<Forge>,
    state: &MissionState,
    task: Option<&TaskState>,
) -> ExecutionProfile {
        let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
        let mut profile = resolve_execution(&settings, Some(&state.policy), None, None);
        let context_mode = settings.context_mode.unwrap_or(false);
        crate::services::profile::apply_evolved_model_preference(
            &forge.data_dir,
            Some(&state.policy),
            &mut profile,
        );
        let effective_role_id = task
            .and_then(|t| t.card.agent_id.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                state
                    .policy
                    .get("agent")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "auto")
                    .map(str::to_owned)
            });
        let role_rev = effective_role_id.and_then(|rid| {
            let def = forge.agents().get(&rid).ok()?;
            if def.status == forge_domain::AgentDefinitionStatus::Archived {
                return None;
            }
            forge
                .evolution()
                .agent_revision_for_project(def.id.as_str(), Some(state.project_id.as_str()))
                .ok()
        });
        let isolation = state
            .policy
            .get("isolation")
            .and_then(|v| v.as_str())
            .and_then(|s| IsolationMode::parse(s).ok())
            .unwrap_or(IsolationMode::Auto);
        let explicit_policy_model = state
            .policy
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
            .is_some();
        let env_config = forge.projects.project_for_workspace(&state.project_id).ok()
            .and_then(|p| forge_environment::load_config(Path::new(&p.root)).ok())
            .unwrap_or_default();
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
            let tier = if task.is_none_or(|t| t.risk == "high") {
                forge_intelligence::ModelTier::Strong
            } else {
                forge_intelligence::ModelTier::Fast
            };
            if let Some(c) = router.choose(tier) {
                chosen_model = forge_runtime::model_ref(&c.provider, &c.id);
            }
        }
        if let Some(rev) = &role_rev {
            if let (Some(provider), Some(model_id)) = (&rev.model_policy.provider, &rev.model_policy.model) {
                let provider = provider.trim();
                let model_id = model_id.trim();
                if !provider.is_empty() && !model_id.is_empty() && provider != "auto" && model_id != "auto" {
                    chosen_model = Some(forge_protocol::runtime::ModelRef {
                        provider: provider.to_string(),
                        id: model_id.to_string(),
                    });
                }
            }
        }
        let fallback_models = forge_mission_runner::runtime::discover_fallback_models(
            &forge.data_dir,
            chosen_model.as_ref(),
        );
        let skills = if let Some(task) = task {
            let mut requested: Vec<String> = [&state.policy["skills"], &task.card.contracts["skills"]]
                .into_iter()
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            if let Some(rev) = &role_rev {
                for skill in rev.skills.all() {
                    if !requested.contains(&skill) {
                        requested.push(skill);
                    }
                }
            }
            requested.truncate(8);
            crate::skills::load_registry_for_project(&forge.data_dir, Some(&state.project_id))
                .map(|reg| reg.task_skill_ids("implement", &requested))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let policy_tools = state.policy["agentTools"].as_array().map(|allowed| {
            let mut base = forge_tools::worker_tool_names(true, false);
            if context_mode {
                forge_tools::extend_context_tools(&mut base, false);
            }
            base
                .into_iter()
                .filter(|tool| allowed.iter().any(|v| v.as_str() == Some(tool.as_str())))
                .collect::<Vec<String>>()
        });
        let mut approval_policy = profile.approval_policy;
        let mut tools_override = policy_tools.clone();
        let mut extra_instructions = None;
        let mut report_only = false;
        let mut thinking_level = profile.thinking_level;
        if let Some(rev) = &role_rev {
            let mut combined = rev.instructions.clone();
            if let Some(resp) = rev.identity.role.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !combined.is_empty() {
                    combined.push_str("\n\n");
                }
                combined.push_str(&format!("Role responsibility: {resp}"));
            } else if !rev.identity.description.trim().is_empty() {
                combined.push_str(&format!("\n\n{}", rev.identity.description));
            }
            extra_instructions = Some(combined);
            report_only = task
                .and_then(|t| t.card.output_kind)
                .or(rev.output_kind)
                .map(|k| k.is_report())
                .unwrap_or(false);
            if let Some(tl) = rev.thinking_level.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                thinking_level = tl.to_string();
            }
            if rev.role_write == Some(forge_domain::RoleWriteMode::ReadOnly) {
                approval_policy = "readonly".into();
                let mut base = forge_tools::readonly_mission_tool_names();
                if context_mode {
                    forge_tools::extend_context_tools(&mut base, false);
                }
                let resolved = if rev.tools.is_empty() {
                    base.clone()
                } else {
                    let refs: Vec<&str> = base.iter().map(String::as_str).collect();
                    let resolved = forge_application::resolve_agent_tools(rev, &refs).tools;
                    base.iter().filter(|t| resolved.contains(t)).cloned().collect()
                };
                tools_override = Some(match &policy_tools {
                    Some(policy) => resolved.into_iter().filter(|t| policy.contains(t)).collect(),
                    None => resolved,
                });
            } else if !rev.tools.is_empty() {
                let mut base = forge_tools::worker_tool_names(true, false);
                if context_mode {
                    forge_tools::extend_context_tools(&mut base, true);
                }
                let refs: Vec<&str> = base.iter().map(String::as_str).collect();
                let allowed = forge_application::resolve_agent_tools(rev, &refs).tools;
                tools_override = Some(match &policy_tools {
                    Some(policy) => allowed.into_iter().filter(|t| policy.contains(t)).collect(),
                    None => allowed,
                });
            }
        }
        ExecutionProfile {
            model: chosen_model,
            fallback_models,
            thinking_level,
            approval_policy,
            sandbox_tier: SandboxTier::parse(&profile.sandbox_tier),
            isolation,
            extra_instructions,
            tools_override,
            skills,
            context_mode,
            report_only,
        }
    }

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
        task: Option<&TaskState>,
    ) -> ExecutionProfile {
        resolve_role_execution(forge, state, task)
    }

    fn workspace_context(&self, workspace: &Path, state: &MissionState) -> String {
        mission_workspace_context(workspace, state)
    }

    fn prompt_images(
        &self,
        forge: &Arc<Forge>,
        state: &MissionState,
    ) -> Result<Vec<forge_protocol::runtime::PromptImage>, String> {
        let Some(run_id) = state.policy["attachmentRunId"].as_str() else {
            return Ok(Vec::new());
        };
        let owner = forge
            .storage
            .mission_for_run(run_id)
            .map_err(|e| e.to_string())?;
        if owner.as_deref() != Some(state.id.as_str()) {
            return Err("attachments belong to another execution".into());
        }
        crate::attachments::load_prompt_images(&forge.data_dir, run_id)
    }

    fn write_policy(
        &self,
        service: &Arc<MissionService>,
        mission_id: &str,
        attempt_id: &str,
        profile: &ExecutionProfile,
    ) -> WritePolicy {
        match profile.approval_policy.as_str() {
            "readonly" => WritePolicy::Deny,
            "ask" => WritePolicy::Ask(Arc::new(MissionApprovalGate::new(
                Arc::downgrade(service),
                mission_id.to_string(),
                attempt_id.to_string(),
            ))),
            _ => WritePolicy::Allow,
        }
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
    forge_mission::set_schedule_hook(schedule);
}

/// An owner may have crashed just before startup, while its lease is still live.
pub fn ensure_recovered(forge: &Arc<Forge>) -> Result<(), String> {
    static WATCHED: Mutex<Weak<Forge>> = Mutex::new(Weak::new());
    let weak = Arc::downgrade(forge);
    {
        let mut watched = WATCHED.lock().unwrap();
        if watched.ptr_eq(&weak) {
            return Ok(());
        }
        *watched = weak.clone();
    }
    let rt = tokio_rt();
    rt.spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(MISSION_LEASE_TTL_MS as u64 / 3)).await;
            let Some(forge) = weak.upgrade() else {
                return;
            };
            if let Err(err) = DESKTOP_RUNNER.recover_on(tokio_rt().handle(), &forge, false) {
                eprintln!("mission recovery failed: {err}");
            }
        }
    });
    DESKTOP_RUNNER.recover_on(rt.handle(), forge, true)
}

/// Spawn Pi SDK workers/planners/reviewers for every ready item. Idempotent per id.
pub fn schedule(forge: &Arc<Forge>, state: &MissionState) {
    DESKTOP_RUNNER.schedule_on(tokio_rt().handle(), forge, state);
}

fn mission_workspace_context(workspace: &Path, state: &MissionState) -> String {
    // A pooled slot may contain different instructions on the next lease.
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
    rendered_workspace_context(
        workspace,
        &prompt_text,
        &relevant,
        &attachments,
        8000,
    )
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
    crate::evolution_auto::schedule_auto_draft(forge);
}
