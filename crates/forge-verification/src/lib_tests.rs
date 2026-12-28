    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_project(tag: &str, config: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("forge-verify-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join(".agent")).unwrap();
        std::fs::write(dir.join(".agent/project.toml"), config).unwrap();
        dir.canonicalize().unwrap()
    }

    #[tokio::test]
    async fn verification_rejects_cross_workspace_plans_and_separates_cache_keys() {
        let config = "[[commands]]\nid='check'\ncapability='test'\nprogram='sh'\nargs=['-c','pwd']";
        let first = temp_project("workspace-a", config);
        let second = temp_project("workspace-b", config);
        let engine = VerificationEngine::new(Some(Arc::new(Storage::open_in_memory().unwrap())));
        let plan = engine.plan(&first, VerificationLevel::L2, &[]).unwrap();
        engine.execute(&first, &plan, None, None).await.unwrap();
        assert!(engine.execute(&second, &plan, None, None).await.is_err());
        let plan = engine.plan(&second, VerificationLevel::L2, &[]).unwrap();
        let result = engine.execute(&second, &plan, None, None).await.unwrap();
        assert!(!result.cached);
        assert_eq!(result.checks[0].stdout_tail.trim(), second.to_str().unwrap());
        std::fs::write(second.join(".agent/project.toml"), format!("{config}\ncwd='..'")).unwrap();
        assert!(engine.plan(&second, VerificationLevel::L2, &[]).is_err());
        assert!(validate_project_config("[[commands]]\nprogram='cargo'").is_err());
        assert!(validate_project_config("[[verification.rules]]\nname='x'").is_err());
        std::fs::remove_dir_all(first).unwrap();
        std::fs::remove_dir_all(second).unwrap();
    }

    #[tokio::test]
    async fn executes_configured_checks_and_reports_pass() {
        let root = temp_project(
            "pass",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "echo ok"]

[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo tests-pass"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        assert_eq!(plan.checks.len(), 2);
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Passed);
        assert_eq!(result.checks.len(), 2);
        let l1 = engine.plan(&root, VerificationLevel::L1, &[]).unwrap();
        assert_eq!(l1.checks.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn failing_check_makes_result_failed() {
        let root = temp_project(
            "fail",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo boom >&2; exit 3"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &["src/lib.rs".into()]).unwrap();
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Failed);
        assert_eq!(result.checks[0].exit_code, Some(3));
        assert!(result.checks[0].stderr_tail.contains("boom"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn no_commands_is_blocked_not_passed() {
        let root = temp_project("empty", "");
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        assert!(plan.checks.is_empty());
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Blocked);
        let _ = std::fs::remove_dir_all(root);
    }

    fn git_init(root: &Path) {
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").args(args).current_dir(root).output().unwrap();
            assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]);
    }

    #[tokio::test]
    async fn caches_repeat_results_for_unchanged_project_state() {
        let root = temp_project(
            "cache",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo run >> count.txt; echo ok"]
"#,
        );
        std::fs::write(root.join(".gitignore"), "count.txt\n").unwrap();
        git_init(&root);
        let storage = std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap());
        let engine = VerificationEngine::new(Some(storage));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(first.outcome, VerificationOutcome::Passed);
        assert!(!first.cached);
        let second = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(second.outcome, VerificationOutcome::Passed);
        assert!(second.cached);
        let lines = std::fs::read_to_string(root.join("count.txt")).unwrap().lines().count();
        assert_eq!(lines, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn invalidates_cache_when_untracked_file_content_changes() {
        let root = temp_project(
            "untracked",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]
"#,
        );
        git_init(&root);
        let engine = VerificationEngine::new(Some(std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap())));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        std::fs::write(root.join("new-file.txt"), "v1").unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!first.cached);
        let repeat = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(repeat.cached);
        std::fs::write(root.join("new-file.txt"), "v2").unwrap();
        let changed = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!changed.cached);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn invalidates_cache_after_repeated_edits_to_staged_file_before_first_commit() {
        let root = temp_project(
            "unborn",
            "[[commands]]\nid='unit'\ncapability='test'\nprogram='sh'\nargs=['-c','cat a.rs']",
        );
        git_output(&root, &["init", "-q"]).unwrap();
        let file = root.join("a.rs");
        std::fs::write(&file, "initial").unwrap();
        git_output(&root, &["add", "a.rs"]).unwrap();
        let engine = VerificationEngine::new(Some(Arc::new(Storage::open_in_memory().unwrap())));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        std::fs::write(&file, "v1").unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(first.checks[0].stdout_tail, "v1");
        assert!(engine.execute(&root, &plan, None, None).await.unwrap().cached);
        std::fs::write(&file, "v2").unwrap();
        let changed = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!changed.cached);
        assert_eq!(changed.checks[0].stdout_tail, "v2");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn invalidates_cache_when_non_git_workspace_changes() {
        let root = temp_project(
            "nongit",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]
"#,
        );
        std::fs::write(root.join("source.txt"), "v1").unwrap();
        let engine = VerificationEngine::new(Some(std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap())));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!first.cached);
        std::fs::write(root.join("source.txt"), "v2").unwrap();
        let changed = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!changed.cached);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn verification_rules_escalate_level_for_contract_paths() {
        let root = temp_project(
            "rules",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]

[[verification.rules]]
name = "docs"
paths = ["docs/**", "**/*.md"]
minimum_level = 1

[[verification.rules]]
name = "public-contract"
paths = ["contracts/**"]
minimum_level = 4
"#,
        );
        let engine = VerificationEngine::new(None);
        let docs = engine.plan(&root, VerificationLevel::L2, &["docs/readme.md".into()]).unwrap();
        assert_eq!(docs.level, VerificationLevel::L2);
        let contract = engine.plan(&root, VerificationLevel::L2, &["contracts/api.proto".into()]).unwrap();
        assert_eq!(contract.level, VerificationLevel::L4);
        assert!(contract.rationale.iter().any(|r| r.contains("public-contract")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn concurrent_identical_verifications_share_one_job() {
        let root = temp_project(
            "inflight",
            r#"
[[commands]]
id = "slow"
capability = "test"
program = "sh"
args = ["-c", "sleep 0.2; echo run >> count.txt; echo ok"]
"#,
        );
        let engine = std::sync::Arc::new(VerificationEngine::new(None));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let (a, b) = tokio::join!(
            engine.execute(&root, &plan, None, None),
            engine.execute(&root, &plan, None, None),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(a.outcome, VerificationOutcome::Passed);
        assert_eq!(b.outcome, VerificationOutcome::Passed);
        assert!(a.deduplicated ^ b.deduplicated);
        let lines = std::fs::read_to_string(root.join("count.txt")).unwrap().lines().count();
        assert_eq!(lines, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn reuses_passed_check_results_when_plan_changes_without_workspace_changes() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let a_count = std::env::temp_dir().join(format!("forge-verify-a-{}-{nanos}.txt", std::process::id()));
        let b_count = std::env::temp_dir().join(format!("forge-verify-b-{}-{nanos}.txt", std::process::id()));
        let config = format!(
            r#"
[[commands]]
id = "a"
capability = "test"
program = "sh"
args = ["-c", "echo a >> {}; echo ok"]

[[commands]]
id = "b"
capability = "test"
program = "sh"
args = ["-c", "echo b >> {}; echo ok"]
"#,
            a_count.display(),
            b_count.display()
        );
        let root = temp_project("check-cache", &config);
        let storage = std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap());
        let engine = VerificationEngine::new(Some(storage));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        assert_eq!(plan.checks.len(), 2);
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(first.outcome, VerificationOutcome::Passed);
        assert!(!first.cached);
        assert!(first.feedback.as_ref().unwrap().diagnostics.is_empty());

        let mut subset = plan.clone();
        subset.id = "subset".into();
        subset.checks.retain(|c| c.id == "a");
        subset.revision = "subset-revision".into();
        let second = engine.execute(&root, &subset, None, None).await.unwrap();
        assert_eq!(second.outcome, VerificationOutcome::Passed);
        assert!(second.cached, "the single remaining check comes from the check cache");
        assert!(second.checks[0].cached);
        assert_eq!(std::fs::read_to_string(&a_count).unwrap().lines().count(), 1);
        assert_eq!(std::fs::read_to_string(&b_count).unwrap().lines().count(), 1);
        let _ = std::fs::remove_file(&a_count);
        let _ = std::fs::remove_file(&b_count);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn failed_verification_includes_aggregated_feedback() {
        let root = temp_project(
            "feedback",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo 'error: boom at src/main.rs:7' >&2; exit 1"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Failed);
        let feedback = result.feedback.unwrap();
        assert_eq!(feedback.failed_checks, vec!["unit"]);
        assert!(feedback.diagnostics.iter().any(|d| d.message.contains("boom")));
        assert!(feedback.format_for_prompt().contains("unit"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn model_check_commands_run_at_l4_and_l5_only() {
        let root = temp_project(
            "model-check",
            r#"
[[commands]]
id = "model-check-inv"
capability = "model-check"
program = "sh"
args = ["-c", "echo invariant-holds"]
"#,
        );
        let engine = VerificationEngine::new(None);
        assert!(engine.plan(&root, VerificationLevel::L3, &[]).unwrap().checks.is_empty());
        let l4 = engine.plan(&root, VerificationLevel::L4, &[]).unwrap();
        assert_eq!(l4.checks.len(), 1);
        assert_eq!(l4.checks[0].kind, "model-check");
        let l5 = engine.plan(&root, VerificationLevel::L5, &[]).unwrap();
        let result = engine.execute(&root, &l5, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Passed);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cargo_workspace_plan_scopes_to_affected_crate_and_deduplicates_check() {
        let dir = std::env::temp_dir().join(format!(
            "forge-verify-scoped-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        std::fs::create_dir_all(dir.join("crates/alpha/src")).unwrap();
        std::fs::create_dir_all(dir.join("crates/beta/src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\nresolver = \"2\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("crates/alpha/Cargo.toml"),
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("crates/alpha/src/lib.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
        std::fs::write(
            dir.join("crates/beta/Cargo.toml"),
            "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("crates/beta/src/lib.rs"), "pub fn b() -> i32 { 2 }\n").unwrap();

        let engine = VerificationEngine::new(None);
        let scoped = engine
            .plan(&dir, VerificationLevel::L2, &["crates/alpha/src/lib.rs".into()])
            .unwrap();
        // L2 for a single workspace crate should emit ONLY scoped `cargo test -p alpha` (deduping redundant `cargo check`).
        assert_eq!(scoped.checks.len(), 1, "expected 1 deduped check: {:?}", scoped.checks);
        assert_eq!(scoped.checks[0].program, "cargo");
        assert_eq!(scoped.checks[0].args, vec!["test", "-p", "alpha"]);

        // Empty changed list falls back to workspace-wide `cargo test` (still deduping redundant `cargo check`).
        let full = engine.plan(&dir, VerificationLevel::L2, &[]).unwrap();
        assert_eq!(full.checks.len(), 1);
        assert_eq!(full.checks[0].args, vec!["test"]);

        // Editing root Cargo.toml falls back to workspace-wide `cargo test`.
        let root_change = engine
            .plan(&dir, VerificationLevel::L2, &["Cargo.toml".into()])
            .unwrap();
        assert_eq!(root_change.checks.len(), 1);
        assert_eq!(root_change.checks[0].args, vec!["test"]);
        let _ = std::fs::remove_dir_all(dir);
    }
