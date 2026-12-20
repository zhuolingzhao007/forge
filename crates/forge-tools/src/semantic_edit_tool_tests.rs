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

    #[tokio::test]
    async fn replace_symbol_body_enforces_hash_and_updates_only_the_body() {
        let root = std::env::temp_dir().join(format!(
            "forge-tools-symedit-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/orders.ts"),
            "export function OrdersSheet(props: Props) {\n  return 1;\n}\n\nexport function Other() { return 2; }\n",
        )
        .unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let read = gateway.execute(params("read_file", json!({"path": "src/orders.ts"}))).await;
        assert!(read.success);
        let hash = read.metadata["sha256"].as_str().unwrap().to_string();
        let edited = gateway
            .execute(params(
                "replace_symbol_body",
                json!({"path": "src/orders.ts", "symbol": "OrdersSheet", "body": "\n  return props ? 3 : 4;\n", "expected_hash": hash}),
            ))
            .await;
        assert!(edited.success, "error: {:?}", edited.error);
        assert_eq!(edited.metadata["symbol"], "OrdersSheet");
        let text = std::fs::read_to_string(root.join("src/orders.ts")).unwrap();
        assert!(text.contains("export function OrdersSheet(props: Props) {\n  return props ? 3 : 4;\n}"));
        assert!(text.contains("export function Other() { return 2; }"));
        // stale hash is rejected
        let stale = gateway
            .execute(params(
                "replace_symbol_body",
                json!({"path": "src/orders.ts", "symbol": "OrdersSheet", "body": "return 9;", "expected_hash": hash}),
            ))
            .await;
        assert!(!stale.success);
        assert_eq!(stale.error.unwrap().code, "EDIT_CONFLICT");
        let missing = gateway
            .execute(params(
                "replace_symbol_body",
                json!({"path": "src/orders.ts", "symbol": "Nope", "body": "return 9;", "expected_hash": edited.metadata["sha256"]}),
            ))
            .await;
        assert!(!missing.success);
        assert_eq!(missing.error.unwrap().code, "SYMBOL_NOT_FOUND");
        let _ = std::fs::remove_dir_all(root);
    }
