use crate::now_ms;
use crate::host_runtime::forge_for;
use forge_domain::{ExecutionStrategy, RiskLevel};
use super::*;

#[test]
fn approvals_route_and_remember_round_trip() {
    let dir = std::env::temp_dir().join(format!("forge-approvals-{}", now_ms()));
    let req = ApprovalRequest {
        tool: "run_command".into(),
        path: Some(String::new()),
        summary: "run cargo test --workspace".into(),
        run_id: Some("r".into()),
        detail: None,
    };
    remember(&dir, "thread-1", &req);
    let write_req = ApprovalRequest {
        tool: "write_file".into(),
        path: Some("src/lib.rs".into()),
        summary: "write src/lib.rs".into(),
        run_id: Some("r".into()),
        detail: None,
    };
    remember(&dir, "thread-1", &write_req);
    let loaded = load(&dir, "thread-1");
    assert_eq!(loaded.command_prefixes, vec!["cargo test".to_string()]);
    assert_eq!(loaded.actions, vec!["write_file:src/lib.rs".to_string()]);
    assert!(load(&dir, "thread-2").command_prefixes.is_empty());

    let raw = route(&dir, &json!({"threadId": "thread-1"})).unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["commandPrefixes"], json!(["cargo test"]));
    assert_eq!(value["actions"], json!(["write_file:src/lib.rs"]));

    let cleared: Value = serde_json::from_str(
        &route(&dir, &json!({"threadId": "thread-1", "clear": true})).unwrap(),
    )
    .unwrap();
    assert_eq!(cleared["commandPrefixes"], json!([]));
    let replaced: Value = serde_json::from_str(
        &route(
            &dir,
            &json!({"threadId": "thread-1", "commandPrefixes": ["git status", "git status", "  "] }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(replaced["commandPrefixes"], json!(["git status"]));
    assert!(route(&dir, &json!({"threadId": "../escape"})).is_err());
    assert!(route(&dir, &json!({})).is_err());
    assert_eq!(command_prefix("run npm run test"), Some("npm run".to_string()));
    assert_eq!(command_prefix("run ls -la"), Some("ls".to_string()));
    assert_eq!(command_prefix("write x"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn approvals_overview_aggregates_and_clears_rules() {
    let base = std::env::temp_dir().join(format!("forge-approvals-ov-{}-{}", std::process::id(), now_ms()));
    let data_dir = base.join("data");
    let root = base.join("project");
    std::fs::create_dir_all(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();

    let long_request = "x".repeat(90);
    let run1 = forge
        .runs
        .create_run(&project.id, &long_request, ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    forge.storage.set_run_thread_id(run1.id.as_str(), "thread-alpha").unwrap();
    let run2 = forge
        .runs
        .create_run(&project.id, "second thread request", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    forge.storage.set_run_thread_id(run2.id.as_str(), "thread-beta").unwrap();

    save(
        &data_dir,
        "thread-alpha",
        ThreadApprovals {
            command_prefixes: vec!["cargo test".into(), "git status".into()],
            actions: vec!["write_file:src/lib.rs".into()],
        },
    )
    .unwrap();
    save(
        &data_dir,
        "thread-beta",
        ThreadApprovals { command_prefixes: vec!["npm run".into()], actions: vec![] },
    )
    .unwrap();
    // Unknown thread (no runs row) gets short-id fallback title; empty file omitted.
    save(
        &data_dir,
        "orphan-thread",
        ThreadApprovals { command_prefixes: vec!["ls".into()], actions: vec![] },
    )
    .unwrap();
    save(&data_dir, "empty-thread", ThreadApprovals::default()).unwrap();
    // ".json" has empty stem which fails is_safe_id; notes.txt is not .json.
    std::fs::write(data_dir.join("approvals").join(".json"), r#"{"commandPrefixes":["x"]}"#).unwrap();
    std::fs::write(data_dir.join("approvals").join("notes.txt"), "keep").unwrap();

    let ov: Value = serde_json::from_str(&overview_route(&data_dir, &forge, &json!({})).unwrap()).unwrap();
    assert_eq!(ov["totalRules"], 5);
    let threads = ov["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 3);
    assert_eq!(threads[0]["threadId"], "thread-alpha");
    assert_eq!(threads[0]["count"], 3);
    assert_eq!(threads[0]["title"], format!("{}…", "x".repeat(60)));
    assert_eq!(threads[0]["project"], project.name);
    assert_eq!(threads[0]["commandPrefixes"], json!(["cargo test", "git status"]));
    // Ties on count (1) sort by title: "orphan-t" < "second thread request".
    assert_eq!(threads[1]["threadId"], "orphan-thread");
    assert_eq!(threads[1]["title"], "orphan-t");
    assert_eq!(threads[1]["project"], "");
    assert_eq!(threads[2]["threadId"], "thread-beta");
    assert_eq!(threads[2]["title"], "second thread request");

    // Remove individual command & action (both in one call for beta? removeCommand on alpha first).
    let ov: Value = serde_json::from_str(
        &overview_route(&data_dir, &forge, &json!({"threadId": "thread-alpha", "removeCommand": "cargo test"})).unwrap(),
    )
    .unwrap();
    assert_eq!(ov["totalRules"], 4);
    assert_eq!(ov["threads"][0]["commandPrefixes"], json!(["git status"]));

    let ov: Value = serde_json::from_str(
        &overview_route(&data_dir, &forge, &json!({"threadId": "thread-alpha", "removeAction": "write_file:src/lib.rs"})).unwrap(),
    )
    .unwrap();
    assert_eq!(ov["threads"][0]["actions"], json!([]));

    // Removing last rules of a thread drops it from overview.
    let ov: Value = serde_json::from_str(
        &overview_route(&data_dir, &forge, &json!({"threadId": "thread-alpha", "removeCommand": "git status"})).unwrap(),
    )
    .unwrap();
    assert!(ov["threads"].as_array().unwrap().iter().all(|t| t["threadId"] != "thread-alpha"));
    assert_eq!(ov["totalRules"], 2);

    // clearThread removes only that thread; unsafe threadId rejected.
    assert!(overview_route(&data_dir, &forge, &json!({"clearThread": true, "threadId": "../escape"})).is_err());
    assert!(overview_route(&data_dir, &forge, &json!({"clearThread": true})).is_err());
    let ov: Value = serde_json::from_str(
        &overview_route(&data_dir, &forge, &json!({"clearThread": true, "threadId": "thread-beta"})).unwrap(),
    )
    .unwrap();
    assert_eq!(ov["totalRules"], 1);
    assert_eq!(ov["threads"].as_array().unwrap().len(), 1);

    // clearAll deletes rule files but leaves non-json / non-safe files alone.
    let ov: Value = serde_json::from_str(&overview_route(&data_dir, &forge, &json!({"clearAll": true})).unwrap()).unwrap();
    assert_eq!(ov["totalRules"], 0);
    assert_eq!(ov["threads"], json!([]));
    assert!(data_dir.join("approvals").join("notes.txt").exists());
    assert!(data_dir.join("approvals").join(".json").exists());

    let _ = std::fs::remove_dir_all(&base);
}
