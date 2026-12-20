    use super::*;

    fn params(args: Value) -> forge_protocol::tools::ToolExecuteParams {
        forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: "c".into(),
            name: "engineering_context".into(),
            arguments: args,
        }
    }

    #[tokio::test]
    async fn engineering_context_returns_aggregated_graph_context_with_metadata() {
        let root = std::env::temp_dir().join(format!(
            "forge-tools-engctx-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/orders.ts"), "export function OrdersSheet() {\n  return 1;\n}\n").unwrap();
        std::fs::write(root.join("src/screen.ts"), "import { OrdersSheet } from './orders';\nexport function Screen() { return OrdersSheet(); }\n").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let result = gateway
            .execute(params(json!({"symbols": ["OrdersSheet", "MissingSymbol"], "objective": "wire orders", "max_tokens": 800})))
            .await;
        assert!(result.success, "error: {:?}", result.error);
        let text = &result.content[0].text;
        assert!(text.contains("\"freshness\": \"current\""));
        assert!(text.contains("src/screen.ts"));
        assert!(text.contains("MissingSymbol"));
        assert!(text.contains("\"objective\": \"wire orders\""));
        assert!(result.metadata["symbolsNotFound"] == 1);
        assert!(result.metadata["freshness"] == "current");
        let _ = std::fs::remove_dir_all(root);
    }
