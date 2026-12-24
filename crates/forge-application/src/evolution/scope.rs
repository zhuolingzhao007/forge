//! Project scope policy for evolution targets and consumers.

use super::*;

pub const PROJECT_SCOPE_KIND: &str = "project";

/// Target kinds that support project-scoped activation with global fallback.
/// `tool` / `provider` / `runtime_component` / `team` / `playbook` / code bundles
/// stay global because their execution environment is process-global.
pub fn project_bindable(kind: EvolutionTargetKind) -> bool {
    matches!(
        kind,
        EvolutionTargetKind::Knowledge
            | EvolutionTargetKind::Skill
            | EvolutionTargetKind::Workflow
            | EvolutionTargetKind::ContextPolicy
            | EvolutionTargetKind::Agent
    )
}

pub fn project_bindable_str(raw: &str) -> bool {
    EvolutionTargetKind::parse(raw)
        .map(project_bindable)
        .unwrap_or(false)
}

/// Resolve the `(scope_kind, scope_id)` a promotion should write to.
pub fn resolve_scope_target(
    kind: EvolutionTargetKind,
    scope_mode: Option<&str>,
    project_id: Option<&str>,
) -> (String, String) {
    if !project_bindable(kind) || scope_mode == Some("global") {
        return (GLOBAL_SCOPE_KIND.to_string(), GLOBAL_SCOPE_ID.to_string());
    }
    match scope_mode {
        Some("project") | None => match project_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "global")
        {
            Some(pid) => (PROJECT_SCOPE_KIND.to_string(), pid.to_string()),
            None => (GLOBAL_SCOPE_KIND.to_string(), GLOBAL_SCOPE_ID.to_string()),
        },
        _ => (GLOBAL_SCOPE_KIND.to_string(), GLOBAL_SCOPE_ID.to_string()),
    }
}

/// Project a proposal belongs to for list filtering and default promotion scope.
/// Returns `None` for global/unassigned proposals.
pub fn proposal_project_id(
    proposal: &EvolutionProposal,
    opportunity_project_id: Option<&str>,
) -> Option<String> {
    let clean = |v: Option<&Value>| -> Option<Option<String>> {
        v.and_then(|x| x.as_str()).map(|s| {
            if s.trim().is_empty() || s.trim() == "global" {
                None
            } else {
                Some(s.trim().to_string())
            }
        })
    };
    // Explicit stored project_scope_id ("global" means intentionally global).
    if let Some(raw) = proposal
        .proposed_change
        .get("project_scope_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return if raw == "global" {
            None
        } else {
            Some(raw.to_string())
        };
    }
    if proposal.target_kind == EvolutionTargetKind::Knowledge {
        if let Some(scoped) = clean(
            proposal
                .proposed_change
                .get("scope")
                .and_then(|s| s.get("projectId")),
        ) {
            return scoped;
        }
    }
    if proposal
        .proposed_change
        .get("scope_preference")
        .and_then(|v| v.as_str())
        == Some("global")
    {
        return None;
    }
    clean(Some(&Value::String(
        opportunity_project_id.unwrap_or("").to_string(),
    )))
    .flatten()
}

impl EvolutionService {
    /// Agent revision for a project: project-scoped active pointer first, then
    /// the globally active agent revision. Never modifies the global agent def.
    pub fn agent_revision_for_project(
        &self,
        agent_id: &str,
        project_id: Option<&str>,
    ) -> Result<AgentRevision, ForgeError> {
        let registry = AgentRegistry::new(self.storage.clone());
        if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(Some(pointer)) = self.storage.get_active_revision(
                EvolutionTargetKind::Agent.as_str(),
                agent_id,
                PROJECT_SCOPE_KIND,
                pid,
            ) {
                if pointer.active_revision > 0 {
                    if let Ok(rev) = registry.revision(agent_id, pointer.active_revision) {
                        return Ok(rev);
                    }
                }
            }
        }
        registry.active_revision(agent_id)
    }
}
