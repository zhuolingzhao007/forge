    use super::*;
    use forge_domain::{SnapshotChange, SnapshotChangeKind};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn sanitizes_layerfs_names_and_derives_stable_project_names() {
        assert_eq!(sanitize_name("My Project!!", 30), "my-project");
        assert_eq!(sanitize_name("---", 30), "workspace");
        assert_eq!(sanitize_name("a".repeat(80).as_str(), 12).len(), 12);
        let base = std::env::temp_dir().join(format!("forge-lfs-name-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let a = project_name(&base);
        let b = project_name(&base);
        assert_eq!(a, b);
        assert!(a.len() <= 63 && a.starts_with("forge-"));
        assert!(a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.')));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn parses_layerfs_refusals_and_conflicts() {
        let refusal = parse_refusal(
            r#"{"error":"Conflict","message":"a + b conflict in 1 file(s); nothing changed","conflicts":["/src/a.txt"]}"#,
            "",
        );
        assert!(refusal.is_conflict());
        assert_eq!(refusal.conflicts, vec!["/src/a.txt".to_string()]);
        let err = refusal.to_error("branch merge").to_string();
        assert!(err.contains("Conflict") && err.contains("/src/a.txt"), "err: {err}");

        let not_found = parse_refusal("", r#"{"error":"NotFound","message":"no such project"}"#);
        assert!(not_found.is_not_found());
    }

    #[test]
    fn filters_mtime_and_git_entries_from_commit_diffs() {
        let items = vec![
            json!({"path":"/.git","change":"mtime"}),
            json!({"path":"/.git/index","change":"modified"}),
            json!({"path":"/src","change":"mtime"}),
            json!({"path":"/src/a.txt","change":"modified"}),
            json!({"path":"/src/a.txt","change":"added"}),
            json!({"path":"/src/new.txt","change":"added"}),
            json!({"path":"/src/old.txt","change":"deleted"}),
        ];
        let entries = filter_diff_items(&items);
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["src/a.txt", "src/new.txt", "src/old.txt"]);
        assert_eq!(entries[0].change, "modified");
    }

    #[test]
    fn builds_sync_plan_with_text_binary_and_deletes_but_skips_git() {
        let root = std::env::temp_dir().join(format!("forge-lfs-sync-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.txt"), "hello").unwrap();
        std::fs::write(root.join("src/bin.dat"), [0u8, 159, 146, 150]).unwrap();
        let changes = vec![
            SnapshotChange {
                path: "src/a.txt".into(),
                kind: SnapshotChangeKind::Modified,
                before: None,
                after: None,
                before_size: None,
                after_size: None,
                before_mode: None,
                after_mode: None,
            },
            SnapshotChange {
                path: "src/bin.dat".into(),
                kind: SnapshotChangeKind::Created,
                before: None,
                after: None,
                before_size: None,
                after_size: None,
                before_mode: None,
                after_mode: None,
            },
            SnapshotChange {
                path: "src/old.txt".into(),
                kind: SnapshotChangeKind::Deleted,
                before: None,
                after: None,
                before_size: None,
                after_size: None,
                before_mode: None,
                after_mode: None,
            },
            SnapshotChange {
                path: ".git/HEAD".into(),
                kind: SnapshotChangeKind::Modified,
                before: None,
                after: None,
                before_size: None,
                after_size: None,
                before_mode: None,
                after_mode: None,
            },
        ];
        let plan = sync_plan_for_changes(&root, &changes).unwrap();
        assert_eq!(plan.ops.len(), 1);
        assert_eq!(plan.ops[0]["path"], "/src/a.txt");
        assert_eq!(plan.ops[0]["content"], "hello");
        assert_eq!(plan.binaries.len(), 1);
        assert_eq!(plan.binaries[0].0, "/src/bin.dat");
        assert_eq!(plan.deletes, vec!["/src/old.txt".to_string()]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn fake_cli_json_and_refusal_parsing() {
        let dir = std::env::temp_dir().join(format!("forge-lfs-fake-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("layerfs");
        std::fs::write(
            &fake,
            "#!/bin/sh\ncase \"$*\" in\n  *\"fail\"*) echo '{\"error\":\"Conflict\",\"message\":\"boom\",\"conflicts\":[\"/x\"]}' >&2; exit 125;;\n  *\"unmount\"*) exit 0;;\n  *) echo '{\"ok\":true,\"commit\":\"abc123\"}';;\nesac\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = LayerFsConfig {
            bin: fake,
            root: dir.join("root"),
            caller: "forge_test".into(),
            store: "forge".into(),
        };
        let client = LayerFsClient::new(cfg);
        let ok = client.run(&["branch", "get", "forge/p", "main", "--json"]).await.unwrap();
        assert_eq!(ok["commit"], "abc123");
        let empty = client.run(&["workspace", "unmount", "host:x", "--json"]).await.unwrap();
        assert_eq!(empty, json!({}));
        let err = client.run(&["branch", "merge", "forge/p", "fail", "--json"]).await.unwrap_err();
        assert!(err.is_conflict());
        assert_eq!(err.conflicts, vec!["/x".to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn test_layerfs_bin() -> Option<PathBuf> {
        std::env::var_os("FORGE_LAYERFS_BIN")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| find_on_path("layerfs"))
    }

    async fn stop_daemon(cfg: &LayerFsConfig) {
        let _ = Command::new(&cfg.bin)
            .args(["machine", "stop", "macos-host", "--force", "--json"])
            .env("LAYERFS_ROOT", &cfg.root)
            .env("LAYERFS_CALLER", &cfg.caller)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }

    /// Real end-to-end LayerFS run (skipped when the layerfs binary is not installed).
    #[tokio::test]
    async fn layerfs_run_e2e_branches_merge_conflict_sync_and_copy_back() {
        let Some(bin) = test_layerfs_bin() else {
            eprintln!("skipping layerfs e2e: layerfs binary not found (set FORGE_LAYERFS_BIN)");
            return;
        };
        let base = std::env::temp_dir().join(format!("forge-lfs-e2e-{}", uuid::Uuid::new_v4()));
        let data = base.join("data");
        let repo = base.join("repo");
        std::fs::create_dir_all(data.join("objects")).unwrap();
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.txt"), "v1").unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap();
            assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]);

        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let cfg = LayerFsConfig {
            bin: bin.clone(),
            root: data.join("layerfs"),
            caller: "forge_test".into(),
            store: "forge".into(),
        };

        // Run 1: parallel task branches, merge, copy back.
        let run = LayerFsRun::start(cfg.clone(), storage.clone(), &data, "p1", &repo, "run-e2e-1")
            .await
            .expect("start layerfs run");
        let ws_a = run.fork_task("task-a", "a").await.expect("fork task a");
        assert!(!ws_a.path.join(".git").exists(), "LayerFS workspaces hide .git");
        std::fs::write(ws_a.path.join("src/a.txt"), "a-change").unwrap();
        std::fs::write(ws_a.path.join("src/new.txt"), "new").unwrap();
        let commit = run.commit_task(&ws_a, "task a").await.expect("commit task a");
        assert!(!commit.unchanged);
        let changed = run.task_changed_paths(&ws_a).await.expect("task diff");
        assert!(changed.contains(&"src/a.txt".to_string()), "changed: {changed:?}");
        assert!(changed.contains(&"src/new.txt".to_string()), "changed: {changed:?}");
        run.merge_task(&ws_a, "merge a").await.expect("merge a");

        let ws_b = run.fork_task("task-b", "b").await.expect("fork task b");
        assert_eq!(std::fs::read_to_string(ws_b.path.join("src/a.txt")).unwrap(), "a-change");
        std::fs::write(ws_b.path.join("src/b.txt"), "b-file").unwrap();
        run.commit_task(&ws_b, "task b").await.expect("commit task b");
        run.merge_task(&ws_b, "merge b").await.expect("merge b");
        let summary = run.finish().await.expect("finish run");
        assert!(summary.published_commit.is_some());
        assert!(summary.changed_paths.contains(&"src/b.txt".to_string()));
        assert_eq!(std::fs::read_to_string(repo.join("src/a.txt")).unwrap(), "a-change");
        assert_eq!(std::fs::read_to_string(repo.join("src/new.txt")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(repo.join("src/b.txt")).unwrap(), "b-file");

        // External edit before run 2 must be synced into LayerFS main.
        std::fs::write(repo.join("src/a.txt"), "v2-external").unwrap();
        let run2 = LayerFsRun::start(cfg.clone(), storage.clone(), &data, "p1", &repo, "run-e2e-2")
            .await
            .expect("start second run");
        let ws_x = run2.fork_task("task-x", "x").await.expect("fork x");
        assert_eq!(std::fs::read_to_string(ws_x.path.join("src/a.txt")).unwrap(), "v2-external");
        std::fs::write(ws_x.path.join("src/a.txt"), "x-change").unwrap();
        run2.commit_task(&ws_x, "x").await.expect("commit x");
        let ws_y = run2.fork_task("task-y", "y").await.expect("fork y");
        std::fs::write(ws_y.path.join("src/a.txt"), "y-change").unwrap();
        run2.commit_task(&ws_y, "y").await.expect("commit y");
        run2.merge_task(&ws_x, "merge x").await.expect("merge x");
        let err = run2.merge_task(&ws_y, "merge y").await.expect_err("conflicting merge must fail");
        let msg = err.to_string();
        assert!(msg.contains("conflict") || msg.contains("Conflict"), "unexpected error: {msg}");
        assert!(msg.contains("src/a.txt"), "unexpected error: {msg}");
        run2.abort_task(&ws_y).await;
        let summary2 = run2.finish().await.expect("finish run 2");
        assert!(summary2.changed_paths.contains(&"src/a.txt".to_string()));
        assert_eq!(std::fs::read_to_string(repo.join("src/a.txt")).unwrap(), "x-change");
        assert_eq!(std::fs::read_to_string(repo.join("src/b.txt")).unwrap(), "b-file");

        // Single-run worktree replacement: export the branch to a kept folder without touching the workspace.
        let run3 = LayerFsRun::start(cfg.clone(), storage.clone(), &data, "p1", &repo, "run-e2e-3")
            .await
            .expect("start export run");
        let ws_z = run3.fork_task("task-z", "z").await.expect("fork z");
        std::fs::write(ws_z.path.join("src/z.txt"), "z-file").unwrap();
        run3.commit_task(&ws_z, "z").await.expect("commit z");
        let export_dir = base.join("exported");
        run3.export_kept(&ws_z, &export_dir).await.expect("export kept");
        assert_eq!(std::fs::read_to_string(export_dir.join("src/z.txt")).unwrap(), "z-file");
        assert!(!repo.join("src/z.txt").exists(), "export_kept must not copy back to the workspace");

        stop_daemon(&cfg).await;
        let _ = std::fs::remove_dir_all(base);
    }
