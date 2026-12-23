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
    Some(ModelRef { provider: provider.to_string(), id: id.to_string() })
}

/// Resolves the model for a task: mission policy override first, then UI settings.
pub(crate) fn resolve_model(forge: &Forge, policy: Option<&Value>) -> Option<ModelRef> {
    if let Some(raw) = policy.and_then(|p| p.get("model")).and_then(|v| v.as_str()) {
        if let Some(model) = parse_model_ref(raw) {
            return Some(model);
        }
    }
    let settings = crate::ui_settings::load_ui_settings(&forge.data_dir);
    settings.model.as_deref().and_then(parse_model_ref)
}

/// Resolves the thinking level: mission policy override first, then default.
pub(crate) fn resolve_thinking(policy: Option<&Value>, default: &str) -> String {
    policy
        .and_then(|p| p.get("thinkingLevel"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
        .to_string()
}
