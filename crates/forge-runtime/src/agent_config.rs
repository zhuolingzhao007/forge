//! Forge-owned Pi provider configuration (`<data_dir>/pi/models.json` and
//! `auth.json`) plus one-way migration from the legacy `~/.pi/agent` config.

use serde_json::{json, Value};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Deterministic environment-variable reference used in Forge's models.json.
/// Must match `providerAuthEnv` in `runtime/pi/src/provider-auth.ts`.
pub fn provider_env_var(provider: &str) -> String {
    let mut name = String::from("FORGE_PI_AUTH_");
    for byte in provider.as_bytes() {
        name.push_str(&format!("{byte:02X}"));
    }
    name
}

/// Legacy Pi agent directory. `FORGE_LEGACY_PI_DIR` exists for tests and
/// explicit overrides; otherwise `~/.pi/agent`.
pub fn legacy_pi_agent_dir() -> PathBuf {
    if let Some(raw) = std::env::var_os("FORGE_LEGACY_PI_DIR") {
        if !raw.is_empty() {
            return PathBuf::from(raw);
        }
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".pi/agent")
}

fn read_json_object(path: &Path) -> Result<Option<serde_json::Map<String, Value>>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => Ok(Some(map)),
            Ok(_) => Err(format!("{}: root must be a JSON object", path.display())),
            Err(err) => Err(format!("{}: {err}", path.display())),
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

