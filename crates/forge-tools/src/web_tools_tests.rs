use super::*;

fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
    forge_protocol::tools::ToolExecuteParams {
        session_id: "s".into(),
        invocation_id: "i".into(),
        tool_call_id: "c".into(),
        name: name.into(),
        arguments: args,
    }
}

#[test]
fn web_helpers_encode_and_parse_results() {
    assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
    assert_eq!(base64_encode(b""), "");
    let sample = json!({
        "Heading": "Rust",
        "AbstractText": "Rust is a programming language.",
        "AbstractURL": "https://www.rust-lang.org/",
        "Answer": "A language",
        "RelatedTopics": [
            {"Text": "Cargo - package manager", "FirstURL": "https://doc.rust-lang.org/cargo/"},
            {"Topics": [{"Text": "Rust Book", "FirstURL": "https://doc.rust-lang.org/book/"}]},
            {"Text": "category without url"}
        ]
    });
    let results = parse_duckduckgo(&sample, 6);
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["title"], "Rust");
    assert_eq!(results[1]["url"], "https://doc.rust-lang.org/cargo/");
    assert_eq!(results[2]["title"], "Rust Book");
    assert_eq!(parse_png_size(b"not png"), None);
}

#[tokio::test]
async fn web_tools_respect_policy_sandbox_and_path_validation() {
    let root = std::env::temp_dir().join(format!("forge-web-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let denied = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
    let result = denied
        .execute(params("web_search", json!({"query": "rust"})))
        .await;
    assert!(!result.success);
    assert_eq!(result.error.unwrap().code, "PERMISSION_DENIED");
    let screenshot = denied
        .execute(params("screenshot", json!({"path": "../escape.png"})))
        .await;
    assert!(!screenshot.success);

    let strict = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_sandbox_tier(SandboxTier::Strict);
    let blocked = strict
        .execute(params("web_search", json!({"query": "rust"})))
        .await;
    assert!(!blocked.success);
    assert_eq!(blocked.error.unwrap().code, "SANDBOX_DENIED");

    let allow = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let bad_path = allow
        .execute(params("screenshot", json!({"path": "notes.txt"})))
        .await;
    assert!(!bad_path.success);
    let _ = std::fs::remove_dir_all(&root);
}
