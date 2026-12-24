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
