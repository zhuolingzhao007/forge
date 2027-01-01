//! Role & org-slot resolution for Mission `ExecutionProfile`.
//!
//! Non-slot tasks preserve M1 role precedence (`card.agentId` → `policy.agent`).
//! Slot tasks (`card.slotId` matching `policy.org.slots[].slotId`) resolve the
//! slot's role at its pinned `agentRevision` and layer slot `overrides` and
//! `responsibility` on top of role defaults without letting `readOnly` roles
//! escalate write tools.

use std::sync::Arc;

use forge_application::Forge;
use forge_domain::agents::AgentRevision;
use forge_domain::RoleWriteMode;
use forge_mission::state::{MissionState, TaskState};
use forge_mission_runner::ExecutionProfile;
use forge_protocol::runtime::ModelRef;
use forge_tools::PluginTools;
use serde_json::Value;

/// Find the `policy.org.slots` snapshot entry matching `task.card.slot_id`.
pub(crate) fn find_slot<'a>(policy: &'a Value, task: Option<&TaskState>) -> Option<&'a Value> {
    let sid = task?
        .card
        .slot_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    policy
        .get("org")?
        .get("slots")?
        .as_array()?
        .iter()
        .find(|slot| slot.get("slotId").and_then(Value::as_str) == Some(sid))
}

/// Resolve the effective role revision and matched slot snapshot entry.
pub(crate) fn resolve_role_and_slot<'a>(
    forge: &Arc<Forge>,
    state: &'a MissionState,
    task: Option<&TaskState>,
) -> (Option<AgentRevision>, Option<&'a Value>) {
    let slot = find_slot(&state.policy, task);
    let agent_id = slot
        .and_then(|s| non_auto_str(s.get("agentId")))
        .or_else(|| card_agent_id(task))
        .or_else(|| non_auto_str(state.policy.get("agent")));
    let Some(agent_id) = agent_id else {
        return (None, slot);
    };
    let Ok(def) = forge.agents().get(&agent_id) else {
        return (None, slot);
    };
    if def.status == forge_domain::AgentDefinitionStatus::Archived {
        return (None, slot);
    }
    let pinned = slot
        .and_then(|s| s.get("agentRevision"))
        .and_then(Value::as_u64)
        .and_then(|rev| forge.agents().revision(def.id.as_str(), rev).ok());
    let rev = pinned.or_else(|| {
        forge
            .evolution()
            .agent_revision_for_project(def.id.as_str(), Some(state.project_id.as_str()))
            .ok()
    });
    (rev, slot)
}

/// Layer role defaults, slot `overrides`, and slot `responsibility` onto `profile`.
pub(crate) fn apply_role_profile(
    profile: &mut ExecutionProfile,
    rev: Option<&AgentRevision>,
    slot: Option<&Value>,
    task: Option<&TaskState>,
    policy_tools: Option<Vec<String>>,
    plugins: &Arc<PluginTools>,
) {
    profile.extra_instructions = None;
    profile.report_only = false;
    profile.tools_override = policy_tools.clone();
    let Some(rev) = rev else {
        return;
    };

    if let (Some(provider), Some(model_id)) = (&rev.model_policy.provider, &rev.model_policy.model)
    {
        let provider = provider.trim();
        let model_id = model_id.trim();
        if !provider.is_empty() && !model_id.is_empty() && provider != "auto" && model_id != "auto"
        {
            profile.model = Some(ModelRef {
                provider: provider.to_string(),
                id: model_id.to_string(),
            });
        }
    }
    // Slot model override wins over role model policy.
    if let Some(model) = slot_model(slot) {
        profile.model = Some(model);
    }

    let mut combined = rev.instructions.clone();
    if let Some(resp) = rev
        .identity
        .role
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !combined.is_empty() {
            combined.push_str("\n\n");
        }
        combined.push_str(&format!("Role responsibility: {resp}"));
    } else if !rev.identity.description.trim().is_empty() {
        combined.push_str(&format!("\n\n{}", rev.identity.description));
    }
    if let Some(resp) = slot
        .and_then(|s| s.get("responsibility"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !combined.is_empty() {
            combined.push_str("\n\n");
        }
        combined.push_str(&format!("[Slot responsibility]\n{resp}"));
    }
    profile.extra_instructions = Some(combined);
    profile.report_only = task
        .and_then(|t| t.card.output_kind)
        .or(rev.output_kind)
        .map(|k| k.is_report())
        .unwrap_or(false);

    if let Some(tl) = rev
        .thinking_level
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        profile.thinking_level = tl.to_string();
    }
    if let Some(tl) = slot
        .and_then(|s| s.get("overrides"))
        .and_then(|o| o.get("thinkingLevel"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        profile.thinking_level = tl.to_string();
    }

    let slot_tools = slot
        .and_then(|s| s.get("overrides"))
        .and_then(|o| o.get("tools"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|list| !list.is_empty());

    if rev.role_write == Some(RoleWriteMode::ReadOnly) {
        profile.approval_policy = "readonly".into();
        // Resolve strictly against the read-only universe so slot write tools can never leak in.
        let mut base = forge_tools::readonly_mission_tool_names();
        plugins.extend_tools(&mut base, false);
        let mut effective_rev = rev.clone();
        if let Some(list) = slot_tools {
            effective_rev.tools.required = list;
            effective_rev.tools.optional = Vec::new();
        }
        let resolved = if effective_rev.tools.is_empty() {
            base.clone()
        } else {
            let refs: Vec<&str> = base.iter().map(String::as_str).collect();
            let allowed = forge_application::resolve_agent_tools(&effective_rev, &refs).tools;
            base.iter()
                .filter(|t| allowed.contains(t))
                .cloned()
                .collect()
        };
        profile.tools_override = Some(match &policy_tools {
            Some(policy) => resolved
                .into_iter()
                .filter(|t| policy.contains(t))
                .collect(),
            None => resolved,
        });
    } else if let Some(list) = slot_tools {
        let mut effective_rev = rev.clone();
        effective_rev.tools.required = list;
        effective_rev.tools.optional = Vec::new();
        profile.tools_override = Some(resolve_worker_tools(&effective_rev, plugins, policy_tools));
    } else if !rev.tools.is_empty() {
        profile.tools_override = Some(resolve_worker_tools(rev, plugins, policy_tools));
    }
}

fn resolve_worker_tools(
    rev: &AgentRevision,
    plugins: &Arc<PluginTools>,
    policy_tools: Option<Vec<String>>,
) -> Vec<String> {
    let mut base = forge_tools::worker_tool_names(true, false);
    plugins.extend_tools(&mut base, true);
    let refs: Vec<&str> = base.iter().map(String::as_str).collect();
    let allowed = forge_application::resolve_agent_tools(rev, &refs).tools;
    match policy_tools {
        Some(policy) => allowed.into_iter().filter(|t| policy.contains(t)).collect(),
        None => allowed,
    }
}

fn slot_model(slot: Option<&Value>) -> Option<ModelRef> {
    let model = slot?.get("overrides")?.get("model")?;
    let provider = model.get("provider")?.as_str()?.trim();
    let id = model.get("id")?.as_str()?.trim();
    if provider.is_empty() || id.is_empty() {
        return None;
    }
    Some(ModelRef {
        provider: provider.to_string(),
        id: id.to_string(),
    })
}

fn card_agent_id(task: Option<&TaskState>) -> Option<String> {
    task.and_then(|t| t.card.agent_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .map(str::to_owned)
}

fn non_auto_str(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .map(str::to_owned)
}
