use super::*;

fn call_list(data_dir: &Path) -> Value {
    serde_json::from_str(&list_route(data_dir).unwrap()).unwrap()
}

#[test]
fn skills_routes_save_override_delete_and_validate() {
    let base = std::env::temp_dir().join(format!("forge-skills-{}", now_ms()));
    let data_dir = base.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    let listed = call_list(&data_dir);
    let builtins = listed["skills"].as_array().unwrap();
    assert!(builtins.iter().any(|s| s["id"] == "review-changes" && s["source"] == "builtin"));

    let saved: Value = serde_json::from_str(
        &save_route(
            &data_dir,
            &json!({
                "id": "my-skill",
                "description": "Custom workflow",
                "content": "# Steps\n1. do it",
                "phases": ["implement", "review"],
                "requiresTools": ["read_file"],
                "maxContextTokens": 900
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved["skill"]["id"], "my-skill");
    assert_eq!(saved["skill"]["source"], "overlay");
    assert_eq!(saved["skill"]["builtin"], false);
    let listed = call_list(&data_dir);
    let skill = listed["skills"].as_array().unwrap().iter().find(|s| s["id"] == "my-skill").unwrap();
    assert_eq!(skill["phases"], json!(["implement", "review"]));
    assert_eq!(skill["maxContextTokens"], 900);
    assert!(skill["content"].as_str().unwrap().contains("1. do it"));
    assert!(load_registry(&data_dir).unwrap().get("my-skill").is_some());

    save_route(
        &data_dir,
        &json!({"id": "review-changes", "description": "Overridden review", "content": "# Custom review"}),
    )
    .unwrap();
    let manual = save_route(
        &data_dir,
        &json!({"id": "manual-only", "description": "Only via slash", "content": "# Manual", "manual": true}),
    )
    .unwrap();
    let manual: Value = serde_json::from_str(&manual).unwrap();
    assert_eq!(manual["skill"]["manual"], true);
    let registry = load_registry(&data_dir).unwrap();
    assert!(registry.select_for_phase("implement").iter().all(|s| s.id != "manual-only"));
    assert_eq!(registry.get("manual-only").unwrap().manual, true);
    let listed = call_list(&data_dir);
    let review = listed["skills"].as_array().unwrap().iter().find(|s| s["id"] == "review-changes").unwrap();
    assert_eq!(review["source"], "overlay");
    assert_eq!(review["builtin"], true);
    assert_eq!(review["description"], "Overridden review");

    let deleted: Value = serde_json::from_str(
        &delete_route(&data_dir, &json!({"id": "review-changes"})).unwrap(),
    )
    .unwrap();
    assert_eq!(deleted["restoredBuiltin"], true);
    let listed = call_list(&data_dir);
    let review = listed["skills"].as_array().unwrap().iter().find(|s| s["id"] == "review-changes").unwrap();
    assert_eq!(review["source"], "builtin");
    assert_ne!(review["description"], "Overridden review");
    assert!(delete_route(&data_dir, &json!({"id": "review-changes"})).is_err());

    for bad in [
        json!({"id": "../escape", "description": "x", "content": "y"}),
        json!({"id": "ok", "description": "x", "content": "   "}),
        json!({"id": "a/b", "description": "x", "content": "y"}),
    ] {
        assert!(save_route(&data_dir, &bad).is_err());
    }
    let _ = std::fs::remove_dir_all(&base);
}
