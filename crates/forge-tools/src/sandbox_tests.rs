use super::*;

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forge-sandbox-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
    forge_protocol::tools::ToolExecuteParams {
        session_id: "s".into(),
        invocation_id: "i".into(),
        tool_call_id: "c".into(),
        name: name.into(),
        arguments: args,
    }
}

struct DenyGate;
#[async_trait]
impl ApprovalGate for DenyGate {
    async fn approve(&self, _request: &ApprovalRequest) -> bool {
        false
    }
}

#[tokio::test]
async fn approval_memory_allows_commands_and_actions_without_prompting() {
    let root = temp_root("memory");
    let ask = || WritePolicy::Ask(Arc::new(DenyGate));
    let gateway = ToolGateway::new(&root, ask())
        .unwrap()
        .with_command_allowlist(vec!["echo hello".into()])
        .with_action_allowlist(vec!["write_file:a.txt".into()]);
    let allowed = gateway
        .execute(params("run_command", json!({"program": "echo", "args": ["hello"]})))
        .await;
    assert!(allowed.success, "{:?}", allowed.error);
    let denied = gateway
        .execute(params("run_command", json!({"program": "echo", "args": ["other"]})))
        .await;
    assert!(!denied.success);
    assert_eq!(denied.error.unwrap().code, "APPROVAL_DENIED");
    let write_allowed = gateway
        .execute(params("write_file", json!({"path": "a.txt", "content": "ok"})))
        .await;
    assert!(write_allowed.success, "{:?}", write_allowed.error);
    let write_denied = gateway
        .execute(params("write_file", json!({"path": "b.txt", "content": "no"})))
        .await;
    assert!(!write_denied.success);
    assert_eq!(write_denied.error.unwrap().code, "APPROVAL_DENIED");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn sandbox_tiers_block_outside_paths_privilege_and_unlisted_commands() {
    let root = temp_root("tiers");
    std::fs::create_dir_all(root.join(".agent")).unwrap();
    std::fs::write(
        root.join(".agent/project.toml"),
        "[[commands]]\nid = \"ok\"\ncapability = \"test\"\nprogram = \"echo\"\nargs = [\"ok\"]\n",
    )
    .unwrap();

    let workspace = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_sandbox_tier(SandboxTier::Workspace);
    let outside = workspace
        .execute(params("run_command", json!({"program": "echo", "args": ["/etc/passwd"]})))
        .await;
    assert!(!outside.success);
    assert_eq!(outside.error.unwrap().code, "SANDBOX_DENIED");
    let inside = root.join("inside.txt");
    let inside = workspace
        .execute(params("run_command", json!({"program": "echo", "args": [inside.to_string_lossy()]})))
        .await;
    assert!(inside.success, "{:?}", inside.error);
    let sudo = workspace
        .execute(params("run_command", json!({"program": "sudo", "args": ["echo", "x"]})))
        .await;
    assert!(!sudo.success);
    assert_eq!(sudo.error.unwrap().code, "SANDBOX_DENIED");

    let strict = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_sandbox_tier(SandboxTier::Strict);
    let listed = strict
        .execute(params("run_command", json!({"program": "echo", "args": ["ok"]})))
        .await;
    assert!(listed.success, "{:?}", listed.error);
    let unlisted = strict
        .execute(params("run_command", json!({"program": "echo", "args": ["nope"]})))
        .await;
    assert!(!unlisted.success);
    assert_eq!(unlisted.error.unwrap().code, "SANDBOX_DENIED");
    let network = strict
        .execute(params("run_command", json!({"program": "curl", "args": ["https://example.com"]})))
        .await;
    assert!(!network.success);
    assert_eq!(network.error.unwrap().code, "SANDBOX_DENIED");
    let _ = std::fs::remove_dir_all(&root);
}
