//! Logical copy-on-write workspace layer (Phase B03).
//!
//! A layer is a base `ProjectSnapshot` plus a sparse file overlay persisted in
//! `workspace_layers`. Reads fall through to the immutable base snapshot; writes
//! publish blobs to the CAS and advance the layer with a revision CAS. The real
//! working tree is never touched until an explicit materialization.

use forge_artifacts::{diff_leaf_maps, ObjectStore};
use forge_domain::*;
use forge_store::Storage;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceWrite {
    pub path: String,
    pub content: ContentId,
    pub size: u64,
    pub revision: u64,
}

pub struct VirtualWorkspace {
    storage: Arc<Storage>,
    objects: Arc<ObjectStore>,
    layer: WorkspaceLayer,
    base_snapshot: ProjectSnapshot,
    base_leaves: BTreeMap<String, TreeEntry>,
}

fn validate_path(path: &str) -> Result<Vec<&str>, ForgeError> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err(ForgeError::InvalidInput(format!("invalid relative path: {path}")));
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return Err(ForgeError::InvalidInput(format!("invalid relative path: {path}")));
    }
    Ok(parts)
}

impl VirtualWorkspace {
    pub fn fork(
        storage: Arc<Storage>,
        data_dir: impl AsRef<Path>,
        base_snapshot_id: &str,
        owner: Option<&str>,
    ) -> Result<Self, ForgeError> {
        let objects = Arc::new(ObjectStore::new(data_dir, storage.clone()));
        let base_snapshot = objects.get_snapshot(base_snapshot_id)?;
        let base_leaves = objects.flatten_tree(base_snapshot.root_tree)?;
        let now = now_millis();
        let layer = WorkspaceLayer {
            id: LayerId::new(),
            project_id: base_snapshot.project_id.clone(),
            base_snapshot: base_snapshot.id.clone(),
            root_tree: Some(base_snapshot.root_tree),
            overlay: BTreeMap::new(),
            owner: owner.map(|s| s.to_string()),
            status: LayerStatus::Active,
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        storage.insert_workspace_layer(&layer)?;
        Ok(Self { storage, objects, layer, base_snapshot, base_leaves })
    }

    pub fn open(
        storage: Arc<Storage>,
        data_dir: impl AsRef<Path>,
        layer_id: &str,
    ) -> Result<Self, ForgeError> {
        let layer = storage
            .get_workspace_layer(layer_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("workspace layer not found: {layer_id}")))?;
        let objects = Arc::new(ObjectStore::new(data_dir, storage.clone()));
        let base_snapshot = objects.get_snapshot(layer.base_snapshot.as_str())?;
        let base_leaves = objects.flatten_tree(base_snapshot.root_tree)?;
        Ok(Self { storage, objects, layer, base_snapshot, base_leaves })
    }

    pub fn layer(&self) -> &WorkspaceLayer {
        &self.layer
    }

    pub fn base_snapshot(&self) -> &ProjectSnapshot {
        &self.base_snapshot
    }

    pub fn objects(&self) -> &Arc<ObjectStore> {
        &self.objects
    }

    fn ensure_active(&self) -> Result<(), ForgeError> {
        if self.layer.status != LayerStatus::Active {
            return Err(ForgeError::InvalidInput(format!(
                "workspace layer {} is {}",
                self.layer.id,
                self.layer.status.as_str()
            )));
        }
        Ok(())
    }

    /// Resolve an effective entry against a candidate overlay.
    fn resolve_entry(
        base: &BTreeMap<String, TreeEntry>,
        overlay: &BTreeMap<String, OverlayEntry>,
        path: &str,
    ) -> Option<TreeEntry> {
        match overlay.get(path) {
            Some(OverlayEntry::File { content, size, mode }) => Some(TreeEntry::File {
                content: *content,
                size: *size,
                mode: *mode,
            }),
            Some(OverlayEntry::Symlink { target }) => Some(TreeEntry::Symlink { target: target.clone() }),
            Some(OverlayEntry::Deleted) => None,
            None => base.get(path).cloned(),
        }
    }

    fn has_children(leaves: &BTreeMap<String, TreeEntry>, path: &str) -> bool {
        let prefix = format!("{path}/");
        leaves.keys().any(|k| k.starts_with(&prefix))
    }

