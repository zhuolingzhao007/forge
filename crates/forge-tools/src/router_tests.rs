use super::*;
#[tokio::test]
async fn unregistered_session_is_denied() {
    let router = SessionToolRouter::new();
    let result = router
        .execute(forge_protocol::tools::ToolExecuteParams {
            session_id: "missing".into(),
            invocation_id: "i".into(),
            tool_call_id: "c".into(),
            name: "read_file".into(),
            arguments: serde_json::json!({"path":"x"}),
        })
        .await;
    assert_eq!(result.error.unwrap().code, "SESSION_NOT_FOUND");
}

#[test]
fn register_rejects_overwrite_and_cleanup_checks_gateway_owner() {
    let root = std::env::temp_dir().join(format!(
        "forge-router-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let router = SessionToolRouter::new();
    let first = std::sync::Arc::new(ToolGateway::new(&root, WritePolicy::Allow).unwrap());
    let second = std::sync::Arc::new(ToolGateway::new(&root, WritePolicy::Allow).unwrap());
    router.register("s1", first.clone()).unwrap();
    assert!(router.register("s1", second.clone()).is_err());
    assert!(!router.unregister_if("s1", &second));
    assert!(router.unregister_if("s1", &first));
    router.register("s1", second.clone()).unwrap();
    assert!(router.unregister_if("s1", &second));
    let _ = std::fs::remove_dir_all(root);
}