fn write_private_json(path: &Path, value: &Value) -> Result<(), String> {
    let parent = path.parent().ok_or("config path has no parent")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    file.write_all(value.to_string().as_bytes()).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn credential_has_key(credential: &Value) -> bool {
    credential.get("type").and_then(|v| v.as_str()) == Some("oauth")
        || credential
            .get("key")
            .and_then(|v| v.as_str())
            .map(|key| !key.is_empty())
            .unwrap_or(false)
}

fn merge_auth_missing(
    target: &mut serde_json::Map<String, Value>,
    legacy: serde_json::Map<String, Value>,
) {
    for (provider, credential) in legacy {
        target.entry(provider).or_insert(credential);
    }
}

/// Import providers from `legacy_dir` into `agent_dir`.
///
/// - `merge == false`: fails when `<agent_dir>/models.json` already exists.
/// - `merge == true`: keeps existing Forge providers/auth and only adds missing
///   providers from the legacy directory.
///
/// Literal API keys are moved into Forge's private `auth.json` and replaced by
/// a `FORGE_PI_AUTH_<hex>` reference; command-backed (`!...`), environment
/// (`$VAR`) and existing environment-backed keys are preserved.
pub fn import_legacy_config(
    agent_dir: &Path,
    legacy_dir: &Path,
    merge: bool,
) -> Result<(usize, usize), String> {
    let destination = agent_dir.join("models.json");
    if destination.exists() && !merge {
        return Err("Forge 已存在 Provider 配置，为避免覆盖，取消导入".into());
    }
    let legacy_root = read_json_object(&legacy_dir.join("models.json"))?
        .ok_or_else(|| format!("未找到 {}", legacy_dir.join("models.json").display()))?;
    let legacy_providers = legacy_root
        .get("providers")
        .and_then(|v| v.as_object())
        .cloned()
        .ok_or_else(|| format!("{} 缺少 providers 对象", legacy_dir.join("models.json").display()))?;
    let legacy_auth = read_json_object(&legacy_dir.join("auth.json"))?.unwrap_or_default();

    let mut auth = read_json_object(&agent_dir.join("auth.json"))?.unwrap_or_default();
    merge_auth_missing(&mut auth, legacy_auth);

    let mut root = read_json_object(&destination)?.unwrap_or_default();
    let mut providers = root
        .get("providers")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut imported = 0usize;
    let mut skipped = 0usize;
    for (provider, value) in legacy_providers {
        if providers.contains_key(&provider) {
            skipped += 1;
            continue;
        }
        let Some(mut cfg) = value.as_object().cloned() else {
            skipped += 1;
            continue;
        };
        let env_name = provider_env_var(&provider);
        if auth
            .get(&provider)
            .map(credential_has_key)
            .unwrap_or(false)
        {
            cfg.insert("apiKey".into(), Value::String(env_name));
        } else if let Some(key) = cfg.get("apiKey").and_then(|v| v.as_str()).map(str::to_string) {
            if key.is_empty()
                || key.starts_with('!')
                || key.starts_with('$')
                || key == env_name
                || std::env::var(&key).is_ok()
            {
                // Keep command / environment references as-is.
            } else {
                auth.insert(provider.clone(), json!({"type": "api_key", "key": key}));
                cfg.insert("apiKey".into(), Value::String(env_name));
            }
        }
        providers.insert(provider, Value::Object(cfg));
        imported += 1;
    }
    root.insert("providers".into(), Value::Object(providers));
    write_private_json(&agent_dir.join("auth.json"), &Value::Object(auth))?;
    write_private_json(&destination, &Value::Object(root))?;
    Ok((imported, skipped))
}

/// Ensure a Forge-owned Pi agent directory is usable. Creates the directory
/// and, when `<agent_dir>/models.json` is missing but the legacy
/// `~/.pi/agent/models.json` exists, migrates providers/auth automatically.
/// Returns `true` when a legacy import was performed.
pub fn ensure_agent_config(agent_dir: &Path) -> Result<bool, String> {
    if let Err(err) = std::fs::create_dir_all(agent_dir) {
        return Err(format!("{}: {err}", agent_dir.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(agent_dir, std::fs::Permissions::from_mode(0o700));
    }
    if agent_dir.join("models.json").exists() {
        return Ok(false);
    }
    let legacy = legacy_pi_agent_dir();
    if !legacy.join("models.json").is_file() {
        return Ok(false);
    }
    import_legacy_config(agent_dir, &legacy, false)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-agent-config-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn env_var_matches_runtime_encoding() {
        assert_eq!(provider_env_var("magpie"), "FORGE_PI_AUTH_6D6167706965");
        assert_eq!(
            provider_env_var("my-provider"),
            "FORGE_PI_AUTH_6D792D70726F7669646572"
        );
    }

    #[test]
    fn imports_legacy_models_and_secrets_with_merge_safety() {
        let base = temp_dir("import");
        let legacy = base.join("legacy");
        let agent = base.join("agent");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(
            legacy.join("models.json"),
            json!({
                "providers": {
                    "local": {
                        "name": "Local",
                        "baseUrl": "http://127.0.0.1:1234/v1",
                        "api": "openai-completions",
                        "apiKey": "literal-secret",
                        "models": [{"id": "m1", "name": "M1"}]
                    },
                    "cmd": {
                        "baseUrl": "https://example.test/v1",
                        "api": "openai-completions",
                        "apiKey": "!cat /tmp/token",
                        "models": [{"id": "m2"}]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            legacy.join("auth.json"),
            json!({"builtin": {"type": "api_key", "key": "abc"}}).to_string(),
        )
        .unwrap();
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::write(
            agent.join("auth.json"),
            json!({"builtin": {"type": "api_key", "key": "keep"}}).to_string(),
        )
        .unwrap();

        let (imported, skipped) = import_legacy_config(&agent, &legacy, false).unwrap();
        assert_eq!((imported, skipped), (2, 0));
        let models: Value =
            serde_json::from_str(&std::fs::read_to_string(agent.join("models.json")).unwrap()).unwrap();
        assert_eq!(models["providers"]["local"]["apiKey"], provider_env_var("local"));
        assert_eq!(models["providers"]["cmd"]["apiKey"], "!cat /tmp/token");
        let auth: Value =
            serde_json::from_str(&std::fs::read_to_string(agent.join("auth.json")).unwrap()).unwrap();
        assert_eq!(auth["builtin"]["key"], "keep", "existing Forge auth must be preserved");
        assert_eq!(auth["local"]["key"], "literal-secret");
        // Default import refuses to overwrite existing config.
        assert!(import_legacy_config(&agent, &legacy, false).is_err());

        // Merge import skips existing providers and adds new ones.
        std::fs::write(
            legacy.join("models.json"),
            json!({
                "providers": {
                    "local": {"baseUrl": "http://changed", "api": "openai-completions", "apiKey": "other", "models": []},
                    "extra": {"baseUrl": "http://extra", "api": "openai-completions", "models": [{"id": "m3"}]}
                }
            })
            .to_string(),
        )
        .unwrap();
        let (imported, skipped) = import_legacy_config(&agent, &legacy, true).unwrap();
        assert_eq!((imported, skipped), (1, 1));
        let models: Value =
            serde_json::from_str(&std::fs::read_to_string(agent.join("models.json")).unwrap()).unwrap();
        assert_eq!(models["providers"]["local"]["baseUrl"], "http://127.0.0.1:1234/v1");
        assert!(models["providers"]["extra"].is_object());
        let _ = std::fs::remove_dir_all(base);
    }
}
