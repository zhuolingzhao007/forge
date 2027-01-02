use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
// ---------------------------------------------------------------------------
// UI settings (remembered model, project, theme, context mode, thinking level)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub(crate) struct UiSettings {
    pub(crate) model: Option<String>,
    pub(crate) project_id: Option<String>,
    pub(crate) scope: Option<String>,
    pub(crate) theme: Option<String>,
    pub(crate) code_theme: Option<String>,
    pub(crate) language: Option<String>,
    pub(crate) show_shortcut_hints: Option<bool>,
    pub(crate) thinking_level: Option<String>,
    pub(crate) sandbox_tier: Option<String>,
    pub(crate) onboarding_done: Option<bool>,
    pub(crate) mission_confirm_mode: Option<String>,
    pub(crate) default_approval_policy: Option<String>,
    pub(crate) default_max_agents: Option<u64>,
    pub(crate) auto_evolve: Option<bool>,
}

pub(crate) fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ui-settings.json")
}

/// Serializes ui-settings.json load-modify-write operations across routes.
pub(crate) fn ui_settings_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn valid_approval_policy(v: &str) -> bool {
    matches!(v, "allow" | "ask" | "readonly")
}
pub(crate) fn valid_thinking_level(v: &str) -> bool {
    matches!(v, "off" | "minimal" | "low" | "medium" | "high" | "xhigh")
}
pub(crate) fn valid_language(v: &str) -> bool {
    matches!(v, "zh" | "en")
}
pub(crate) fn valid_sandbox_tier(v: &str) -> bool {
    matches!(v, "off" | "workspace" | "strict")
}
/// Code theme ids are lowercase slugs (`default`, `github`, `tokyo-night`, ...).
pub(crate) fn valid_code_theme(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 32
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(crate) fn load_ui_settings(data_dir: &Path) -> UiSettings {
    let Ok(text) = std::fs::read_to_string(settings_path(data_dir)) else {
        return UiSettings::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return UiSettings::default();
    };
    let s = |key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .filter(|x| !x.is_empty())
            .map(str::to_string)
    };
    let show_shortcut_hints = v.get("showShortcutHints").and_then(|x| x.as_bool());
    let thinking_level = s("thinkingLevel").filter(|v| valid_thinking_level(v));
    let sandbox_tier = s("sandboxTier").filter(|v| valid_sandbox_tier(v));
    let onboarding_done = v.get("onboardingDone").and_then(|x| x.as_bool());
    let mission_confirm_mode =
        s("missionConfirmMode").filter(|m| matches!(m.as_str(), "auto" | "key" | "strict"));
    let theme = s("theme").filter(|t| matches!(t.as_str(), "light" | "dark" | "system"));
    let scope = crate::ui_settings_scope::scope_from_json(&v);
    let code_theme = s("codeTheme").filter(|t| valid_code_theme(t));
    let language = s("language").filter(|v| valid_language(v));
    let default_approval_policy = s("defaultApprovalPolicy").filter(|p| valid_approval_policy(p));
    let default_max_agents = v
        .get("defaultMaxAgents")
        .and_then(|x| x.as_u64())
        .filter(|n| (1..=16).contains(n));
    let auto_evolve = v.get("autoEvolve").and_then(|x| x.as_bool());
    UiSettings {
        model: s("model"),
        project_id: s("projectId"),
        scope,
        theme,
        code_theme,
        language,
        show_shortcut_hints,
        thinking_level,
        sandbox_tier,
        onboarding_done,
        mission_confirm_mode,
        default_approval_policy,
        default_max_agents,
        auto_evolve,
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
    crate::ui_settings_scope::write_scope(&mut obj, settings.scope.as_deref());
    if let Some(theme) = &settings.theme {
        obj.insert("theme".into(), Value::String(theme.clone()));
    }
    if let Some(code_theme) = settings
        .code_theme
        .as_deref()
        .filter(|t| valid_code_theme(t))
    {
        obj.insert("codeTheme".into(), Value::String(code_theme.to_string()));
    }
    if let Some(language) = settings.language.as_deref().filter(|v| valid_language(v)) {
        obj.insert("language".into(), Value::String(language.to_string()));
    }
    if let Some(show_shortcut_hints) = settings.show_shortcut_hints {
        obj.insert("showShortcutHints".into(), json!(show_shortcut_hints));
    }
    if let Some(level) = &settings.thinking_level {
        obj.insert("thinkingLevel".into(), Value::String(level.clone()));
    }
    if let Some(tier) = &settings.sandbox_tier {
        obj.insert("sandboxTier".into(), Value::String(tier.clone()));
    }
    if let Some(done) = settings.onboarding_done {
        obj.insert("onboardingDone".into(), json!(done));
    }
    if let Some(mode) = &settings.mission_confirm_mode {
        obj.insert("missionConfirmMode".into(), Value::String(mode.clone()));
    }
    if let Some(policy) = settings
        .default_approval_policy
        .as_deref()
        .filter(|p| valid_approval_policy(p))
    {
        obj.insert(
            "defaultApprovalPolicy".into(),
            Value::String(policy.to_string()),
        );
    }
    if let Some(max_agents) = settings.default_max_agents.filter(|n| (1..=16).contains(n)) {
        obj.insert("defaultMaxAgents".into(), json!(max_agents));
    }
    if let Some(auto) = settings.auto_evolve {
        obj.insert("autoEvolve".into(), json!(auto));
    }
    let path = settings_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, Value::Object(obj).to_string()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

pub(crate) fn settings_json(settings: &UiSettings, context_mode_enabled: bool) -> Value {
    json!({
        "model": settings.model.clone().unwrap_or_else(|| "auto".into()),
        "projectId": settings.project_id,
        "scope": crate::ui_settings_scope::scope_json(settings.scope.as_deref()),
        "theme": settings.theme.clone().filter(|t| matches!(t.as_str(), "light" | "dark" | "system")),
        "codeTheme": settings.code_theme.clone().filter(|t| valid_code_theme(t)).unwrap_or_else(|| "default".into()),
        "language": settings.language.clone().filter(|v| valid_language(v)).unwrap_or_else(|| "zh".into()),
        "contextMode": context_mode_enabled,
        "showShortcutHints": settings.show_shortcut_hints.unwrap_or(false),
        "thinkingLevel": settings.thinking_level.clone().filter(|v| valid_thinking_level(v)).unwrap_or_else(|| "medium".into()),
        "sandboxTier": settings.sandbox_tier.clone().filter(|v| valid_sandbox_tier(v)).unwrap_or_else(|| "workspace".into()),
        "defaultApprovalPolicy": settings.default_approval_policy.clone().filter(|p| valid_approval_policy(p)).unwrap_or_else(|| "allow".into()),
        "defaultMaxAgents": settings.default_max_agents.filter(|n| (1..=16).contains(n)).unwrap_or(3),
        "onboardingDone": settings.onboarding_done.unwrap_or(false),
        "missionConfirmMode": settings.mission_confirm_mode.clone().filter(|m| matches!(m.as_str(), "auto" | "key" | "strict")).unwrap_or_else(|| "auto".into()),
        "autoEvolve": settings.auto_evolve.unwrap_or(true),
    })
}

// ---------------------------------------------------------------------------
// Per-conversation approval policy (stored by thread id, not globally)
// ---------------------------------------------------------------------------

fn thread_policy_path(data_dir: &Path, thread_id: &str) -> Result<PathBuf, String> {
    if !crate::tasks::is_safe_id(thread_id) {
        return Err("invalid threadId".into());
    }
    Ok(data_dir.join("policies").join(format!("{thread_id}.json")))
}

pub(crate) fn load_thread_policy(data_dir: &Path, thread_id: &str) -> String {
    let Ok(path) = thread_policy_path(data_dir, thread_id) else {
        return "allow".into();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return "allow".into();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return "allow".into();
    };
    value
        .get("approvalPolicy")
        .and_then(|v| v.as_str())
        .filter(|v| valid_approval_policy(v))
        .unwrap_or("allow")
        .to_string()
}

pub(crate) fn save_thread_policy(
    data_dir: &Path,
    thread_id: &str,
    policy: &str,
) -> Result<(), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if !valid_approval_policy(policy) {
        return Err(format!("无效的审批策略: {policy}"));
    }
    let path = thread_policy_path(data_dir, thread_id)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_file_name(format!(
        "{thread_id}.{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, json!({"approvalPolicy": policy}).to_string())
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

pub(crate) fn has_thread_policy(data_dir: &Path, thread_id: &str) -> bool {
    thread_policy_path(data_dir, thread_id)
        .map(|p| p.is_file())
        .unwrap_or(false)
}

/// Approval policy for a run without an explicit request policy: the thread's
/// saved policy when it has one, otherwise the global default from ui-settings.
pub(crate) fn default_or_thread_policy(data_dir: &Path, thread_id: &str) -> String {
    if has_thread_policy(data_dir, thread_id) {
        return load_thread_policy(data_dir, thread_id);
    }
    load_ui_settings(data_dir)
        .default_approval_policy
        .filter(|v| valid_approval_policy(v))
        .unwrap_or_else(|| "allow".into())
}

// ---------------------------------------------------------------------------
// Forge-owned Pi provider configuration (<data_dir>/pi/models.json + auth.json)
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
    pub(crate) api: String,
    pub(crate) configured: bool,
    pub(crate) model_count: usize,
}

pub(crate) fn forge_pi_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("pi")
}

pub(crate) fn legacy_pi_agent_dir() -> PathBuf {
    forge_runtime::legacy_pi_agent_dir()
}

fn models_path(data_dir: &Path) -> PathBuf {
    forge_pi_dir(data_dir).join("models.json")
}

fn auth_path(data_dir: &Path) -> PathBuf {
    forge_pi_dir(data_dir).join("auth.json")
}

/// Pi requires custom providers to declare apiKey in models.json. Forge stores
/// only a deterministic environment-variable reference there; the secret lives
/// in auth.json and is injected into the Pi child process by the TS runtime.
pub(crate) fn provider_env_var(provider: &str) -> String {
    forge_runtime::provider_env_var(provider)
}

pub(crate) fn ensure_models(data_dir: &Path) -> Result<(), String> {
    forge_runtime::ensure_agent_config(&forge_pi_dir(data_dir)).map(|_| ())
}

fn read_json(path: &Path) -> Result<Option<Value>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_private_json(path: &Path, value: &Value) -> Result<(), String> {
    use std::io::Write as _;

    let parent = path.parent().ok_or("config path has no parent")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    file.write_all(value.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_auth(data_dir: &Path) -> Result<serde_json::Map<String, Value>, String> {
    Ok(read_json(&auth_path(data_dir))?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default())
}

fn auth_credential(key: &str) -> Value {
    json!({"type": "api_key", "key": key})
}

fn has_auth(auth: &serde_json::Map<String, Value>, provider: &str) -> bool {
    auth.get(provider)
        .map(|credential| {
            credential.get("type").and_then(|v| v.as_str()) == Some("oauth")
                || credential
                    .get("key")
                    .and_then(|v| v.as_str())
                    .map(|k| !k.is_empty())
                    .unwrap_or(false)
        })
        .unwrap_or(false)
}

fn configure_api_key(
    provider: &str,
    cfg: &mut serde_json::Map<String, Value>,
    auth: &mut serde_json::Map<String, Value>,
    incoming: Option<&str>,
    clear: bool,
) {
    let env_name = provider_env_var(provider);
    let existing = cfg
        .get("apiKey")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let incoming = incoming.map(str::trim).filter(|key| !key.is_empty());
    if let Some(key) = incoming {
        auth.insert(provider.to_string(), auth_credential(key));
        cfg.insert("apiKey".into(), Value::String(env_name));
        return;
    }
    if clear {
        auth.remove(provider);
        cfg.insert("apiKey".into(), Value::String(env_name));
        return;
    }
    if has_auth(auth, provider) {
        cfg.insert("apiKey".into(), Value::String(env_name));
        return;
    }
    if let Some(key) = existing.filter(|key| !key.is_empty()) {
        // Preserve command-backed and genuine environment-backed configuration.
        if key.starts_with('!')
            || key == env_name
            || (!key.starts_with('$') && std::env::var(&key).is_ok())
        {
            cfg.insert("apiKey".into(), Value::String(key));
            return;
        }
        // Import literal (and legacy $ENV) keys into Forge's private auth store.
        let secret = key
            .strip_prefix('$')
            .and_then(|var| std::env::var(var).ok())
            .unwrap_or(key);
        auth.insert(provider.to_string(), auth_credential(&secret));
    }
    cfg.insert("apiKey".into(), Value::String(env_name));
}

fn validate_provider_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("Provider ID 须为 1-64 位字母、数字、.、_ 或 -".into());
    }
    Ok(())
}

pub(crate) fn save_provider(data_dir: &Path, params: &Value) -> Result<(), String> {
    let id = params
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    validate_provider_id(id)?;
    let base_url = params
        .get("baseUrl")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
        return Err("Base URL 须以 http:// 或 https:// 开头".into());
    }
    let api = params
        .get("api")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("openai-completions");
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(id);
    let input_models = params
        .get("models")
        .and_then(|v| v.as_array())
        .ok_or("models 必须是数组")?;
    if input_models.is_empty() {
        return Err("至少需要填写一个模型 ID".into());
    }
    let mut seen = HashSet::new();
    for model in input_models {
        let model_id = if let Some(id) = model.as_str() {
            id
        } else {
            model.get("id").and_then(|v| v.as_str()).unwrap_or("")
        }
        .trim();
        if model_id.is_empty() || model_id.contains("::") || !seen.insert(model_id.to_string()) {
            return Err(format!("模型 ID 为空、包含 :: 或重复: {model_id}"));
        }
    }

    let _ = ensure_models(data_dir);
    let path = models_path(data_dir);
    let mut root = read_json(&path)?.unwrap_or_else(|| json!({"providers": {}}));
    let mut providers = root
        .get("providers")
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut cfg = providers
        .get(id)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let existing_models = cfg
        .get("models")
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut models = Vec::new();
    for input in input_models {
        let (model_id, input_name) = if let Some(model_id) = input.as_str() {
            (model_id.trim(), None)
        } else {
            (
                input
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim(),
                input.get("name").and_then(|v| v.as_str()),
            )
        };
        let mut model = existing_models
            .iter()
            .find(|old| old.get("id").and_then(|v| v.as_str()) == Some(model_id))
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_else(|| {
                serde_json::Map::from_iter([
                    ("reasoning".into(), json!(false)),
                    ("input".into(), json!(["text"])),
                    (
                        "cost".into(),
                        json!({"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0}),
                    ),
                    ("contextWindow".into(), json!(128000)),
                    ("maxTokens".into(), json!(16384)),
                ])
            });
        model.insert("id".into(), Value::String(model_id.to_string()));
        model.insert(
            "name".into(),
            Value::String(
                input_name
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or(model_id)
                    .trim()
                    .to_string(),
            ),
        );
        models.push(Value::Object(model));
    }
    cfg.insert("name".into(), Value::String(name.to_string()));
    cfg.insert("baseUrl".into(), Value::String(base_url.to_string()));
    cfg.insert("api".into(), Value::String(api.to_string()));
    cfg.insert("models".into(), Value::Array(models));
    let mut auth = read_auth(data_dir)?;
    configure_api_key(
        id,
        &mut cfg,
        &mut auth,
        params.get("apiKey").and_then(|v| v.as_str()),
        params
            .get("clearApiKey")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    );
    providers.insert(id.to_string(), Value::Object(cfg));
    root.as_object_mut()
        .ok_or("models.json 根节点必须是对象")?
        .insert("providers".into(), Value::Object(providers));
    write_private_json(&auth_path(data_dir), &Value::Object(auth))?;
    write_private_json(&path, &root)
}

pub(crate) fn delete_provider(data_dir: &Path, id: &str) -> Result<(), String> {
    validate_provider_id(id)?;
    let path = models_path(data_dir);
    let mut root = read_json(&path)?.unwrap_or_else(|| json!({"providers": {}}));
    if let Some(providers) = root.get("providers").and_then(|v| v.as_object().cloned()) {
        let mut providers = providers;
        providers.remove(id);
        root.as_object_mut()
            .ok_or("models.json 根节点必须是对象")?
            .insert("providers".into(), Value::Object(providers));
    }
    let mut auth = read_auth(data_dir)?;
    auth.remove(id);
    write_private_json(&auth_path(data_dir), &Value::Object(auth))?;
    write_private_json(&path, &root)
}

/// Import providers from the legacy Pi agent directory. When `merge` is true,
/// existing Forge providers/auth are preserved and only missing entries are
/// added; otherwise an existing Forge config causes an error.
pub(crate) fn import_legacy_providers(
    data_dir: &Path,
    merge: bool,
) -> Result<(usize, usize), String> {
    import_legacy_providers_from(data_dir, &legacy_pi_agent_dir(), merge)
}

pub(crate) fn import_legacy_providers_from(
    data_dir: &Path,
    legacy_dir: &Path,
    merge: bool,
) -> Result<(usize, usize), String> {
    forge_runtime::import_legacy_config(&forge_pi_dir(data_dir), legacy_dir, merge)
}

pub(crate) fn model_config_error(data_dir: &Path) -> Option<String> {
    if let Err(err) = ensure_models(data_dir) {
        return Some(err);
    }
    let path = models_path(data_dir);
    match read_json(&path) {
        Ok(Some(value)) if value.get("providers").and_then(|v| v.as_object()).is_none() => {
            Some(format!("{} 缺少 providers 对象", path.display()))
        }
        Ok(_) => None,
        Err(err) => Some(err),
    }
}

pub(crate) fn load_models(data_dir: &Path) -> (Vec<ModelInfo>, Vec<ProviderInfo>) {
    let mut models = Vec::new();
    let mut providers = Vec::new();
    let _ = ensure_models(data_dir);
    let Ok(Some(value)) = read_json(&models_path(data_dir)) else {
        return (models, providers);
    };
    let auth = read_auth(data_dir).unwrap_or_default();
    if let Some(map) = value.get("providers").and_then(|p| p.as_object()) {
        for (provider, cfg) in map {
            let provider_name = cfg
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(provider)
                .to_string();
            let base_url = cfg
                .get("baseUrl")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let api = cfg
                .get("api")
                .and_then(|v| v.as_str())
                .unwrap_or("openai-completions")
                .to_string();
            let key_ok = match cfg.get("apiKey").and_then(|v| v.as_str()) {
                Some(key) if !key.is_empty() => {
                    key.starts_with('!')
                        || std::env::var(key.trim_start_matches('$')).is_ok()
                        || (!key.starts_with('$') && key != provider_env_var(provider))
                }
                _ => false,
            };
            let configured = key_ok || has_auth(&auth, provider);
            let mut count = 0usize;
            if let Some(list) = cfg.get("models").and_then(|m| m.as_array()) {
                for model in list {
                    let Some(id) = model.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let name = model
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(id)
                        .to_string();
                    models.push(ModelInfo {
                        provider: provider.clone(),
                        id: id.to_string(),
                        name,
                    });
                    count += 1;
                }
            }
            providers.push(ProviderInfo {
                id: provider.clone(),
                name: provider_name,
                base_url,
                api,
                configured,
                model_count: count,
            });
        }
    }
    providers.sort_by(|a, b| {
        b.model_count
            .cmp(&a.model_count)
            .then_with(|| a.id.cmp(&b.id))
    });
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
        .map(|p| {
            json!({
                "id": p.id, "name": p.name, "baseUrl": p.base_url, "api": p.api,
                "configured": p.configured, "modelCount": p.model_count,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "ui_settings_tests.rs"]
mod tests;
