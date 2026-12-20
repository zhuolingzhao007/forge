    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-codegraph-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn context_and_impact_find_definition_consumers_and_tests() {
        let root = temp_root("context");
        write(
            &root,
            "src/orders.ts",
            "export function OrdersSheet(props: Props) {\n  return render(props);\n}\n\nexport function loadOrders() {\n  return [];\n}\n",
        );
        write(
            &root,
            "src/screen.ts",
            "import { OrdersSheet } from './orders';\n\nexport function Screen() {\n  return OrdersSheet({});\n}\n",
        );
        write(
            &root,
            "src/orders.test.ts",
            "import { OrdersSheet } from './orders';\ntest('renders', () => {\n  OrdersSheet({});\n});\n",
        );
        let provider = LocalCodeGraphProvider::new();
        let found = provider.search(&root, "Orders", 10).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "OrdersSheet");
        assert_eq!(found[0].kind, "function");

        let context = provider
            .context(
                &root,
                &GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 2, max_tokens: None },
            )
            .unwrap();
        assert!(context.definition.contains("return render(props);"));
        assert!(context.signature.contains("OrdersSheet"));
        assert!(context.consumers.iter().any(|r| r.path == "src/screen.ts"));
        assert!(context.tests.iter().any(|r| r.path == "src/orders.test.ts"));
        assert!(context.related_symbols.contains(&"loadOrders".to_string()));

        let impact = provider.impact(&root, "OrdersSheet", 2).unwrap();
        assert!(impact.affected_files.iter().any(|f| f.path == "src/screen.ts" && f.distance == 1));
        assert!(impact.tests.contains(&"src/orders.test.ts".to_string()));

        let missing = provider
            .context(&root, &GraphContextRequest { symbol: "NoSuchSymbol".into(), include: vec![], depth: 1, max_tokens: None })
            .unwrap_err();
        assert!(missing.to_string().contains("symbol not found"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn multiline_block_and_max_tokens_truncation_are_bounded() {
        let root = temp_root("blocks");
        let body = (0..120)
            .map(|i| format!("    let value_{i} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        write(
            &root,
            "src/lib.rs",
            &format!("pub fn big() {{\n{body}\n}}\n\nfn caller() {{\n    big();\n}}\n"),
        );
        let provider = LocalCodeGraphProvider::new();
        let context = provider
            .context(
                &root,
                &GraphContextRequest { symbol: "big".into(), include: vec![], depth: 1, max_tokens: Some(50) },
            )
            .unwrap();
        assert!(context.symbol.end_line >= 122);
        assert!(context.truncated);
        assert!(context.definition.chars().count() < 500);
        assert!(context.consumers.iter().any(|r| r.path == "src/lib.rs" && r.snippet.contains("big()")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn provider_descriptor_and_capabilities_are_explicit() {
        let provider = LocalCodeGraphProvider::new();
        assert_eq!(provider.descriptor().id, "local");
        let caps = provider.capabilities();
        assert!(caps.symbols && caps.references && caps.impact && caps.tests);
        assert!(!caps.incremental, "local provider must not claim incremental indexing");
    }
