    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-codegraph-svc-{tag}-{}-{}",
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
    fn engineering_context_aggregates_symbols_and_reports_missing_and_metadata() {
        let root = temp_root("ctx");
        write(&root, "src/orders.ts", "export function OrdersSheet() {\n  return 1;\n}\n");
        write(&root, "src/screen.ts", "import { OrdersSheet } from './orders';\nexport function Screen() {\n  return OrdersSheet();\n}\n");
        let service = EngineeringGraphService::local();
        let result = service
            .context(&root, &["OrdersSheet".into(), "MissingThing".into()], 2, Some(400))
            .unwrap();
        assert_eq!(result.results.len(), 1);
        assert_eq!(result.results[0].symbol.name, "OrdersSheet");
        assert_eq!(result.symbols_not_found, vec!["MissingThing".to_string()]);
        assert_eq!(result.metadata.providers, vec!["local".to_string()]);
        assert_eq!(result.metadata.freshness, GraphFreshness::Current);
        assert!(!result.metadata.incomplete_reasons.is_empty());
        // stable_key is line-independent
        assert_eq!(result.results[0].symbol.stable_key, "src/orders.ts::function::OrdersSheet");

        let queries = [
            EngineeringQuery::FindSymbol { query: "Orders".into(), limit: Some(10) },
            EngineeringQuery::Definition { symbol: "OrdersSheet".into() },
            EngineeringQuery::References { symbol: "OrdersSheet".into() },
            EngineeringQuery::RelatedTests { symbol: "OrdersSheet".into() },
            EngineeringQuery::Impact { symbol: "OrdersSheet".into(), depth: Some(1) },
            EngineeringQuery::Context { symbols: vec!["OrdersSheet".into()], include: vec![], depth: Some(1), max_tokens: Some(600) },
        ];
        for query in queries {
            let result = service.query(&root, &query).unwrap();
            let json = serde_json::to_string(&result).unwrap();
            assert!(json.contains("\"freshness\":\"current\""), "{json}");
            assert!(json.contains("\"providers\":[\"local\"]"), "{json}");
        }
        let refs = service.query(&root, &EngineeringQuery::References { symbol: "OrdersSheet".into() }).unwrap();
        match refs {
            EngineeringQueryResult::References { consumers, .. } => {
                assert!(consumers.iter().any(|r| r.path == "src/screen.ts"));
            }
            other => panic!("unexpected {other:?}"),
        }

        let explore = service
            .explore(
                &root,
                &ExploreRequest { files: vec!["src/orders.ts".into()], symbols: vec![], include: vec![], depth: 1, max_tokens: Some(500) },
            )
            .unwrap();
        assert!(explore.results.iter().any(|c| c.symbol.name == "OrdersSheet"));
        let _ = std::fs::remove_dir_all(root);
    }
