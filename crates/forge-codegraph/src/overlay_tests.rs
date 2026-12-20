    use super::*;

    fn snapshot() -> GraphFileSnapshot {
        GraphFileSnapshot::from_texts(BTreeMap::from([
            (
                "src/orders.ts".to_string(),
                "export function OrdersSheet(props: Props) {\n  return 1;\n}\n".to_string(),
            ),
            (
                "src/screen.ts".to_string(),
                "import { OrdersSheet } from './orders';\nexport function Screen() {\n  return OrdersSheet({});\n}\n".to_string(),
            ),
            (
                "src/orders.test.ts".to_string(),
                "import { OrdersSheet } from './orders';\ntest('renders', () => {\n  OrdersSheet({});\n});\n".to_string(),
            ),
        ]))
    }

    #[test]
    fn overlay_updates_consumers_without_touching_base_snapshot() {
        let base = snapshot();
        let mut changes = BTreeMap::new();
        changes.insert(
            "src/screen.ts".to_string(),
            "import { OrdersSheet } from './orders';\nexport function Screen() {\n  return OrdersSheet({});\n}\nexport function Extra() {\n  return OrdersSheet({});\n}\n".to_string(),
        );
        let overlay = GraphOverlay::build(base.clone(), &changes, &BTreeSet::new()).unwrap();
        assert_eq!(overlay.freshness, GraphFreshness::Current);
        assert!(overlay.api_changes.iter().all(|c| c.kind == "added"));
        assert!(overlay.invalidated_consumers.is_empty());
        assert_eq!(overlay.modified.len(), 1);
        let ctx = overlay
            .context(&GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 1, max_tokens: None })
            .unwrap();
        assert_eq!(ctx.freshness, "current");
        assert!(ctx.consumers.iter().any(|r| r.path == "src/screen.ts"));
        let symbols = overlay.symbols_in_file("src/screen.ts").unwrap();
        assert!(symbols.iter().any(|s| s.name == "Extra"));
        // base snapshot is immutable
        assert!(!base.files["src/screen.ts"].contains("Extra"));
    }

    #[test]
    fn public_api_change_marks_consumers_invalidated_and_delete_hides_symbols() {
        let base = snapshot();
        let mut changes = BTreeMap::new();
        changes.insert(
            "src/orders.ts".to_string(),
            "export function OrdersSheet(props: Props, force: boolean) {\n  return 1;\n}\n".to_string(),
        );
        let overlay = GraphOverlay::build(base.clone(), &changes, &BTreeSet::new()).unwrap();
        assert_eq!(overlay.freshness, GraphFreshness::PartiallyStale);
        assert!(overlay.api_changes.iter().any(|c| c.symbol == "OrdersSheet" && c.kind == "signature_changed"));
        assert!(overlay.invalidated_consumers.iter().any(|c| c.path == "src/screen.ts" && c.changed_symbol == "OrdersSheet"));
        assert!(overlay.invalidated_consumers.iter().any(|c| c.path == "src/orders.test.ts"));
        assert!(!overlay.metadata().incomplete_reasons.is_empty());
        let ctx = overlay
            .context(&GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 1, max_tokens: None })
            .unwrap();
        assert!(ctx.signature.contains("force: boolean"));
        assert_eq!(ctx.freshness, "partially_stale");

        let mut deleted = BTreeSet::new();
        deleted.insert("src/orders.ts".to_string());
        let overlay = GraphOverlay::build(base, &BTreeMap::new(), &deleted).unwrap();
        assert!(overlay.api_changes.iter().any(|c| c.kind == "file_deleted" && c.symbol == "OrdersSheet"));
        assert!(overlay.invalidated_consumers.iter().any(|c| c.path == "src/screen.ts"));
        assert!(overlay.search("OrdersSheet", 10).unwrap().iter().all(|s| s.path != "src/orders.ts"));
        assert!(overlay
            .context(&GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 1, max_tokens: None })
            .is_err());
    }

    #[test]
    fn fragment_public_api_fingerprint_is_stable_and_changes_with_signature() {
        let a = build_fragment("src/orders.ts", "export function OrdersSheet(props: Props) { return 1; }\n").unwrap();
        let b = build_fragment("src/orders.ts", "export function OrdersSheet(props: Props) { return 2; }\n").unwrap();
        let c = build_fragment("src/orders.ts", "export function OrdersSheet(props: Props, x: number) { return 2; }\n").unwrap();
        assert_eq!(a.public_api_fingerprint, b.public_api_fingerprint);
        assert_ne!(a.public_api_fingerprint, c.public_api_fingerprint);
        assert_ne!(a.content_hash, b.content_hash);
    }
