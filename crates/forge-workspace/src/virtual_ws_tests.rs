    use super::*;
use forge_store::Storage;
    use forge_artifacts::CaptureOptions;
    use std::sync::Arc;

    fn setup(tag: &str) -> (std::path::PathBuf, Arc<Storage>, ObjectStore, ProjectId, SnapshotId) {
        let base = std::env::temp_dir().join(format!(
            "forge-vws-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.txt"), "v1").unwrap();
        std::fs::write(repo.join("src/b.txt"), "b1").unwrap();
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let objects = ObjectStore::new(&base, storage.clone());
        let project = ProjectId::from("p1");
        let snapshot = objects
            .capture_snapshot(&project, &repo, &CaptureOptions::default())
            .unwrap();
        (base, storage, objects, project, snapshot.id)
    }

    #[test]
    fn fork_modify_same_file_in_isolation_and_checkpoint_diff() {
        let (base, storage, objects, _project, snapshot_id) = setup("fork");
        let mut a = VirtualWorkspace::fork(storage.clone(), &base, snapshot_id.as_str(), Some("agent-a")).unwrap();
        let mut b = VirtualWorkspace::fork(storage.clone(), &base, snapshot_id.as_str(), Some("agent-b")).unwrap();
        assert_eq!(a.read_file("src/a.txt").unwrap(), b"v1");
        let a_old = match a.list_files().unwrap().get("src/a.txt").unwrap() {
            TreeEntry::File { content, .. } => *content,
            _ => unreachable!(),
        };
        let b_old = match b.list_files().unwrap().get("src/a.txt").unwrap() {
            TreeEntry::File { content, .. } => *content,
            _ => unreachable!(),
        };
        let wa = a.write_file("src/a.txt", b"a-changed", Some(a_old), None).unwrap();
        let wb = b.write_file("src/a.txt", b"b-changed", Some(b_old), None).unwrap();
        assert_eq!(a.read_file("src/a.txt").unwrap(), b"a-changed");
        assert_eq!(b.read_file("src/a.txt").unwrap(), b"b-changed");
        assert_ne!(wa.content, wb.content);
        assert_eq!(a.read_file("src/b.txt").unwrap(), b"b1");

        let changes_a = a.changes().unwrap();
        assert_eq!(changes_a.len(), 1);
        assert_eq!(changes_a[0].path, "src/a.txt");
        assert_eq!(changes_a[0].kind, SnapshotChangeKind::Modified);

        let checkpoint = a.checkpoint_snapshot().unwrap();
        assert_eq!(objects.read_snapshot_file(checkpoint.id.as_str(), "src/a.txt").unwrap(), b"a-changed");
        let diff = objects.diff_snapshots(snapshot_id.as_str(), checkpoint.id.as_str()).unwrap();
        assert_eq!(diff.changes.len(), 1);
        assert_eq!(diff.changes[0].path, "src/a.txt");

        // Discard A: base and B are untouched.
        a.discard().unwrap();
        assert_eq!(objects.read_snapshot_file(snapshot_id.as_str(), "src/a.txt").unwrap(), b"v1");
        assert_eq!(b.read_file("src/a.txt").unwrap(), b"b-changed");
        assert_eq!(b.layer().revision, 2);
        let reloaded = storage.get_workspace_layer(b.layer().id.as_str()).unwrap().unwrap();
        assert_eq!(reloaded.revision, 2);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn transaction_is_all_or_nothing_and_conflicts_detected() {
        let (base, storage, _objects, _project, snapshot_id) = setup("tx");
        let mut ws = VirtualWorkspace::fork(storage.clone(), &base, snapshot_id.as_str(), None).unwrap();
        let leaves = ws.list_files().unwrap();
        let a_hash = match leaves.get("src/a.txt").unwrap() {
            TreeEntry::File { content, .. } => *content,
            _ => unreachable!(),
        };
        let b_hash = match leaves.get("src/b.txt").unwrap() {
            TreeEntry::File { content, .. } => *content,
            _ => unreachable!(),
        };
        // One bad operation must leave the layer untouched.
        let bad = ws.apply_transaction(&[
            LayerOperation::Create { path: "src/c.txt".into(), content: b"c".to_vec(), mode: None },
            LayerOperation::Modify { path: "src/b.txt".into(), expected: a_hash, content: b"bad".to_vec(), mode: None },
        ]);
        assert!(bad.is_err());
        assert_eq!(ws.layer().revision, 1);
        assert!(ws.read_file("src/c.txt").is_err());
        assert_eq!(ws.read_file("src/b.txt").unwrap(), b"b1");

        let rev = ws
            .apply_transaction(&[
                LayerOperation::Create { path: "src/c.txt".into(), content: b"c1".to_vec(), mode: None },
                LayerOperation::Modify { path: "src/b.txt".into(), expected: b_hash, content: b"b2".to_vec(), mode: None },
                LayerOperation::Delete { path: "src/a.txt".into(), expected: a_hash },
            ])
            .unwrap();
        assert_eq!(rev, 2);
        assert_eq!(ws.read_file("src/b.txt").unwrap(), b"b2");
        assert_eq!(ws.read_file("src/c.txt").unwrap(), b"c1");
        assert!(ws.read_file("src/a.txt").is_err());
        let changes = ws.changes().unwrap();
        assert_eq!(changes.len(), 3);
        assert!(changes.iter().any(|c| c.path == "src/a.txt" && c.kind == SnapshotChangeKind::Deleted));
        // stale revision CAS rejection: a second handle still at revision 2 fails after ws advances
        let mut other = VirtualWorkspace::open(storage.clone(), &base, ws.layer().id.as_str()).unwrap();
        let b2 = match ws.list_files().unwrap().get("src/b.txt").unwrap() {
            TreeEntry::File { content, .. } => *content,
            _ => unreachable!(),
        };
        ws.write_file("src/b.txt", b"b3", Some(b2), None).unwrap();
        let err = other
            .write_file("src/b.txt", b"stale", Some(b2), None)
            .unwrap_err();
        assert!(err.to_string().contains("workspace revision conflict"), "{err}");
        let _ = std::fs::remove_dir_all(base);
    }