    pub fn effective_leaves(&self) -> BTreeMap<String, TreeEntry> {
        let mut leaves = self.base_leaves.clone();
        for (path, entry) in &self.layer.overlay {
            match entry {
                OverlayEntry::File { content, size, mode } => {
                    leaves.insert(path.clone(), TreeEntry::File { content: *content, size: *size, mode: *mode });
                }
                OverlayEntry::Symlink { target } => {
                    leaves.insert(path.clone(), TreeEntry::Symlink { target: target.clone() });
                }
                OverlayEntry::Deleted => {
                    leaves.remove(path);
                }
            }
        }
        leaves
    }

    pub fn list_files(&self) -> Result<BTreeMap<String, TreeEntry>, ForgeError> {
        Ok(self.effective_leaves())
    }

    pub fn read_file(&self, path: &str) -> Result<Vec<u8>, ForgeError> {
        validate_path(path)?;
        let entry = match Self::resolve_entry(&self.base_leaves, &self.layer.overlay, path) {
            Some(entry) => entry,
            None => return Err(ForgeError::InvalidInput(format!("file not found in layer: {path}"))),
        };
        // Reject reads below a file or deleted ancestor.
        let parts = validate_path(path)?;
        for i in 1..parts.len() {
            let ancestor = parts[..i].join("/");
            match Self::resolve_entry(&self.base_leaves, &self.layer.overlay, &ancestor) {
                Some(TreeEntry::File { .. }) => {
                    return Err(ForgeError::InvalidInput(format!("file not found in layer: {path}")));
                }
                None
                    if self.base_leaves.contains_key(&ancestor)
                        || self.layer.overlay.contains_key(&ancestor) =>
                {
                    return Err(ForgeError::InvalidInput(format!("file not found in layer: {path}")));
                }
                _ => {}
            }
        }
        match entry {
            TreeEntry::File { content, .. } => self.objects.read_object(&content),
            TreeEntry::Symlink { target } => Ok(target.into_bytes()),
            TreeEntry::Directory { .. } => Err(ForgeError::InvalidInput(format!("path is a directory: {path}"))),
        }
    }

    fn persist_overlay(
        &mut self,
        overlay: BTreeMap<String, OverlayEntry>,
        status: LayerStatus,
    ) -> Result<u64, ForgeError> {
        let now = now_millis();
        let root_tree = self.layer.root_tree;
        let changed = self.storage.update_workspace_layer(
            self.layer.id.as_str(),
            self.layer.revision,
            &overlay,
            root_tree,
            status,
            now,
        )?;
        if !changed {
            return Err(ForgeError::Other(format!(
                "workspace revision conflict: layer {} expected revision {}",
                self.layer.id, self.layer.revision
            )));
        }
        self.layer.overlay = overlay;
        self.layer.revision += 1;
        self.layer.status = status;
        self.layer.updated_at = now;
        Ok(self.layer.revision)
    }

    pub fn write_file(
        &mut self,
        path: &str,
        content: &[u8],
        expected: Option<ContentId>,
        mode: Option<u32>,
    ) -> Result<WorkspaceWrite, ForgeError> {
        validate_path(path)?;
        self.ensure_active()?;
        let leaves = self.effective_leaves();
        if Self::has_children(&leaves, path) {
            return Err(ForgeError::InvalidInput(format!(
                "path is a directory in this layer: {path}"
            )));
        }
        let current = Self::resolve_entry(&self.base_leaves, &self.layer.overlay, path);
        match (&current, expected) {
            (Some(TreeEntry::File { content, .. }), Some(exp)) if *content == exp => {}
            (Some(_), Some(_)) => {
                return Err(ForgeError::InvalidInput(format!(
                    "expected content mismatch for {path}"
                )));
            }
            (Some(_), None) => {
                return Err(ForgeError::InvalidInput(format!(
                    "{path} exists; expected content id is required to overwrite"
                )));
            }
            (None, Some(_)) => {
                return Err(ForgeError::InvalidInput(format!(
                    "expected content given but {path} does not exist"
                )));
            }
            (None, None) => {}
        }
        let content_id = self.objects.put_blob_bytes(content)?;
        let size = content.len() as u64;
        let mode = mode.unwrap_or_else(|| match current {
            Some(TreeEntry::File { mode, .. }) => mode,
            _ => 0o644,
        });
        let mut overlay = self.layer.overlay.clone();
        overlay.insert(
            path.to_string(),
            OverlayEntry::File { content: content_id, size, mode },
        );
        let revision = self.persist_overlay(overlay, LayerStatus::Active)?;
        Ok(WorkspaceWrite { path: path.to_string(), content: content_id, size, revision })
    }

