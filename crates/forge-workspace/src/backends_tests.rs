    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-backends-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(dir.join("repo/src")).unwrap();
        std::fs::write(dir.join("repo/src/a.txt"), "alpha").unwrap();
        std::fs::write(dir.join("repo/src/b.txt"), "beta").unwrap();
        dir
    }

    async fn init_git(repo: &Path) {
        for args in [
            vec!["init", "-q"],
            vec!["add", "."],
            vec!["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"],
        ] {
            let status = Command::new("git").args(&args).current_dir(repo).status().await.unwrap();
            assert!(status.success(), "git {args:?} failed");
        }
    }

    async fn assert_fixture_contract(backend: Box<dyn WorkspaceBackend>, tag: &str, git: bool) {
        let base_dir = temp_base(tag);
        let repo = base_dir.join("repo");
        if git {
            init_git(&repo).await;
        }
        let base = backend
            .create_base(&repo, &BaseSnapshotOptions::default())
            .await
            .unwrap();
        assert_eq!(base.manifest.get("src/a.txt").map(|s| s.len()), Some(64));
        let dest = base_dir.join("fork");
        let handle = backend.fork(&base, &dest).await.unwrap();
        assert_eq!(std::fs::read_to_string(handle.root.join("src/a.txt")).unwrap(), "alpha");
        assert_eq!(std::fs::read_to_string(handle.root.join("src/b.txt")).unwrap(), "beta");

        // independent modifications inside the fork
        std::fs::write(handle.root.join("src/a.txt"), "alpha changed").unwrap();
        std::fs::write(handle.root.join("src/new.txt"), "new").unwrap();
        std::fs::remove_file(handle.root.join("src/b.txt")).unwrap();
        let diff = backend.diff(&handle).await.unwrap();
        assert_eq!(diff.changes.len(), 3, "{:?}", diff.changes);
        assert!(diff.changes.iter().any(|c| matches!(c, WorkspaceChange::Modified { path, .. } if path == "src/a.txt")));
        assert!(diff.changes.iter().any(|c| matches!(c, WorkspaceChange::Created { path, .. } if path == "src/new.txt")));
        assert!(diff.changes.iter().any(|c| matches!(c, WorkspaceChange::Deleted { path, .. } if path == "src/b.txt")));
        let snapshot = backend.checkpoint(&handle).await.unwrap();
        assert!(snapshot.manifest.contains_key("src/new.txt"));
        assert!(!snapshot.manifest.contains_key("src/b.txt"));

        // isolated backends leave their source workspace untouched
        if backend.id() != "shared" {
            assert_eq!(std::fs::read_to_string(repo.join("src/a.txt")).unwrap(), "alpha");
            assert!(repo.join("src/b.txt").exists());
        }

        let root_path = handle.root.clone();
        backend.release(handle).await.unwrap();
        if backend.id() == "shared" {
            assert!(root_path.exists());
            // restore shared fixture so we can remove it
            std::fs::write(root_path.join("src/a.txt"), "alpha").unwrap();
            std::fs::write(root_path.join("src/b.txt"), "beta").unwrap();
            let _ = std::fs::remove_file(root_path.join("src/new.txt"));
        } else {
            assert!(!root_path.exists(), "{} should clean up its fork", backend.id());
        }
        let _ = std::fs::remove_dir_all(base_dir);
    }

    #[tokio::test]
    async fn shared_backend_contract() {
        assert_fixture_contract(Box::new(SharedWorkspaceBackend), "shared", false).await;
    }

    #[tokio::test]
    async fn native_clone_backend_contract() {
        assert_fixture_contract(Box::new(NativeCloneBackend), "native", false).await;
        let caps = NativeCloneBackend.capabilities();
        assert!(caps.independent_file_view);
        assert_eq!(caps.copy_on_write, cfg!(target_os = "macos"));
    }

    #[tokio::test]
    async fn git_worktree_backend_contract_and_probe() {
        assert_fixture_contract(Box::new(GitWorktreeBackend), "git", true).await;
        let non_git = std::env::temp_dir().join(format!("forge-nongit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&non_git).unwrap();
        assert!(GitWorktreeBackend.probe(&non_git).await.is_err());
        let _ = std::fs::remove_dir_all(non_git);
    }

    #[tokio::test]
    async fn registry_lookup_and_default_order() {
        assert_eq!(default_backend_ids()[0], "git-worktree");
        assert!(backend_by_id("native-clone").is_some());
        assert!(backend_by_id("shared").is_some());
        assert!(backend_by_id("layerfs").is_some());
    }
