    use super::*;
use forge_store::Storage;
    

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-cas-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup(tag: &str) -> (PathBuf, Arc<Storage>, ObjectStore) {
        let base = temp_base(tag);
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let store = ObjectStore::new(&base, storage.clone());
        (base, storage, store)
    }

    #[test]
    fn tree_encode_decode_and_persistent_update_share_subtrees() {
        let (base, _storage, store) = setup("tree");
        let a = store.put_blob_bytes(b"alpha").unwrap();
        let b = store.put_blob_bytes(b"beta").unwrap();
        let mut leaves = BTreeMap::new();
        leaves.insert("app/ui/a.txt".into(), TreeEntry::File { content: a, size: 5, mode: 0o644 });
        leaves.insert("app/ui/b.txt".into(), TreeEntry::File { content: b, size: 4, mode: 0o644 });
        leaves.insert("core/c.txt".into(), TreeEntry::Symlink { target: "a.txt".into() });
        let root = store.build_tree_from_leaves(&leaves).unwrap();
        let root_tree = store.load_tree(&root).unwrap();
        let app_tree = store.load_tree(&root_tree.directory("app").unwrap()).unwrap();
        let old_ui = app_tree.directory("ui").unwrap();

        let b2 = store.put_blob_bytes(b"beta v2").unwrap();
        let updated = store
            .update_tree_file(
                Some(root),
                "app/ui/b.txt",
                TreeEntry::File { content: b2, size: 7, mode: 0o644 },
            )
            .unwrap();
        assert_ne!(updated, root);
        let updated_tree = store.load_tree(&updated).unwrap();
        let updated_app = store.load_tree(&updated_tree.directory("app").unwrap()).unwrap();
        assert_ne!(updated_app.directory("ui").unwrap(), old_ui);
        // core subtree content id is unchanged
        assert_eq!(updated_tree.directory("core").unwrap(), root_tree.directory("core").unwrap());

        let flat = store.flatten_tree(updated).unwrap();
        assert_eq!(flat.len(), 3);
        assert!(flat.contains_key("app/ui/b.txt"));
        assert!(matches!(flat.get("core/c.txt"), Some(TreeEntry::Symlink { target }) if target == "a.txt"));

        let removed = store.remove_tree_file(updated, "app/ui/a.txt").unwrap().unwrap();
        let flat2 = store.flatten_tree(removed).unwrap();
        assert!(!flat2.contains_key("app/ui/a.txt"));
        assert!(flat2.contains_key("app/ui/b.txt"));

        // malformed trees are rejected
        assert!(ObjectStore::decode_tree(b"not a tree").is_err());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn snapshot_capture_preserves_dirty_files_and_diff_reports_changes() {
        let (base, _storage, store) = setup("snapshot");
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.txt"), "v1").unwrap();
        std::fs::write(repo.join("src/b.txt"), "b1").unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["add", "."],
            vec!["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"],
        ] {
            let status = Command::new("git").args(&args).current_dir(&repo).status().unwrap();
            assert!(status.success());
        }
        // dirty tracked + untracked changes must be captured
        std::fs::write(repo.join("src/a.txt"), "v1-dirty").unwrap();
        std::fs::write(repo.join("src/new.txt"), "new-file").unwrap();
        let project = ProjectId::from("p1");
        let s1 = store.capture_snapshot(&project, &repo, &CaptureOptions::default()).unwrap();
        assert_eq!(s1.source, SnapshotSource::GitBaseline);
        let git = s1.git.as_ref().unwrap();
        assert!(git.dirty);
        assert!(git.dirty_paths.contains(&"src/a.txt".to_string()));
        assert!(git.untracked_paths.contains(&"src/new.txt".to_string()));
        assert_eq!(store.read_snapshot_file(s1.id.as_str(), "src/a.txt").unwrap(), b"v1-dirty");
        assert!(store.verify_snapshot(s1.id.as_str()).unwrap().ok);

        // modify one file, delete another, add a third; incremental capture dedups content
        std::fs::write(repo.join("src/a.txt"), "v2").unwrap();
        std::fs::remove_file(repo.join("src/b.txt")).unwrap();
        std::fs::write(repo.join("src/c.txt"), "c1").unwrap();
        let s2 = store
            .capture_snapshot(
                &project,
                &repo,
                &CaptureOptions { mode: SnapshotCaptureMode::Incremental, include_ignored: false, parent: Some(s1.id.clone()) },
            )
            .unwrap();
        assert_eq!(s2.parent.as_ref(), Some(&s1.id));
        assert_eq!(store.read_snapshot_file(s2.id.as_str(), "src/a.txt").unwrap(), b"v2");
        assert!(store.read_snapshot_file(s2.id.as_str(), "src/b.txt").is_err());
        assert_eq!(store.read_snapshot_file(s2.id.as_str(), "src/c.txt").unwrap(), b"c1");

        let diff = store.diff_snapshots(s1.id.as_str(), s2.id.as_str()).unwrap();
        assert_eq!(diff.changes.len(), 3, "{:?}", diff.changes);
        assert!(diff.changes.iter().any(|c| c.path == "src/a.txt" && c.kind == SnapshotChangeKind::Modified));
        assert!(diff.changes.iter().any(|c| c.path == "src/b.txt" && c.kind == SnapshotChangeKind::Deleted));
        assert!(diff.changes.iter().any(|c| c.path == "src/c.txt" && c.kind == SnapshotChangeKind::Created));
        assert_eq!(store.list_snapshots(Some("p1"), 10).unwrap().len(), 2);
        assert_eq!(store.latest_snapshot("p1").unwrap().unwrap().id, s2.id);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn concurrent_identical_blobs_share_one_object_and_gc_respects_refs() {
        let (base, storage, store) = setup("concurrent");
        let store = Arc::new(store);
        let mut handles = Vec::new();
        for _ in 0..4 {
            let store = store.clone();
            handles.push(std::thread::spawn(move || store.put_blob_bytes(b"same-bytes").unwrap()));
        }
        let ids: Vec<ContentId> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(ids.iter().all(|id| *id == ids[0]));
        assert_eq!(storage.list_cas_objects(Some("blob"), 10).unwrap().len(), 1);
        assert!(store.has_object(&ids[0]));

        let kept = store.put_blob_bytes(b"kept").unwrap();
        store.retain("test", "owner", &kept).unwrap();
        let orphan_bytes = b"orphan";
        let store2 = ObjectStore::new(&base, storage.clone());
        let publication = store2.hold_gc().unwrap();
        assert!(matches!(store.gc_lock().unwrap().try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        let orphan = store2.put_blob_bytes(orphan_bytes).unwrap();
        drop(publication);
        assert!(store2.has_object(&orphan));
        let report = store.gc(0, true).unwrap();
        assert!(report.unreferenced_objects >= 1 || report.reachable_objects >= 1);
        let report = store.gc(0, false).unwrap();
        assert!(report.deleted_objects >= 1);
        assert!(!store.has_object(&orphan));
        assert!(store.has_object(&kept));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn staging_cleanup_removes_old_temporary_files() {
        let (base, _storage, store) = setup("staging");
        let staging = base.join("objects/staging");
        std::fs::create_dir_all(&staging).unwrap();
        let f = staging.join("leftover.tmp");
        std::fs::write(&f, "partial").unwrap();
        let removed = store.cleanup_staging(0).unwrap();
        assert_eq!(removed, 1);
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn put_blob_bytes_fast_path_skips_staging_on_hit_and_repairs_missing_file() {
        let (base, _storage, store) = setup("fast-hit");
        let first = store.put_blob_bytes(b"unchanged-content").unwrap();
        assert!(store.has_object(&first));
        let staging = base.join("objects/staging");
        let _ = std::fs::remove_dir_all(&staging);

        // Repeat put hits memory-hash fast path without creating staging dir or temp files.
        let second = store.put_blob_bytes(b"unchanged-content").unwrap();
        assert_eq!(first, second);
        assert!(!staging.exists(), "cache hit should not touch objects/staging");

        // Deleting the on-disk CAS object triggers self-repair on the next put.
        std::fs::remove_file(store.object_path(&first)).unwrap();
        assert!(!store.has_object(&first));
        let repaired = store.put_blob_bytes(b"unchanged-content").unwrap();
        assert_eq!(first, repaired);
        assert!(store.has_object(&first), "missing CAS file should be repaired");
        let _ = std::fs::remove_dir_all(base);
    }
