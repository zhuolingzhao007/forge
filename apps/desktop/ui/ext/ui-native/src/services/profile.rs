use forge_application::Forge;
use forge_protocol::runtime::ModelRef;
use serde_json::Value;

/// Parses the frontend/UI settings model string (`provider::id`).
pub(crate) fn parse_model_ref(raw: &str) -> Option<ModelRef> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (provider, id) = raw.split_once("::")?;
    if provider.is_empty() || id.is_empty() {
        return None;
    }
    Some(ModelRef {
        provider: provider.to_string(),
        id: id.to_string(),
    })
}

/// Resolves the model for a task: mission policy override first, then UI settings.
#[allow(dead_code)]
pub(crate) fn resolve_model(forge: &Forge, policy: Option<&Value>) -> Option<ModelRef> {
    if let Some(raw) = policy.and_then(|p| p.get("model")).and_then(|v| v.as_str()) {
        if let Some(model) = parse_model_ref(raw) {
            return Some(model);
        }
    }
    if let Some(preferred) = forge.evolution().preferred_default_model() {
        if let Some(allowed) = configured_model_ref(&forge.data_dir, &preferred) {
            return Some(allowed);
        }
    }
    let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
    settings.model.as_deref().and_then(parse_model_ref)
}

/// Verify a promoted model preference refers to an already-configured model.
pub(crate) fn configured_model_ref(data_dir: &std::path::Path, raw: &str) -> Option<ModelRef> {
    let parsed = parse_model_ref(raw)?;
    let (models, _) = crate::ui_settings::load_models(data_dir);
    if models
        .iter()
        .any(|m| m.provider == parsed.provider && m.id == parsed.id)
    {
        Some(parsed)
    } else {
        None
    }
}

/// Apply promoted `provider` preferred model only when the policy did not explicitly set a model.
pub(crate) fn apply_evolved_model_preference(
    data_dir: &std::path::Path,
    policy: Option<&Value>,
    profile: &mut ExecutionProfile,
) {
    let explicit_policy_model = policy
        .and_then(|p| p.get("model"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .is_some();
    if explicit_policy_model {
        return;
    }
    if let Ok(storage) = forge_store::Storage::open(data_dir) {
        let evo = forge_application::EvolutionService::new(std::sync::Arc::new(storage), data_dir);
        if let Some(raw) = evo.preferred_default_model() {
            if let Some(m) = configured_model_ref(data_dir, &raw) {
                profile.model = Some(m);
            }
        }
    }
}

/// Resolves the thinking level: mission policy override first, then default.
#[allow(dead_code)]
pub(crate) fn resolve_thinking(policy: Option<&Value>, default: &str) -> String {
    policy
        .and_then(|p| p.get("thinkingLevel"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
        .to_string()
}

/// Fully resolved execution profile for one agent session (chat, planner or worker).
#[derive(Debug, Clone)]
pub(crate) struct ExecutionProfile {
    pub model: Option<ModelRef>,
    pub thinking_level: String,
    pub approval_policy: String,
    pub sandbox_tier: String,
}

fn resolve_model_with_settings(
    settings: &crate::ui_settings::UiSettings,
    policy: Option<&Value>,
) -> Option<ModelRef> {
    if let Some(raw) = policy.and_then(|p| p.get("model")).and_then(|v| v.as_str()) {
        if let Some(model) = parse_model_ref(raw) {
            return Some(model);
        }
    }
    settings.model.as_deref().and_then(parse_model_ref)
}

/// Resolves the thinking level from an explicit override, mission policy, or UI settings.
pub(crate) fn resolve_thinking_with(
    settings: &crate::ui_settings::UiSettings,
    policy: Option<&Value>,
    explicit: Option<&str>,
) -> String {
    let candidate = explicit
        .filter(|v| crate::ui_settings::valid_thinking_level(v))
        .map(str::to_string)
        .or_else(|| {
            policy
                .and_then(|p| p.get("thinkingLevel"))
                .and_then(|v| v.as_str())
                .filter(|v| crate::ui_settings::valid_thinking_level(v))
                .map(str::to_string)
        })
        .or_else(|| {
            settings
                .thinking_level
                .clone()
                .filter(|v| crate::ui_settings::valid_thinking_level(v))
        });
    candidate.unwrap_or_else(|| "medium".to_string())
}

/// Resolves the sandbox tier from UI settings (validated, default workspace).
pub(crate) fn resolve_sandbox_tier(settings: &crate::ui_settings::UiSettings) -> String {
    settings
        .sandbox_tier
        .clone()
        .filter(|v| crate::ui_settings::valid_sandbox_tier(v))
        .unwrap_or_else(|| "workspace".into())
}

/// Resolves approval policy: mission policy / explicit override first, default allow.
pub(crate) fn resolve_approval_policy(policy: Option<&Value>, explicit: Option<&str>) -> String {
    let candidate = explicit
        .filter(|v| crate::ui_settings::valid_approval_policy(v))
        .map(str::to_string)
        .or_else(|| {
            policy
                .and_then(|p| p.get("approvalPolicy"))
                .and_then(|v| v.as_str())
                .filter(|v| crate::ui_settings::valid_approval_policy(v))
                .map(str::to_string)
        });
    candidate.unwrap_or_else(|| "allow".to_string())
}

/// Resolves the complete execution profile (model/thinking/approval/sandbox).
pub(crate) fn resolve_execution(
    settings: &crate::ui_settings::UiSettings,
    policy: Option<&Value>,
    explicit_thinking: Option<&str>,
    explicit_approval: Option<&str>,
) -> ExecutionProfile {
    ExecutionProfile {
        model: resolve_model_with_settings(settings, policy),
        thinking_level: resolve_thinking_with(settings, policy, explicit_thinking),
        approval_policy: resolve_approval_policy(policy, explicit_approval),
        sandbox_tier: resolve_sandbox_tier(settings),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_settings::UiSettings;

    #[test]
    fn resolves_policy_over_settings_and_validates_overrides() {
        let settings = UiSettings {
            model: Some("default-provider::default-model".into()),
            thinking_level: Some("low".into()),
            sandbox_tier: Some("strict".into()),
            ..UiSettings::default()
        };
        let policy = serde_json::json!({
            "model": "policy-provider::policy-model",
            "thinkingLevel": "high",
            "approvalPolicy": "ask"
        });
        let p = resolve_execution(&settings, Some(&policy), Some("xhigh"), None);
        assert_eq!(p.model.as_ref().unwrap().provider, "policy-provider");
        assert_eq!(p.model.as_ref().unwrap().id, "policy-model");
        assert_eq!(p.thinking_level, "xhigh");
        assert_eq!(p.approval_policy, "ask");
        assert_eq!(p.sandbox_tier, "strict");

        // Invalid explicit overrides fall back to policy/settings.
        let fallback = resolve_execution(&settings, Some(&policy), Some("bogus"), Some("bogus"));
        assert_eq!(fallback.thinking_level, "high");
        assert_eq!(fallback.approval_policy, "ask");

        let no_policy = resolve_execution(&settings, None, None, None);
        assert_eq!(
            no_policy.model.as_ref().unwrap().provider,
            "default-provider"
        );
        assert_eq!(no_policy.thinking_level, "low");
        assert_eq!(no_policy.approval_policy, "allow");
    }
}
