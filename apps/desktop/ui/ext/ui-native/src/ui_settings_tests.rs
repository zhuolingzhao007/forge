use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-ui-provider-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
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
    assert!(models.iter().any(|m| m.provider == "local-vllm" && m.id == "qwen3" && m.name == "qwen3"));
    assert!(models.iter().any(|m| m.id == "llama-4" && m.name == "Llama 4"));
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
    assert!(save_provider(&data_dir, &json!({"id": "../bad", "baseUrl": "https://x", "models": ["m"]})).is_err());
    assert!(save_provider(&data_dir, &json!({"id": "ok", "baseUrl": "ftp://x", "models": ["m"]})).is_err());
    assert!(save_provider(&data_dir, &json!({"id": "ok", "baseUrl": "https://x", "models": []})).is_err());

    delete_provider(&data_dir, "local-vllm").unwrap();
    let (models, providers) = load_models(&data_dir);
    assert!(models.is_empty());
    assert!(providers.is_empty());
    assert!(read_auth(&data_dir).unwrap().is_empty());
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
    assert_eq!(import_legacy_providers_from(&data_dir, &legacy, false).unwrap(), (1, 0));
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
    assert_eq!(import_legacy_providers_from(&data_dir, &legacy, true).unwrap(), (1, 1));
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
