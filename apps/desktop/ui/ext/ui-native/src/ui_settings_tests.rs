use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-ui-provider-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed_empty_forge_config(data_dir: &Path) {
    let dir = forge_pi_dir(data_dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("models.json"), r#"{"providers":{}}"#).unwrap();
}

#[test]
fn custom_provider_save_load_update_delete_roundtrip() {
    let base = temp_dir("crud");
    let data_dir = base.join("data");
    seed_empty_forge_config(&data_dir);

    save_provider(
        &data_dir,
        &json!({
            "id": "local-vllm",
            "name": "Local vLLM",
            "baseUrl": "http://127.0.0.1:8000/v1",
            "api": "openai-completions",
            "apiKey": "test-key-123",
            "models": ["qwen3", {"id": "llama-4", "name": "Llama 4"}]
        }),
    )
    .unwrap();
    let (models, providers) = load_models(&data_dir);
    assert_eq!(models.len(), 2);
    assert!(models
        .iter()
        .any(|m| m.provider == "local-vllm" && m.id == "qwen3" && m.name == "qwen3"));
    assert!(models
        .iter()
        .any(|m| m.id == "llama-4" && m.name == "Llama 4"));
    let provider = providers.iter().find(|p| p.id == "local-vllm").unwrap();
    assert_eq!(provider.name, "Local vLLM");
    assert_eq!(provider.api, "openai-completions");
    assert!(provider.configured);

    // Secret is stored in private auth.json, not in models.json.
    let models_text = std::fs::read_to_string(forge_pi_dir(&data_dir).join("models.json")).unwrap();
    assert!(!models_text.contains("test-key-123"));
    assert!(models_text.contains(&provider_env_var("local-vllm")));
    let auth = read_auth(&data_dir).unwrap();
    assert_eq!(auth["local-vllm"]["key"], "test-key-123");

    // Update without apiKey keeps stored key and existing model metadata.
    save_provider(
        &data_dir,
        &json!({
            "id": "local-vllm",
            "baseUrl": "https://proxy.example.com/v1",
            "models": [{"id": "qwen3", "name": "Qwen 3"}]
        }),
    )
    .unwrap();
    let (models, providers) = load_models(&data_dir);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].name, "Qwen 3");
    let provider = providers.iter().find(|p| p.id == "local-vllm").unwrap();
    assert_eq!(provider.base_url, "https://proxy.example.com/v1");
    assert!(provider.configured);

    // Invalid provider payloads are rejected.
    assert!(save_provider(
        &data_dir,
        &json!({"id": "../bad", "baseUrl": "https://x", "models": ["m"]})
    )
    .is_err());
    assert!(save_provider(
        &data_dir,
        &json!({"id": "ok", "baseUrl": "ftp://x", "models": ["m"]})
    )
    .is_err());
    assert!(save_provider(
        &data_dir,
        &json!({"id": "ok", "baseUrl": "https://x", "models": []})
    )
    .is_err());

    delete_provider(&data_dir, "local-vllm").unwrap();
    let (models, providers) = load_models(&data_dir);
    assert!(models.is_empty());
    assert!(providers.is_empty());
    assert!(read_auth(&data_dir).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn ui_settings_new_fields_roundtrip_and_validation() {
    let base = temp_dir("defaults-new");
    let data_dir = base.join("data");

    // Defaults when file/fields are absent.
    let empty = load_ui_settings(&data_dir);
    assert_eq!(empty.default_approval_policy, None);
    assert_eq!(empty.default_max_agents, None);
    let json = settings_json(&empty, false);
    assert_eq!(json["defaultApprovalPolicy"], "allow");
    assert_eq!(json["defaultMaxAgents"], 3);
    for key in [
        "model",
        "projectId",
        "theme",
        "contextMode",
        "showShortcutHints",
        "thinkingLevel",
        "sandboxTier",
        "defaultApprovalPolicy",
        "defaultMaxAgents",
        "missionConfirmMode",
        "onboardingDone",
        "language",
    ] {
        assert!(json.get(key).is_some(), "missing settings_json key {key}");
    }
    assert_eq!(json["language"], "zh");

    let settings = UiSettings {
        theme: Some("system".into()),
        default_approval_policy: Some("ask".into()),
        default_max_agents: Some(7),
        language: Some("en".into()),
        ..UiSettings::default()
    };
    save_ui_settings(&data_dir, &settings).unwrap();
    let loaded = load_ui_settings(&data_dir);
    assert_eq!(loaded.language.as_deref(), Some("en"));
    assert_eq!(settings_json(&loaded, false)["language"], "en");
    assert_eq!(loaded.theme.as_deref(), Some("system"));
    assert_eq!(loaded.default_approval_policy.as_deref(), Some("ask"));
    assert_eq!(loaded.default_max_agents, Some(7));
    let json = settings_json(&loaded, false);
    assert_eq!(json["theme"], "system");
    assert_eq!(json["defaultApprovalPolicy"], "ask");
    assert_eq!(json["defaultMaxAgents"], 7);

    // Invalid persisted values are ignored on load and fall back in settings_json.
    for bad in [
        json!({"theme": "neon", "defaultApprovalPolicy": "yolo", "defaultMaxAgents": 0, "language": "fr"}),
        json!({"defaultMaxAgents": 17}),
        json!({"defaultMaxAgents": "5", "defaultApprovalPolicy": 42}),
    ] {
        std::fs::write(settings_path(&data_dir), bad.to_string()).unwrap();
        let loaded = load_ui_settings(&data_dir);
        assert_eq!(loaded.default_approval_policy, None);
        assert_eq!(loaded.default_max_agents, None);
        assert_eq!(loaded.theme, None);
        assert_eq!(loaded.language, None);
        let json = settings_json(&loaded, false);
        assert_eq!(json["language"], "zh");
        assert_eq!(json["defaultApprovalPolicy"], "allow");
        assert_eq!(json["defaultMaxAgents"], 3);
        assert_eq!(json["theme"], Value::Null);
    }

    // Boundary values 1 and 16 accepted; 16 written survives roundtrip.
    std::fs::write(
        settings_path(&data_dir),
        json!({"defaultMaxAgents": 16, "defaultApprovalPolicy": "readonly", "theme": "light"})
            .to_string(),
    )
    .unwrap();
    let loaded = load_ui_settings(&data_dir);
    assert_eq!(loaded.default_max_agents, Some(16));
    assert_eq!(loaded.default_approval_policy.as_deref(), Some("readonly"));
    assert_eq!(loaded.theme.as_deref(), Some("light"));
    std::fs::write(
        settings_path(&data_dir),
        json!({"defaultMaxAgents": 1}).to_string(),
    )
    .unwrap();
    assert_eq!(load_ui_settings(&data_dir).default_max_agents, Some(1));

    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn thread_policy_falls_back_to_global_default_only_when_file_absent() {
    let base = temp_dir("thread-policy-default");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    assert!(!has_thread_policy(&data_dir, "thread-a"));
    assert_eq!(default_or_thread_policy(&data_dir, "thread-a"), "allow");

    let mut settings = load_ui_settings(&data_dir);
    settings.default_approval_policy = Some("ask".into());
    save_ui_settings(&data_dir, &settings).unwrap();

    assert!(!has_thread_policy(&data_dir, "thread-a"));
    assert_eq!(default_or_thread_policy(&data_dir, "thread-a"), "ask");

    save_thread_policy(&data_dir, "thread-a", "readonly").unwrap();
    assert!(has_thread_policy(&data_dir, "thread-a"));
    assert_eq!(default_or_thread_policy(&data_dir, "thread-a"), "readonly");
    // Other threads still use the default.
    assert_eq!(default_or_thread_policy(&data_dir, "thread-b"), "ask");

    // Unsafe thread ids never count as having a policy file.
    assert!(!has_thread_policy(&data_dir, "../escape"));
    assert_eq!(default_or_thread_policy(&data_dir, "../escape"), "ask");

    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn legacy_import_merges_and_skips_existing_providers() {
    let base = temp_dir("import");
    let data_dir = base.join("data");
    let legacy = base.join("legacy");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(
        legacy.join("models.json"),
        json!({
            "providers": {
                "legacy-a": {
                    "name": "Legacy A",
                    "baseUrl": "http://127.0.0.1:9000/v1",
                    "api": "openai-completions",
                    "apiKey": "legacy-secret",
                    "models": [{"id": "a1"}]
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(legacy.join("auth.json"), "{}").unwrap();

    // First import populates the Forge-owned config.
    assert_eq!(
        import_legacy_providers_from(&data_dir, &legacy, false).unwrap(),
        (1, 0)
    );
    let (models, providers) = load_models(&data_dir);
    assert_eq!(models.len(), 1);
    assert_eq!(providers[0].id, "legacy-a");
    assert!(providers[0].configured);
    assert!(read_auth(&data_dir).unwrap().contains_key("legacy-a"));

    // Non-merge import refuses to overwrite; merge import adds only new providers.
    assert!(import_legacy_providers_from(&data_dir, &legacy, false).is_err());
    std::fs::write(
        legacy.join("models.json"),
        json!({
            "providers": {
                "legacy-a": {"baseUrl": "http://changed", "api": "openai-completions", "models": [{"id": "changed"}]},
                "legacy-b": {"baseUrl": "http://127.0.0.1:9001/v1", "api": "openai-completions", "models": [{"id": "b1"}]}
            }
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        import_legacy_providers_from(&data_dir, &legacy, true).unwrap(),
        (1, 1)
    );
    let (models, providers) = load_models(&data_dir);
    assert_eq!(models.len(), 2);
    assert!(providers.iter().any(|p| p.id == "legacy-a"));
    assert!(providers.iter().any(|p| p.id == "legacy-b"));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn invalid_models_json_surfaces_config_error() {
    let base = temp_dir("invalid");
    let data_dir = base.join("data");
    let dir = forge_pi_dir(&data_dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("models.json"), "{ invalid json").unwrap();
    assert!(model_config_error(&data_dir).is_some());
    let (models, providers) = load_models(&data_dir);
    assert!(models.is_empty() && providers.is_empty());
    std::fs::write(dir.join("models.json"), r#"{"providers":[]}"#).unwrap();
    assert!(model_config_error(&data_dir).unwrap().contains("providers"));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn code_theme_setting_roundtrip_and_validation() {
    let base = temp_dir("code-theme");
    let data_dir = base.join("data");
    let settings = load_ui_settings(&data_dir);
    assert_eq!(settings_json(&settings, false)["codeTheme"], "default");

    let mut settings = settings;
    settings.code_theme = Some("dracula".into());
    save_ui_settings(&data_dir, &settings).unwrap();
    let loaded = load_ui_settings(&data_dir);
    assert_eq!(loaded.code_theme.as_deref(), Some("dracula"));
    assert_eq!(settings_json(&loaded, false)["codeTheme"], "dracula");

    // Invalid values are rejected on load and fall back in settings_json.
    std::fs::write(settings_path(&data_dir), r#"{"codeTheme":"bad value!"}"#).unwrap();
    let loaded = load_ui_settings(&data_dir);
    assert_eq!(loaded.code_theme, None);
    assert_eq!(settings_json(&loaded, false)["codeTheme"], "default");

    // Invalid values are not written back.
    let mut bad = UiSettings {
        code_theme: Some("../evil".into()),
        ..UiSettings::default()
    };
    save_ui_settings(&data_dir, &bad).unwrap();
    let text = std::fs::read_to_string(settings_path(&data_dir)).unwrap();
    assert!(!text.contains("codeTheme"));
    bad.code_theme = Some("tokyo-night".into());
    save_ui_settings(&data_dir, &bad).unwrap();
    assert!(std::fs::read_to_string(settings_path(&data_dir))
        .unwrap()
        .contains("tokyo-night"));
    let _ = std::fs::remove_dir_all(base);
}
