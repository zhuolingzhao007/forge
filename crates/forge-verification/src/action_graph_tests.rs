    use super::*;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-actions-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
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
    fn test_impact_priority_and_unknown_expansion() {
        let root = temp_dir("impact");
        write(&root, "app/src/orders.ts", "export function OrdersSheet() { return 1; }\n");
        write(&root, "app/orders.test.tsx", "import { OrdersSheet } from './src/orders'; OrdersSheet();\n");
        write(&root, "ext/sanguo-core/src/lib.rs", "pub fn start_game() {}\n");
        write(&root, "ext/sanguo-core/Cargo.toml", "[package]\nname='sanguo-core'\n");
        write(&root, "ext/other/src/lib.rs", "pub fn other() {}\n");
        write(
            &root,
            ".agent/project.toml",
            r#"
[[test_targets]]
id = "orders-unit"
program = "sh"
args = ["-c", "true"]
paths = ["app/src/orders.ts"]
test_paths = ["app/orders.test.tsx"]

[[test_targets]]
id = "orders-naming"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/src/orders.test.ts"]

[[test_targets]]
id = "sanguo-core"
program = "cargo"
args = ["test", "--manifest-path", "ext/sanguo-core/Cargo.toml"]
manifest = "ext/sanguo-core/Cargo.toml"

[[test_targets]]
id = "ui-other"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/ui.test.tsx"]
"#,
        );
        // explicit mapping wins over naming convention for orders-unit
        let plan = plan_test_impact(&root, &["app/src/orders.ts".into(), "ext/sanguo-core/src/lib.rs".into()]).unwrap();
        let orders = plan.selected.iter().find(|s| s.target.id == "orders-unit").expect("orders-unit selected");
        assert_eq!(orders.source, TestImpactSource::ExplicitProjectMapping);
        let naming = plan.selected.iter().find(|s| s.target.id == "orders-naming").expect("naming target selected");
        assert_eq!(naming.source, TestImpactSource::NamingConvention);
        let core = plan.selected.iter().find(|s| s.target.id == "sanguo-core").expect("manifest target selected");
        assert_eq!(core.source, TestImpactSource::CompilerBuild);
        assert!(!plan.expand_all);

        // codegraph references map orders.ts symbol to orders.test.tsx even without explicit path glob
        let root2 = temp_dir("impact-cg");
        write(&root2, "app/src/orders.ts", "export function OrdersSheet() { return 1; }\n");
        write(&root2, "app/src/orders.test.ts", "import { OrdersSheet } from './orders'; OrdersSheet();\n");
        write(
            &root2,
            ".agent/project.toml",
            r#"
[[test_targets]]
id = "cg-target"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/src/orders.test.ts"]

[[test_targets]]
id = "unrelated"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/unrelated.test.ts"]
"#,
        );
        let cg = plan_test_impact(&root2, &["app/src/orders.ts".into()]).unwrap();
        let hit = cg.selected.iter().find(|s| s.target.id == "cg-target").expect("codegraph target selected");
        assert_eq!(hit.source, TestImpactSource::CodeGraph);
        assert!(!cg.selected.iter().any(|s| s.target.id == "unrelated"));

        let graph = Arc::new(forge_codegraph::IndexedCodeGraphProvider::new(root2.clone(), root2.join(".forge")));
        graph.refresh(false, |_| true).unwrap();
        let engine = VerificationEngine::new(None).with_codegraph(graph.clone());
        let changed = ["app/src/orders.ts".into()];
        let plan = engine.plan(&root2, VerificationLevel::L2, &changed).unwrap();
        assert_eq!(plan.checks.len(), 1);
        assert_eq!(plan.checks[0].id, "test-target:cg-target");
        assert!(plan.rationale.iter().any(|s| s.contains("codegraph references")));
        let mixed = [changed[0].clone(), "deleted.rs".into()];
        assert!(plan_action_graph(&engine, &root2, VerificationLevel::L2, &mixed, None).unwrap().test_impact.expand_all);
        graph.invalidate(&changed);
        let stale = plan_action_graph(&engine, &root2, VerificationLevel::L2, &changed, None).unwrap();
        assert!(stale.test_impact.expand_all);
        assert_eq!(stale.test_impact.selected.len(), 2);

        // unknown changed path expands to all declared targets
        let expanded = plan_test_impact(&root2, &["docs/readme.md".into()]).unwrap();
        assert!(expanded.expand_all);
        assert_eq!(expanded.selected.len(), 2);
        assert!(expanded.selected.iter().all(|s| s.source == TestImpactSource::ExpandAll));
        assert!(expanded.unknown_reason.is_some());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn action_graph_keys_cover_snapshot_env_and_arguments() {
        let root = temp_dir("graph");
        write(&root, "src/lib.rs", "pub fn a() {}\n");
        write(
            &root,
            ".agent/project.toml",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "echo check"]
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo unit"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let first = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        let second = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.nodes.len(), 2);
        let unit = first.nodes.iter().find(|n| n.kind == EngineeringActionKind::Test).unwrap();
        let check = first.nodes.iter().find(|n| n.kind == EngineeringActionKind::Check).unwrap();
        assert!(unit.depends_on.contains(&check.id));
        assert!(unit.fingerprint.inputs_hash != check.fingerprint.inputs_hash || unit.fingerprint.value != check.fingerprint.value);

        // snapshot change produces different action keys and invalidates evidence
        let new_snapshot = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-2")).unwrap();
        assert_ne!(new_snapshot.id, first.id);
        let old_stamp = first.evidence_stamp("api-1");
        let new_stamp = new_snapshot.evidence_stamp("api-1");
        let reasons = invalidation_reasons(&old_stamp, &new_stamp);
        assert!(reasons.contains(&EvidenceInvalidationReason::SnapshotChanged));
        assert!(reasons.contains(&EvidenceInvalidationReason::ActionKeysChanged));
        assert!(!reasons.contains(&EvidenceInvalidationReason::PublicApiChanged));

        // same snapshot but public API change invalidates evidence
        let api_stamp = new_snapshot.evidence_stamp("api-2");
        let api_reasons = invalidation_reasons(&new_stamp, &api_stamp);
        assert_eq!(api_reasons, vec![EvidenceInvalidationReason::PublicApiChanged]);

        // argument change changes fingerprint even with same snapshot
        write(
            &root,
            ".agent/project.toml",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "echo changed"]
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]
"#,
        );
        let changed_args = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        assert_ne!(changed_args.id, first.id);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn action_graph_executes_caches_and_invalidates_on_input_change() {
        let root = temp_dir("run-cache");
        write(
            &root,
            ".agent/project.toml",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "grep -q ok src/lib.rs"]
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo unit-ok"]
"#,
        );
        write(&root, "src/lib.rs", "ok");
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let engine = VerificationEngine::new(None);
        let plan = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        let first = execute_action_graph(Some(storage.clone()), &root, &plan, None).await.unwrap();
        assert_eq!(first.outcome, "passed", "results: {:?}", first.results);
        assert_eq!(first.cached_count, 0);
        assert_eq!(first.results.len(), 2);

        let second = execute_action_graph(Some(storage.clone()), &root, &plan, None).await.unwrap();
        assert_eq!(second.outcome, "passed");
        assert_eq!(second.cached_count, 2);
        assert!(second.results.iter().all(|r| r.status == "cached"));

        write(&root, "src/lib.rs", "changed");
        let plan2 = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        assert_ne!(plan2.id, plan.id);
        let third = execute_action_graph(Some(storage.clone()), &root, &plan2, None).await.unwrap();
        assert_eq!(third.outcome, "failed");
        assert_eq!(third.cached_count, 0);
        let check = third.results.iter().find(|r| r.node_id == "check").unwrap();
        assert_eq!(check.status, "failed");
        // unit has no dependency on check? It does: Test depends on Check actions, so it is skipped.
        let unit = third.results.iter().find(|r| r.node_id == "unit").unwrap();
        assert_eq!(unit.status, "skipped");
        let _ = std::fs::remove_dir_all(root);
    }
