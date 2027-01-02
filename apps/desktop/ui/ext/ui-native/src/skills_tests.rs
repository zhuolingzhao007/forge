use crate::now_ms;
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
    assert!(builtins
        .iter()
        .any(|s| s["id"] == "review-changes" && s["source"] == "builtin"));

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
    let skill = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "my-skill")
        .unwrap();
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
    assert!(registry
        .select_for_phase("implement")
        .iter()
        .all(|s| s.id != "manual-only"));
    assert_eq!(registry.get("manual-only").unwrap().manual, true);
    let listed = call_list(&data_dir);
    let review = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "review-changes")
        .unwrap();
    assert_eq!(review["source"], "overlay");
    assert_eq!(review["builtin"], true);
    assert_eq!(review["description"], "Overridden review");

    let deleted: Value =
        serde_json::from_str(&delete_route(&data_dir, &json!({"id": "review-changes"})).unwrap())
            .unwrap();
    assert_eq!(deleted["restoredBuiltin"], true);
    let listed = call_list(&data_dir);
    let review = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "review-changes")
        .unwrap();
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

#[test]
fn skills_save_partial_preserves_metadata_and_explicit_empty_clears() {
    let base = std::env::temp_dir().join(format!("forge-skills-preserve-{}", now_ms()));
    let data_dir = base.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    let listed = call_list(&data_dir);
    let before = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "review-changes")
        .unwrap()
        .clone();
    assert_eq!(before["source"], "builtin");

    // Partial update (content/description only) must NOT wipe phases, tools, budget or version.
    save_route(
        &data_dir,
        &json!({"id": "review-changes", "description": "Custom review desc", "content": "# Custom"}),
    )
    .unwrap();
    let listed = call_list(&data_dir);
    let after = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "review-changes")
        .unwrap();
    assert_eq!(after["source"], "overlay");
    assert_eq!(after["builtin"], true);
    assert_eq!(after["version"], before["version"]);
    assert_eq!(after["phases"], before["phases"]);
    assert_eq!(after["requiresTools"], before["requiresTools"]);
    assert_eq!(after["maxContextTokens"], before["maxContextTokens"]);

    // Missing content still rejected; explicit empty arrays clear list fields intentionally.
    assert!(save_route(&data_dir, &json!({"id": "review-changes", "phases": []})).is_err());
    let err = save_route(
        &data_dir,
        &json!({"id": "review-changes", "content": "# Custom 2", "phases": [], "requiresTools": []}),
    );
    assert!(err.is_ok());
    let listed = call_list(&data_dir);
    let cleared = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "review-changes")
        .unwrap();
    assert_eq!(cleared["phases"], json!([]));
    assert_eq!(cleared["requiresTools"], json!([]));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn bundled_default_skills_cover_implement_and_plan() {
    let data_dir = std::env::temp_dir().join(format!("forge-skills-defaults-{}", now_ms()));
    std::fs::create_dir_all(&data_dir).unwrap();
    let registry = load_registry(&data_dir).unwrap();

    let chat: Vec<&str> = registry
        .select_for_phase("chat")
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(chat, vec!["clarify-requirements"]);
    let implement: Vec<&str> = registry
        .select_for_phase("implement")
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(implement, vec!["implement-feature"]);
    let plan: Vec<&str> = registry
        .select_for_phase("plan")
        .into_iter()
        .take(1)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(plan, vec!["plan-changes"]);
    let verify: Vec<&str> = registry
        .select_for_phase("verify")
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(verify, vec!["model-check"]);
    assert!(registry.get("verify-sync").unwrap().manual);
    assert_eq!(
        default_chat_skill_ids(&registry),
        vec!["clarify-requirements", "implement-feature"]
    );
    assert_eq!(
        registry.skills.len(),
        7,
        "built-in skills stay minimal; extras belong in the data-dir overlay"
    );

    // Every bundled skill must carry a single-line, unquoted description and a body
    // so the prompt injection cannot ship a broken reference block.
    for skill in &registry.skills {
        assert!(!skill.id.is_empty());
        assert!(
            !skill.description.trim().is_empty(),
            "{} missing description",
            skill.id
        );
        assert!(
            !skill.description.starts_with('"'),
            "{} description keeps quotes",
            skill.id
        );
        assert!(
            !skill.description.contains('>'),
            "{} description is not folded YAML",
            skill.id
        );
        assert!(!skill.content.trim().is_empty(), "{} empty body", skill.id);
    }
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn default_chat_skill_ids_dedupes_and_ignores_wildcard_for_default_slots() {
    let data_dir = std::env::temp_dir().join(format!("forge-skills-defaultchat-{}", now_ms()));
    let dir = data_dir.join("skills").join("aaa-wildcard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: aaa-wildcard\ndescription: all\n---\nbody\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("manifest.toml"),
        "id = \"aaa-wildcard\"\nversion = \"1.0.0\"\nphases = []\nmanual = false\n",
    )
    .unwrap();
    let registry = load_registry(&data_dir).unwrap();
    assert_eq!(
        default_chat_skill_ids(&registry),
        vec![
            "clarify-requirements".to_string(),
            "implement-feature".to_string()
        ]
    );
    let _ = std::fs::remove_dir_all(&data_dir);
}
