use super::*;

// ---------------------------------------------------------------------------
// UI settings (remembered model, project, approval policy, theme)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub(crate) struct UiSettings {
    pub(crate) model: Option<String>,
    pub(crate) project_id: Option<String>,
    pub(crate) approval_policy: Option<String>,
    pub(crate) theme: Option<String>,
    pub(crate) team_max_agents: Option<u8>,
    pub(crate) team_verify_level: Option<String>,
}

pub(crate) fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ui-settings.json")
}

pub(crate) fn valid_verify_level(v: &str) -> bool {
    matches!(v, "none" | "L1" | "L2" | "L3" | "L4" | "L5")
}

pub(crate) fn load_ui_settings(data_dir: &Path) -> UiSettings {
    let Ok(text) = std::fs::read_to_string(settings_path(data_dir)) else {
        return UiSettings::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return UiSettings::default();
    };
    let s = |key: &str| v.get(key).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(str::to_string);
    let team_max_agents = v
        .get("teamMaxAgents")
        .and_then(|x| x.as_u64())
        .filter(|n| (1..=8).contains(n))
        .map(|n| n as u8);
    let team_verify_level = s("teamVerifyLevel").filter(|v| valid_verify_level(v));
    UiSettings {
        model: s("model"),
        project_id: s("projectId"),
        approval_policy: s("approvalPolicy"),
        theme: s("theme"),
        team_max_agents,
        team_verify_level,
    }
}

pub(crate) fn save_ui_settings(data_dir: &Path, settings: &UiSettings) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let mut obj = serde_json::Map::new();
    if let Some(model) = &settings.model {
        obj.insert("model".into(), Value::String(model.clone()));
    }
    if let Some(pid) = &settings.project_id {
        obj.insert("projectId".into(), Value::String(pid.clone()));
    }
    if let Some(policy) = &settings.approval_policy {
        obj.insert("approvalPolicy".into(), Value::String(policy.clone()));
    }
    if let Some(theme) = &settings.theme {
        obj.insert("theme".into(), Value::String(theme.clone()));
    }
    if let Some(agents) = settings.team_max_agents {
        obj.insert("teamMaxAgents".into(), json!(agents));
    }
    if let Some(level) = &settings.team_verify_level {
        obj.insert("teamVerifyLevel".into(), Value::String(level.clone()));
    }
    std::fs::write(settings_path(data_dir), Value::Object(obj).to_string()).map_err(|e| e.to_string())
}

pub(crate) fn settings_json(settings: &UiSettings) -> Value {
    json!({
        "model": settings.model.clone().unwrap_or_else(|| "auto".into()),
        "projectId": settings.project_id,
        "approvalPolicy": settings.approval_policy.clone().unwrap_or_else(|| "allow".into()),
        "theme": settings.theme,
        "teamMaxAgents": settings.team_max_agents.unwrap_or(2),
        "teamVerifyLevel": settings.team_verify_level.clone().filter(|v| valid_verify_level(v)).unwrap_or_else(|| "none".into()),
    })
}

// ---------------------------------------------------------------------------
// Model catalogue (cached on ~/.pi/agent/models.json mtime)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct ModelInfo {
    pub(crate) provider: String,
    pub(crate) id: String,
    pub(crate) name: String,
}

#[derive(Clone)]
pub(crate) struct ProviderInfo {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) base_url: String,
    pub(crate) configured: bool,
    pub(crate) model_count: usize,
}

pub(crate) fn pi_agent_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join(".pi/agent")
}

pub(crate) fn models_cache() -> &'static Mutex<Option<(u128, Vec<ModelInfo>, Vec<ProviderInfo>)>> {
    static CACHE: OnceLock<Mutex<Option<(u128, Vec<ModelInfo>, Vec<ProviderInfo>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub(crate) fn file_stamp(path: &Path) -> u128 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

pub(crate) fn load_models() -> (Vec<ModelInfo>, Vec<ProviderInfo>) {
    let dir = pi_agent_dir();
    let models_path = dir.join("models.json");
    let auth_path = dir.join("auth.json");
    let stamp = file_stamp(&models_path) ^ file_stamp(&auth_path).rotate_left(17);
    if let Ok(guard) = models_cache().lock() {
        if let Some((cached_stamp, models, providers)) = guard.as_ref() {
            if *cached_stamp == stamp {
                return (models.clone(), providers.clone());
            }
        }
    }
    let mut models = Vec::new();
    let mut providers = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&models_path) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let auth = std::fs::read_to_string(&auth_path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            if let Some(map) = value.get("providers").and_then(|p| p.as_object()) {
                for (provider, cfg) in map {
                    let provider_name = cfg.get("name").and_then(|v| v.as_str()).unwrap_or(provider).to_string();
                    let base_url = cfg.get("baseUrl").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let key_ok = match cfg.get("apiKey") {
                        Some(Value::String(s)) if !s.is_empty() => match s.strip_prefix('$') {
                            Some(var) => std::env::var(var).is_ok(),
                            None => true,
                        },
                        Some(Value::Object(m)) => m.values().any(|v| v.as_str().map(|s| !s.is_empty()).unwrap_or(false)),
                        _ => false,
                    };
                    let configured = key_ok || auth.contains_key(provider);
                    let mut count = 0usize;
                    if let Some(list) = cfg.get("models").and_then(|m| m.as_array()) {
                        for model in list {
                            let Some(id) = model.get("id").and_then(|v| v.as_str()) else { continue };
                            let name = model.get("name").and_then(|v| v.as_str()).unwrap_or(id).to_string();
                            models.push(ModelInfo { provider: provider.clone(), id: id.to_string(), name });
                            count += 1;
                        }
                    }
                    providers.push(ProviderInfo { id: provider.clone(), name: provider_name, base_url, configured, model_count: count });
                }
            }
        }
    }
    providers.sort_by(|a, b| b.model_count.cmp(&a.model_count).then_with(|| a.id.cmp(&b.id)));
    if let Ok(mut guard) = models_cache().lock() {
        *guard = Some((stamp, models.clone(), providers.clone()));
    }
    (models, providers)
}

pub(crate) fn models_json(models: &[ModelInfo]) -> Vec<Value> {
    models
        .iter()
        .map(|m| json!({"provider": m.provider, "id": m.id, "name": m.name}))
        .collect()
}

pub(crate) fn providers_json(providers: &[ProviderInfo]) -> Vec<Value> {
    providers
        .iter()
        .map(|p| json!({
            "id": p.id, "name": p.name, "baseUrl": p.base_url,
            "configured": p.configured, "modelCount": p.model_count,
        }))
        .collect()
}
