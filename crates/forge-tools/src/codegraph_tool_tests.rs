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
    async fn codegraph_tools_return_structured_context_and_impact() {
        let root = std::env::temp_dir().join(format!(
            "forge-tools-codegraph-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/orders.ts"),
            "export function OrdersSheet(props: Props) {\n  return props;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/screen.ts"),
            "import { OrdersSheet } from './orders';\nexport function Screen() { return OrdersSheet({}); }\n",
        )
        .unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let result = gateway
            .execute(params("codegraph_context", json!({"symbol": "OrdersSheet"})))
            .await;
        assert!(result.success, "error: {:?}", result.error);
        let text = &result.content[0].text;
        assert!(text.contains("\"definition\""));
        assert!(text.contains("src/screen.ts"));
        assert_eq!(result.metadata["provider"], "local");
        assert_eq!(result.metadata["symbol"], "OrdersSheet");

        let impact = gateway
            .execute(params("codegraph_impact", json!({"symbol": "OrdersSheet", "depth": 2})))
            .await;
        assert!(impact.success, "error: {:?}", impact.error);
        assert!(impact.content[0].text.contains("src/screen.ts"));

        std::fs::write(root.join("src/other.ts"), "export function OrdersSheet() { return 42; }\n").unwrap();
        let exact = gateway.execute(params("codegraph_context",json!({"symbol":"OrdersSheet","path":"src/other.ts","line":1}))).await;
        assert!(exact.success);
        assert!(exact.content[0].text.contains("return 42;"));
        let stale = gateway.execute(params("codegraph_impact",json!({"symbol":"OrdersSheet","path":"src/other.ts","line":5}))).await;
        assert!(!stale.success);
        let missing = gateway
            .execute(params("codegraph_context", json!({"symbol": "MissingSymbol"})))
            .await;
        assert!(!missing.success);
        assert_eq!(missing.error.unwrap().code, "NOT_FOUND");
        let _ = std::fs::remove_dir_all(root);
    }