    pub fn delete_file(&mut self, path: &str, expected: ContentId) -> Result<u64, ForgeError> {
        validate_path(path)?;
        self.ensure_active()?;
        let current = Self::resolve_entry(&self.base_leaves, &self.layer.overlay, path)
            .ok_or_else(|| ForgeError::InvalidInput(format!("file not found in layer: {path}")))?;
        match current {
            TreeEntry::File { content, .. } if content == expected => {}
            _ => {
                return Err(ForgeError::InvalidInput(format!(
                    "expected content mismatch for {path}"
                )));
            }
        }
        let mut overlay = self.layer.overlay.clone();
        overlay.insert(path.to_string(), OverlayEntry::Deleted);
        self.persist_overlay(overlay, LayerStatus::Active)
    }

    /// Atomically validate and apply multiple file operations as one layer
    /// revision. All blobs are written first; only the final pointer update
    /// commits, using a revision CAS.
    pub fn apply_transaction(&mut self, operations: &[LayerOperation]) -> Result<u64, ForgeError> {
        self.ensure_active()?;
        if operations.is_empty() {
            return Ok(self.layer.revision);
        }
        let mut overlay = self.layer.overlay.clone();
        for op in operations {
            match op {
                LayerOperation::Create { path, content, mode } => {
                    validate_path(path)?;
                    let leaves = Self::effective_with(&self.base_leaves, &overlay);
                    if Self::resolve_entry(&self.base_leaves, &overlay, path).is_some() {
                        return Err(ForgeError::InvalidInput(format!("create failed: {path} already exists")));
                    }
                    if Self::has_children(&leaves, path) {
                        return Err(ForgeError::InvalidInput(format!(
                            "create failed: {path} is a directory"
                        )));
                    }
                    let content_id = self.objects.put_blob_bytes(content)?;
                    overlay.insert(
                        path.clone(),
                        OverlayEntry::File { content: content_id, size: content.len() as u64, mode: mode.unwrap_or(0o644) },
                    );
                }
                LayerOperation::Modify { path, expected, content, mode } => {
                    validate_path(path)?;
                    let leaves = Self::effective_with(&self.base_leaves, &overlay);
                    if Self::has_children(&leaves, path) {
                        return Err(ForgeError::InvalidInput(format!("modify failed: {path} is a directory")));
                    }
                    match Self::resolve_entry(&self.base_leaves, &overlay, path) {
                        Some(TreeEntry::File { content: current, .. }) if current == *expected => {}
                        Some(_) => {
                            return Err(ForgeError::InvalidInput(format!("modify failed: expected content mismatch for {path}")));
                        }
                        None => return Err(ForgeError::InvalidInput(format!("modify failed: {path} does not exist"))),
                    }
                    let content_id = self.objects.put_blob_bytes(content)?;
                    let existing_mode = match Self::resolve_entry(&self.base_leaves, &overlay, path) {
                        Some(TreeEntry::File { mode, .. }) => mode,
                        _ => 0o644,
                    };
                    overlay.insert(
                        path.clone(),
                        OverlayEntry::File { content: content_id, size: content.len() as u64, mode: mode.unwrap_or(existing_mode) },
                    );
                }
                LayerOperation::Delete { path, expected } => {
                    validate_path(path)?;
                    match Self::resolve_entry(&self.base_leaves, &overlay, path) {
                        Some(TreeEntry::File { content, .. }) if content == *expected => {}
                        Some(_) => {
                            return Err(ForgeError::InvalidInput(format!("delete failed: expected content mismatch for {path}")));
                        }
                        None => return Err(ForgeError::InvalidInput(format!("delete failed: {path} does not exist"))),
                    }
                    overlay.insert(path.clone(), OverlayEntry::Deleted);
                }
                LayerOperation::Rename { from, to, expected } => {
                    validate_path(from)?;
                    validate_path(to)?;
                    if from == to {
                        return Err(ForgeError::InvalidInput("rename source and destination are identical".into()));
                    }
                    let leaves = Self::effective_with(&self.base_leaves, &overlay);
                    let (content, size, mode) = match Self::resolve_entry(&self.base_leaves, &overlay, from) {
                        Some(TreeEntry::File { content, size, mode }) if content == *expected => (content, size, mode),
                        Some(_) => {
                            return Err(ForgeError::InvalidInput(format!("rename failed: expected content mismatch for {from}")));
                        }
                        None => return Err(ForgeError::InvalidInput(format!("rename failed: {from} does not exist"))),
                    };
                    if Self::resolve_entry(&self.base_leaves, &overlay, to).is_some() || Self::has_children(&leaves, to) {
                        return Err(ForgeError::InvalidInput(format!("rename failed: destination exists: {to}")));
                    }
                    overlay.insert(from.clone(), OverlayEntry::Deleted);
                    overlay.insert(to.clone(), OverlayEntry::File { content, size, mode });
                }
            }
        }
        // Validate no file/directory prefix conflicts in the resulting effective tree.
        let leaves = Self::effective_with(&self.base_leaves, &overlay);
        for key in leaves.keys() {
            let parts: Vec<&str> = key.split('/').collect();
            for i in 1..parts.len() {
                let prefix = parts[..i].join("/");
                if leaves.contains_key(&prefix) {
                    return Err(ForgeError::InvalidInput(format!(
                        "transaction creates file/directory conflict at {prefix}"
                    )));
                }
            }
        }
        self.persist_overlay(overlay, LayerStatus::Active)
    }

