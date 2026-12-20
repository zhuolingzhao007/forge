//! Materialization slots (Phase B04): synchronize an immutable snapshot into a
//! real directory incrementally and reuse slots across tasks.
//!
//! The slot manifest lives in a sidecar file outside the workspace root. Only
//! files owned by the previous snapshot are removed; untracked build outputs in
//! the slot (e.g. `target/`) are preserved for incremental builds.

use forge_artifacts::ObjectStore;
use forge_domain::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MaterializedManifest {
    snapshot_id: String,
    root_tree: ContentId,
    leaves: BTreeMap<String, TreeEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaterializedWorkspace {
    pub snapshot_id: String,
    pub root: PathBuf,
    pub file_count: usize,
    pub files_written: usize,
    pub files_removed: usize,
    pub files_unchanged: usize,
    pub bytes_written: u64,
}

#[derive(Clone)]
pub struct Materializer {
    objects: Arc<ObjectStore>,
}

fn sidecar_path(dest: &Path) -> PathBuf {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("slot")
        .replace(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-', "_");
    parent.join(format!(".{name}.forge-materialized.json"))
}

impl Materializer {
    pub fn new(objects: Arc<ObjectStore>) -> Self {
        Self { objects }
    }

    fn previous_manifest(&self, dest: &Path) -> Option<MaterializedManifest> {
        let text = std::fs::read_to_string(sidecar_path(dest)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn write_file_entry(&self, dest: &Path, rel: &str, entry: &TreeEntry) -> Result<(bool, u64), ForgeError> {
        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if target.is_dir() {
            std::fs::remove_dir_all(&target)?;
        }
        match entry {
            TreeEntry::File { content, mode, .. } => {
                let bytes = self.objects.read_object(content)?;
                let tmp = target.with_file_name(format!(
                    ".forge-tmp-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                ));
                std::fs::write(&tmp, &bytes)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(*mode & 0o777));
                }
                let _ = std::fs::remove_file(&target);
                std::fs::rename(&tmp, &target)?;
                Ok((true, bytes.len() as u64))
            }
            TreeEntry::Symlink { target: link_target } => {
                let _ = std::fs::remove_file(&target);
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(link_target, &target)?;
                }
                #[cfg(not(unix))]
                {
                    std::fs::write(&target, link_target.as_bytes())?;
                }
                Ok((true, 0))
            }
            TreeEntry::Directory { .. } => Err(ForgeError::InvalidInput(format!(
                "tree leaf cannot be a directory: {rel}"
            ))),
        }
    }

    fn exists_as_leaf(dest: &Path, rel: &str) -> bool {
        let target = dest.join(rel);
        std::fs::symlink_metadata(&target)
            .map(|m| m.file_type().is_symlink() || m.is_file())
            .unwrap_or(false)
    }

    pub fn materialize_snapshot(
        &self,
        snapshot_id: &str,
        dest: &Path,
    ) -> Result<MaterializedWorkspace, ForgeError> {
        let snapshot = self.objects.get_snapshot(snapshot_id)?;
        let leaves = self.objects.flatten_tree(snapshot.root_tree)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir_all(dest)?;
        let previous = self.previous_manifest(dest);
        let previous_leaves: BTreeMap<String, TreeEntry> = previous
            .as_ref()
            .map(|m| m.leaves.clone())
            .unwrap_or_default();

        let mut files_written = 0usize;
        let mut files_unchanged = 0usize;
        let mut bytes_written = 0u64;
        for (rel, entry) in &leaves {
            let same = previous_leaves.get(rel) == Some(entry) && Self::exists_as_leaf(dest, rel);
            if same {
                files_unchanged += 1;
                continue;
            }
            let (_, bytes) = self.write_file_entry(dest, rel, entry)?;
            files_written += 1;
            bytes_written += bytes;
        }

        let mut files_removed = 0usize;
        for rel in previous_leaves.keys() {
            if leaves.contains_key(rel) {
                continue;
            }
            let target = dest.join(rel);
            if target.exists() || std::fs::symlink_metadata(&target).is_ok() {
                if target.is_dir() {
                    let _ = std::fs::remove_dir_all(&target);
                } else {
                    let _ = std::fs::remove_file(&target);
                }
                files_removed += 1;
                let mut parent = target.parent();
                while let Some(dir) = parent {
                    if dir == dest || !dir.starts_with(dest) {
                        break;
                    }
                    if std::fs::remove_dir(dir).is_ok() {
                        parent = dir.parent();
                    } else {
                        break;
                    }
                }
            }
        }

        // Validate that every leaf exists in the materialized directory.
        for rel in leaves.keys() {
            let target = dest.join(rel);
            let meta = std::fs::symlink_metadata(&target).map_err(|e| {
                ForgeError::InvalidInput(format!("materialized file missing ({rel}): {e}"))
            })?;
            if !(meta.is_file() || meta.file_type().is_symlink()) {
                return Err(ForgeError::InvalidInput(format!(
                    "materialized entry is not a regular file: {rel}"
                )));
            }
        }

        let manifest = MaterializedManifest {
            snapshot_id: snapshot.id.to_string(),
            root_tree: snapshot.root_tree,
            leaves,
        };
        let manifest_json = serde_json::to_string_pretty(&manifest)?;
        let manifest_path = sidecar_path(dest);
        let tmp = manifest_path.with_extension("json.tmp");
        std::fs::write(&tmp, manifest_json)?;
        std::fs::rename(&tmp, &manifest_path)?;

        Ok(MaterializedWorkspace {
            snapshot_id: snapshot.id.to_string(),
            root: dest.canonicalize().unwrap_or_else(|_| dest.to_path_buf()),
            file_count: manifest.leaves.len(),
            files_written,
            files_removed,
            files_unchanged,
            bytes_written,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterializationSlot {
    pub id: usize,
    pub root: PathBuf,
    pub last_snapshot: Option<String>,
    pub last_used_at: u64,
}

/// A tiny fixed-size slot pool. Selects the least-recently-used compatible slot
/// and synchronizes only the snapshot delta into it.
pub struct MaterializationPool {
    root: PathBuf,
    capacity: usize,
    clock: AtomicU64,
    slots: Mutex<Vec<MaterializationSlot>>,
}

impl MaterializationPool {
    pub fn new(root: impl AsRef<Path>, capacity: usize) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            capacity: capacity.max(1),
            clock: AtomicU64::new(1),
            slots: Mutex::new(Vec::new()),
        }
    }

    pub fn materialize(
        &self,
        objects: &Arc<ObjectStore>,
        snapshot_id: &str,
    ) -> Result<MaterializedWorkspace, ForgeError> {
        let tick = self.clock.fetch_add(1, Ordering::SeqCst);
        let mut slots = self.slots.lock().map_err(|_| ForgeError::Other("slot pool poisoned".into()))?;
        while slots.len() < self.capacity {
            let id = slots.len();
            slots.push(MaterializationSlot {
                id,
                root: self.root.join(format!("slot-{id}")),
                last_snapshot: None,
                last_used_at: 0,
            });
        }
        let index = slots
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| slot.last_used_at)
            .map(|(i, _)| i)
            .unwrap_or(0);
        let slot_root = slots[index].root.clone();
        let result = Materializer::new(objects.clone()).materialize_snapshot(snapshot_id, &slot_root)?;
        slots[index].last_snapshot = Some(snapshot_id.to_string());
        slots[index].last_used_at = tick;
        Ok(result)
    }

    pub fn slots(&self) -> Result<Vec<MaterializationSlot>, ForgeError> {
        self.slots
            .lock()
            .map(|s| s.clone())
            .map_err(|_| ForgeError::Other("slot pool poisoned".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_artifacts::{CaptureOptions, ObjectStore};
    use forge_domain::{ProjectId, SnapshotCaptureMode};
    use forge_store::Storage;

    #[test]
    fn incremental_materialize_updates_only_the_delta_and_cleans_old_files() {
        let base = std::env::temp_dir().join(format!(
            "forge-mat-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.txt"), "v1").unwrap();
        std::fs::write(repo.join("src/b.txt"), "b1").unwrap();
        std::fs::write(repo.join("src/old.txt"), "old").unwrap();
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let objects = Arc::new(ObjectStore::new(&base, storage.clone()));
        let project = ProjectId::from("p1");
        let s1 = objects.capture_snapshot(&project, &repo, &CaptureOptions::default()).unwrap();

        let dest = base.join("slot");
        let m = Materializer::new(objects.clone());
        let first = m.materialize_snapshot(s1.id.as_str(), &dest).unwrap();
        assert_eq!(first.files_written, 3);
        assert_eq!(first.files_removed, 0);
        assert_eq!(std::fs::read_to_string(dest.join("src/a.txt")).unwrap(), "v1");
        assert_eq!(std::fs::read_to_string(dest.join("src/old.txt")).unwrap(), "old");

        // Add an untracked build artifact to the slot; it must survive slot reuse.
        std::fs::create_dir_all(dest.join("target")).unwrap();
        std::fs::write(dest.join("target/build.o"), "object").unwrap();

        std::fs::write(repo.join("src/a.txt"), "v2").unwrap();
        std::fs::remove_file(repo.join("src/old.txt")).unwrap();
        std::fs::write(repo.join("src/new.txt"), "new").unwrap();
        let s2 = objects
            .capture_snapshot(
                &project,
                &repo,
                &CaptureOptions {
                    mode: SnapshotCaptureMode::Incremental,
                    include_ignored: false,
                    parent: Some(s1.id.clone()),
                },
            )
            .unwrap();
        let second = m.materialize_snapshot(s2.id.as_str(), &dest).unwrap();
        assert_eq!(second.files_written, 2);
        assert_eq!(second.files_removed, 1);
        assert_eq!(second.files_unchanged, 1);
        assert_eq!(std::fs::read_to_string(dest.join("src/a.txt")).unwrap(), "v2");
        assert_eq!(std::fs::read_to_string(dest.join("src/b.txt")).unwrap(), "b1");
        assert_eq!(std::fs::read_to_string(dest.join("src/new.txt")).unwrap(), "new");
        assert!(!dest.join("src/old.txt").exists());
        assert_eq!(std::fs::read_to_string(dest.join("target/build.o")).unwrap(), "object");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn pool_reuses_slots_in_lru_order() {
        let base = std::env::temp_dir().join(format!(
            "forge-matpool-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let objects = Arc::new(ObjectStore::new(&base, storage.clone()));
        let snapshot = objects
            .capture_snapshot(&ProjectId::from("p1"), &repo, &CaptureOptions::default())
            .unwrap();
        let pool = MaterializationPool::new(base.join("slots"), 1);
        let first = pool.materialize(&objects, snapshot.id.as_str()).unwrap();
        let second = pool.materialize(&objects, snapshot.id.as_str()).unwrap();
        assert_eq!(first.root, second.root);
        assert_eq!(second.files_written, 0);
        assert_eq!(second.files_unchanged, 1);
        assert_eq!(pool.slots().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(base);
    }
}