    fn effective_with(
        base: &BTreeMap<String, TreeEntry>,
        overlay: &BTreeMap<String, OverlayEntry>,
    ) -> BTreeMap<String, TreeEntry> {
        let mut leaves = base.clone();
        for (path, entry) in overlay {
            match entry {
                OverlayEntry::File { content, size, mode } => {
                    leaves.insert(path.clone(), TreeEntry::File { content: *content, size: *size, mode: *mode });
                }
                OverlayEntry::Symlink { target } => {
                    leaves.insert(path.clone(), TreeEntry::Symlink { target: target.clone() });
                }
                OverlayEntry::Deleted => {
                    leaves.remove(path);
                }
            }
        }
        leaves
    }

    pub fn changes(&self) -> Result<Vec<SnapshotChange>, ForgeError> {
        let effective = self.effective_leaves();
        Ok(diff_leaf_maps(&self.base_leaves, &effective))
    }

    pub fn diff_against_base(&self) -> Result<SnapshotDiff, ForgeError> {
        let changes = self.changes()?;
        let effective = self.effective_leaves();
        let root_tree = self.objects.build_tree_from_leaves(&effective)?;
        let now = now_millis();
        let temp = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: self.base_snapshot.project_id.clone(),
            root_tree,
            parent: Some(self.base_snapshot.id.clone()),
            source: SnapshotSource::VirtualWorkspace,
            git: self.base_snapshot.git.clone(),
            metadata: json!({
                "layer_id": self.layer.id,
                "layer_revision": self.layer.revision,
                "ephemeral": true,
            }),
            created_at: now,
        };
        Ok(SnapshotDiff::new(self.base_snapshot.id.clone(), temp.id, changes))
    }

    /// Persist the current effective tree as an immutable ProjectSnapshot (the
    /// base snapshot is unchanged) and record it as the layer checkpoint root.
    pub fn checkpoint_snapshot(&self) -> Result<ProjectSnapshot, ForgeError> {
        let effective = self.effective_leaves();
        let root_tree = self.objects.build_tree_from_leaves(&effective)?;
        let now = now_millis();
        let snapshot = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: self.base_snapshot.project_id.clone(),
            root_tree,
            parent: Some(self.base_snapshot.id.clone()),
            source: SnapshotSource::VirtualWorkspace,
            git: self.base_snapshot.git.clone(),
            metadata: json!({
                "layer_id": self.layer.id,
                "layer_revision": self.layer.revision,
                "base_snapshot": self.base_snapshot.id,
                "file_count": effective.len(),
            }),
            created_at: now,
        };
        self.storage.insert_project_snapshot(&snapshot)?;
        let _ = self
            .storage
            .set_workspace_layer_root_tree(self.layer.id.as_str(), &root_tree, now)?;
        Ok(snapshot)
    }

    pub fn discard(mut self) -> Result<(), ForgeError> {
        if self.layer.status == LayerStatus::Discarded {
            return Ok(());
        }
        let overlay = self.layer.overlay.clone();
        self.persist_overlay(overlay, LayerStatus::Discarded)?;
        Ok(())
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    /// All paths that are modified/deleted relative to the base snapshot
    /// (used by graph overlay queries).
    pub fn modified_paths(&self) -> Vec<String> {
        self.layer.overlay.keys().cloned().collect()
    }
}

impl VirtualWorkspace {
    pub fn base_leaves(&self) -> &BTreeMap<String, TreeEntry> {
        &self.base_leaves
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
