//! Forge Fabric CAS: immutable blobs, deterministic tree objects and project
//! snapshots captured from the effective working tree (including dirty and
//! untracked files).
//!
//! Content lives under `$FORGE_HOME/objects/b3/<first two hex>/<rest>` — the
//! same physical namespace used by `ArtifactStore`; `cas_objects` is the shared
//! metadata index and `artifacts` remains the domain-level metadata for
//! user-facing artifacts.

use forge_domain::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

pub const DEFAULT_OBJECT_MAX_BYTES: u64 = 50 * 1024 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;
const TREE_MAGIC: &[u8] = b"FORGETREE\x01";
const MAX_TREE_ENTRIES: usize = 1_000_000;

const SKIP_DIRS: &[&str] = &[
    ".git", "target", "node_modules", "dist", ".nsh", ".forge", ".build", ".swiftpm",
    "DerivedData", "__pycache__", ".venv", ".pytest_cache", ".cache", ".codegraph",
];

#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub mode: SnapshotCaptureMode,
    pub include_ignored: bool,
    pub parent: Option<SnapshotId>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            mode: SnapshotCaptureMode::GitBaseline,
            include_ignored: false,
            parent: None,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SnapshotIntegrity {
    pub ok: bool,
    pub checked_objects: usize,
    pub missing: Vec<String>,
    pub corrupt: Vec<String>,
}

pub struct ObjectStore {
    root: PathBuf,
    storage: Arc<dyn ArtifactRepository>,
    max_bytes: u64,
}

impl ObjectStore {
    pub fn new(data_dir: impl AsRef<Path>, storage: Arc<dyn ArtifactRepository>) -> Self {
        Self {
            root: data_dir.as_ref().join("objects"),
            storage,
            max_bytes: DEFAULT_OBJECT_MAX_BYTES,
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes.max(1);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn storage(&self) -> &Arc<dyn ArtifactRepository> {
        &self.storage
    }

    fn gc_lock(&self) -> Result<File, ForgeError> {
        std::fs::create_dir_all(&self.root)?;
        Ok(File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.root.join("gc.lock"))?)
    }

    /// Hold until the transaction that references the published objects commits.
    pub fn hold_gc(&self) -> Result<File, ForgeError> {
        let guard = self.gc_lock()?;
        guard.lock_shared()?;
        Ok(guard)
    }

    pub fn object_path(&self, content_id: &ContentId) -> PathBuf {
        let hex = content_id.to_hex();
        self.root.join("b3").join(&hex[..2]).join(&hex[2..])
    }

    pub fn has_object(&self, content_id: &ContentId) -> bool {
        self.object_path(content_id).is_file()
    }

    fn stage_reader<R: Read>(&self, mut reader: R) -> Result<(ContentId, u64, PathBuf), ForgeError> {
        let staging_dir = self.root.join("staging");
        std::fs::create_dir_all(&staging_dir)?;
        let staged = staging_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        let file = OpenOptions::new().write(true).create_new(true).open(&staged)?;
        let mut writer = BufWriter::new(file);
        let mut hasher = blake3::Hasher::new();
        let mut buffer = [0u8; COPY_BUFFER_BYTES];
        let mut total: u64 = 0;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > self.max_bytes {
                drop(writer);
                let _ = std::fs::remove_file(&staged);
                return Err(ForgeError::InvalidInput(format!(
                    "object exceeds maximum size of {} bytes",
                    self.max_bytes
                )));
            }
            hasher.update(&buffer[..read]);
            writer.write_all(&buffer[..read])?;
        }
        writer.flush()?;
        let file = writer.into_inner().map_err(|e| ForgeError::Other(e.to_string()))?;
        file.sync_all()?;
        drop(file);
        let content_id = ContentId::from_raw(*hasher.finalize().as_bytes());
        Ok((content_id, total, staged))
    }

    fn publish(&self, staged: &Path, content_id: &ContentId) -> Result<PathBuf, ForgeError> {
        let dest = self.object_path(content_id);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dest.is_file() {
            let _ = std::fs::remove_file(staged);
            return Ok(dest);
        }
        match std::fs::rename(staged, &dest) {
            Ok(()) => Ok(dest),
            Err(err) => {
                if dest.is_file() {
                    let _ = std::fs::remove_file(staged);
                    Ok(dest)
                } else {
                    let _ = std::fs::remove_file(staged);
                    Err(err.into())
                }
            }
        }
    }

    fn put_object_reader<R: Read>(&self, reader: R, object_kind: &str) -> Result<ContentId, ForgeError> {
        let (content_id, size_bytes, staged) = self.stage_reader(reader)?;
        let existing = self.storage.get_cas_object(&content_id)?;
        if let Some(record) = existing {
            if !self.has_object(&content_id) {
                // Repair a missing object file from the staged bytes.
                self.publish(&staged, &content_id)?;
            } else {
                let _ = std::fs::remove_file(&staged);
            }
            let _ = self.storage.touch_cas_object(&content_id, now_millis());
            let _ = record;
            return Ok(content_id);
        }
        self.publish(&staged, &content_id)?;
        match self
            .storage
            .ensure_cas_object(&content_id, object_kind, size_bytes, "uncompressed")
        {
            Ok(_) => Ok(content_id),
            Err(err) => {
                // A concurrent writer may have registered the same object.
                if self.storage.get_cas_object(&content_id)?.is_some() {
                    Ok(content_id)
                } else {
                    Err(err.into())
                }
            }
        }
    }

    pub fn put_blob_bytes(&self, bytes: &[u8]) -> Result<ContentId, ForgeError> {
        self.put_object_bytes(bytes, "blob")
    }

    pub fn put_blob_file(&self, path: impl AsRef<Path>) -> Result<ContentId, ForgeError> {
        let file = File::open(path.as_ref())?;
        self.put_object_reader(file, "blob")
    }

    pub fn put_object_bytes(&self, bytes: &[u8], object_kind: &str) -> Result<ContentId, ForgeError> {
        if bytes.len() as u64 > self.max_bytes {
            return Err(ForgeError::InvalidInput(format!(
                "object exceeds maximum size of {} bytes",
                self.max_bytes
            )));
        }
        // Hash in memory first so unchanged blobs/trees avoid staging temp files, fsync(), and SQLite touch writes.
        let content_id = ContentId::from_raw(*blake3::hash(bytes).as_bytes());
        if self.has_object(&content_id) && self.storage.get_cas_object(&content_id)?.is_some() {
            return Ok(content_id);
        }
        self.put_object_reader(Cursor::new(bytes), object_kind)
    }

    pub fn read_object(&self, content_id: &ContentId) -> Result<Vec<u8>, ForgeError> {
        let path = self.object_path(content_id);
        let data = std::fs::read(&path).map_err(|e| {
            ForgeError::InvalidInput(format!("CAS object missing ({}): {e}", path.display()))
        })?;
        let _ = self.storage.touch_cas_object(content_id, now_millis());
        Ok(data)
    }

    pub fn read_object_range(&self, content_id: &ContentId, start: u64, len: usize) -> Result<Vec<u8>, ForgeError> {
        let path = self.object_path(content_id);
        let mut file = File::open(&path).map_err(|e| {
            ForgeError::InvalidInput(format!("CAS object missing ({}): {e}", path.display()))
        })?;
        use std::io::{Seek, SeekFrom};
        if start > 0 {
            let size = file.metadata()?.len();
            if start >= size {
                return Ok(Vec::new());
            }
            file.seek(SeekFrom::Start(start))?;
        }
        let mut out = Vec::new();
        let mut take = std::io::Read::by_ref(&mut file).take(len as u64);
        let _ = take.read_to_end(&mut out)?;
        let _ = self.storage.touch_cas_object(content_id, now_millis());
        Ok(out)
    }

    // ----- Tree objects -------------------------------------------------

    pub fn encode_tree(tree: &TreeObject) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + tree.entries.len() * 48);
        out.extend_from_slice(TREE_MAGIC);
        out.extend_from_slice(&(tree.entries.len() as u32).to_be_bytes());
        for (name, entry) in &tree.entries {
            let name_bytes = name.as_bytes();
            out.extend_from_slice(&(name_bytes.len() as u32).to_be_bytes());
            out.extend_from_slice(name_bytes);
            match entry {
                TreeEntry::File { content, size, mode } => {
                    out.push(b'f');
                    out.extend_from_slice(content.as_bytes());
                    out.extend_from_slice(&size.to_be_bytes());
                    out.extend_from_slice(&mode.to_be_bytes());
                }
                TreeEntry::Directory { tree } => {
                    out.push(b'd');
                    out.extend_from_slice(tree.as_bytes());
                }
                TreeEntry::Symlink { target } => {
                    out.push(b'l');
                    let target_bytes = target.as_bytes();
                    out.extend_from_slice(&(target_bytes.len() as u32).to_be_bytes());
                    out.extend_from_slice(target_bytes);
                }
            }
        }
        out
    }

    pub fn decode_tree(bytes: &[u8]) -> Result<TreeObject, ForgeError> {
        struct Cursor<'a> {
            bytes: &'a [u8],
            pos: usize,
        }
        impl<'a> Cursor<'a> {
            fn take(&mut self, n: usize) -> Result<&'a [u8], ForgeError> {
                if self.pos + n > self.bytes.len() {
                    return Err(ForgeError::InvalidInput("truncated tree object".into()));
                }
                let out = &self.bytes[self.pos..self.pos + n];
                self.pos += n;
                Ok(out)
            }
            fn u8(&mut self) -> Result<u8, ForgeError> {
                Ok(self.take(1)?[0])
            }
            fn u32(&mut self) -> Result<u32, ForgeError> {
                let b = self.take(4)?;
                Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            }
            fn u64(&mut self) -> Result<u64, ForgeError> {
                let b = self.take(8)?;
                Ok(u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
            }
        }
        let mut cursor = Cursor { bytes, pos: 0 };
        if cursor.take(TREE_MAGIC.len())? != TREE_MAGIC {
            return Err(ForgeError::InvalidInput("invalid tree object magic".into()));
        }
        let count = cursor.u32()? as usize;
        if count > MAX_TREE_ENTRIES {
            return Err(ForgeError::InvalidInput("tree object has too many entries".into()));
        }
        let mut tree = TreeObject::new();
        for _ in 0..count {
            let name_len = cursor.u32()? as usize;
            let name_bytes = cursor.take(name_len)?;
            let name = std::str::from_utf8(name_bytes)
                .map_err(|_| ForgeError::InvalidInput("tree entry name is not valid UTF-8".into()))?
                .to_string();
            if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                return Err(ForgeError::InvalidInput(format!("invalid tree entry name: {name}")));
            }
            let kind = cursor.u8()?;
            let entry = match kind {
                b'f' => {
                    let raw: [u8; 32] = cursor.take(32)?.try_into().unwrap();
                    let size = cursor.u64()?;
                    let mode = cursor.u32()?;
                    TreeEntry::File { content: ContentId::from_raw(raw), size, mode }
                }
                b'd' => {
                    let raw: [u8; 32] = cursor.take(32)?.try_into().unwrap();
                    TreeEntry::Directory { tree: ContentId::from_raw(raw) }
                }
                b'l' => {
                    let len = cursor.u32()? as usize;
                    let target = String::from_utf8(cursor.take(len)?.to_vec())
                        .map_err(|_| ForgeError::InvalidInput("symlink target is not valid UTF-8".into()))?;
                    TreeEntry::Symlink { target }
                }
                other => {
                    return Err(ForgeError::InvalidInput(format!("invalid tree entry type: {other}")));
                }
            };
            if tree.entries.insert(name.clone(), entry).is_some() {
                return Err(ForgeError::InvalidInput(format!("duplicate tree entry: {name}")));
            }
        }
        if cursor.pos != bytes.len() {
            return Err(ForgeError::InvalidInput("trailing bytes in tree object".into()));
        }
        Ok(tree)
    }

    pub fn put_tree(&self, tree: &TreeObject) -> Result<ContentId, ForgeError> {
        let bytes = Self::encode_tree(tree);
        self.put_object_bytes(&bytes, "tree")
    }

    pub fn load_tree(&self, id: &ContentId) -> Result<TreeObject, ForgeError> {
        let bytes = self.read_object(id)?;
        Self::decode_tree(&bytes)
    }

    fn normalize_rel_path(path: &str) -> Result<Vec<&str>, ForgeError> {
        if path.is_empty() || path.starts_with('/') || path.contains('\\') {
            return Err(ForgeError::InvalidInput(format!("invalid relative path: {path}")));
        }
        let parts: Vec<&str> = path.split('/').collect();
        if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
            return Err(ForgeError::InvalidInput(format!("invalid relative path: {path}")));
        }
        Ok(parts)
    }

    /// Build a root tree from a leaf map (`path -> File/Symlink`). Identical
    /// subtrees produce identical content ids and are stored only once.
    pub fn build_tree_from_leaves(&self, leaves: &BTreeMap<String, TreeEntry>) -> Result<ContentId, ForgeError> {
        let mut items: Vec<(String, TreeEntry)> = Vec::with_capacity(leaves.len());
        for (path, entry) in leaves {
            Self::normalize_rel_path(path)?;
            if matches!(entry, TreeEntry::Directory { .. }) {
                return Err(ForgeError::InvalidInput(format!(
                    "leaf map may not contain directories: {path}"
                )));
            }
            items.push((path.clone(), entry.clone()));
        }
        items.sort_by(|a, b| a.0.cmp(&b.0));
        let refs: Vec<(&str, TreeEntry)> = items.iter().map(|(p, e)| (p.as_str(), e.clone())).collect();
        self.build_dir(&refs)
    }

    fn build_dir(&self, items: &[(&str, TreeEntry)]) -> Result<ContentId, ForgeError> {
        let mut tree = TreeObject::new();
        let mut i = 0usize;
        while i < items.len() {
            let (path, entry) = &items[i];
            if let Some((head, rest)) = path.split_once('/') {
                let mut group: Vec<(&str, TreeEntry)> = Vec::new();
                let mut j = i;
                while j < items.len() {
                    let (p, e) = &items[j];
                    if let Some((h, r)) = p.split_once('/') {
                        if h == head {
                            group.push((r, e.clone()));
                            j += 1;
                            continue;
                        }
                    }
                    break;
                }
                if tree.entries.contains_key(head) {
                    return Err(ForgeError::InvalidInput(format!(
                        "file/directory name conflict at {head}"
                    )));
                }
                let child = self.build_dir(&group)?;
                tree.entries.insert(head.to_string(), TreeEntry::Directory { tree: child });
                let _ = rest;
                i = j;
            } else {
                tree.entries.insert(head_name(path), entry.clone());
                i += 1;
            }
        }
        self.put_tree(&tree)
    }

    /// Persistent tree update along a single path. Unaffected subtrees keep
    /// their content ids (and are not rewritten).
    pub fn update_tree_file(
        &self,
        root: Option<ContentId>,
        path: &str,
        entry: TreeEntry,
    ) -> Result<ContentId, ForgeError> {
        let parts = Self::normalize_rel_path(path)?;
        if matches!(entry, TreeEntry::Directory { .. }) {
            return Err(ForgeError::InvalidInput("update_tree_file expects a file or symlink entry".into()));
        }
        self.update_tree_parts(root, &parts, entry)
    }

    fn update_tree_parts(
        &self,
        current: Option<ContentId>,
        parts: &[&str],
        entry: TreeEntry,
    ) -> Result<ContentId, ForgeError> {
        let mut tree = match current {
            Some(id) => self.load_tree(&id)?,
            None => TreeObject::new(),
        };
        if parts.len() == 1 {
            tree.entries.insert(parts[0].to_string(), entry);
        } else {
            let child = match tree.entries.get(parts[0]) {
                Some(TreeEntry::Directory { tree }) => Some(*tree),
                Some(_) => {
                    return Err(ForgeError::InvalidInput(format!(
                        "path component is not a directory: {}",
                        parts[0]
                    )))
                }
                None => None,
            };
            let new_child = self.update_tree_parts(child, &parts[1..], entry)?;
            tree.entries.insert(parts[0].to_string(), TreeEntry::Directory { tree: new_child });
        }
        self.put_tree(&tree)
    }

    pub fn remove_tree_file(&self, root: ContentId, path: &str) -> Result<Option<ContentId>, ForgeError> {
        let parts = Self::normalize_rel_path(path)?;
        self.remove_tree_parts(root, &parts)
    }

    fn remove_tree_parts(&self, current: ContentId, parts: &[&str]) -> Result<Option<ContentId>, ForgeError> {
        let mut tree = self.load_tree(&current)?;
        if parts.len() == 1 {
            if tree.entries.remove(parts[0]).is_none() {
                return Err(ForgeError::InvalidInput(format!("path not found in tree: {}", parts[0])));
            }
            return Ok(Some(self.put_tree(&tree)?));
        }
        let child = match tree.entries.get(parts[0]) {
            Some(TreeEntry::Directory { tree }) => *tree,
            Some(_) => {
                return Err(ForgeError::InvalidInput(format!(
                    "path component is not a directory: {}",
                    parts[0]
                )))
            }
            None => {
                return Err(ForgeError::InvalidInput(format!(
                    "path component not found: {}",
                    parts[0]
                )))
            }
        };
        match self.remove_tree_parts(child, &parts[1..])? {
            Some(new_child) => {
                tree.entries.insert(parts[0].to_string(), TreeEntry::Directory { tree: new_child });
                Ok(Some(self.put_tree(&tree)?))
            }
            None => {
                tree.entries.remove(parts[0]);
                Ok(Some(self.put_tree(&tree)?))
            }
        }
    }

    pub fn flatten_tree(&self, root: ContentId) -> Result<BTreeMap<String, TreeEntry>, ForgeError> {
        let mut out = BTreeMap::new();
        self.flatten_into(root, "", 0, &mut out)?;
        Ok(out)
    }

    fn flatten_into(
        &self,
        tree_id: ContentId,
        prefix: &str,
        depth: usize,
        out: &mut BTreeMap<String, TreeEntry>,
    ) -> Result<(), ForgeError> {
        if depth > 64 {
            return Err(ForgeError::InvalidInput("tree nesting exceeds maximum depth".into()));
        }
        let tree = self.load_tree(&tree_id)?;
        for (name, entry) in tree.entries {
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            match entry {
                TreeEntry::Directory { tree } => self.flatten_into(tree, &path, depth + 1, out)?,
                other => {
                    out.insert(path, other);
                }
            }
        }
        Ok(())
    }

    pub fn retain(&self, owner_kind: &str, owner_id: &str, content_id: &ContentId) -> Result<(), ForgeError> {
        if self.storage.get_cas_object(content_id)?.is_none() {
            return Err(ForgeError::InvalidInput(format!(
                "cannot retain unknown CAS object: {content_id}"
            )));
        }
        self.storage.insert_cas_reference(owner_kind, owner_id, content_id)?;
        Ok(())
    }

    pub fn release(&self, owner_kind: &str, owner_id: &str, content_id: &ContentId) -> Result<bool, ForgeError> {
        Ok(self.storage.release_cas_reference(owner_kind, owner_id, content_id)?)
    }

    /// Remove leftover staging files (e.g. from a crashed capture). Files newer
    /// than `older_than_ms` are kept to avoid racing an active writer.
    pub fn cleanup_staging(&self, older_than_ms: i64) -> Result<usize, ForgeError> {
        let dir = self.root.join("staging");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Ok(0);
        };
        let now = now_millis();
        let mut removed = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let age = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| now - d.as_millis() as i64)
                .unwrap_or(i64::MAX);
            if age >= older_than_ms {
                if std::fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// Mark-and-sweep GC for the Fabric CAS. Roots are all project snapshots,
    /// explicit CAS references and existing artifact metadata. Objects younger
    /// than `grace_ms` are never deleted (creation barrier).
    pub fn gc(&self, grace_ms: i64, dry_run: bool) -> Result<CasGcReport, ForgeError> {
        let now = now_millis();
        let mut reachable: BTreeSet<ContentId> = BTreeSet::new();
        let mut stack: Vec<ContentId> = Vec::new();
        for snapshot in self.storage.list_project_snapshots(None, 1_000_000)? {
            stack.push(snapshot.root_tree);
        }
        for artifact in self.storage.list_artifacts(1_000_000)? {
            if let Some(id) = ContentId::parse_hex(&artifact.content_id) {
                stack.push(id);
            }
        }
        // Explicit references.
        for obj in self.storage.list_cas_objects(None, 1_000_000)? {
            let refs = self.storage.list_cas_references_for_content(&obj.content_id)?;
            if !refs.is_empty() {
                stack.push(obj.content_id);
            }
        }
        while let Some(id) = stack.pop() {
            if !reachable.insert(id) {
                continue;
            }
            let Some(record) = self.storage.get_cas_object(&id)? else { continue };
            if record.object_kind == "tree" {
                if let Ok(tree) = self.load_tree(&id) {
                    for entry in tree.entries.values() {
                        match entry {
                            TreeEntry::Directory { tree } => stack.push(*tree),
                            TreeEntry::File { content, .. } => stack.push(*content),
                            TreeEntry::Symlink { .. } => {}
                        }
                    }
                }
            }
        }
        // Keep SQLite deletion and unlink together with respect to merge publication.
        let _sweep = if dry_run {
            None
        } else {
            let guard = self.gc_lock()?;
            guard.lock()?;
            Some(guard)
        };
        let mut report = CasGcReport { dry_run, ..Default::default() };
        for obj in self.storage.list_cas_objects(None, 1_000_000)? {
            if reachable.contains(&obj.content_id) {
                report.reachable_objects += 1;
                continue;
            }
            if now - obj.created_at < grace_ms {
                report.skipped_young += 1;
                continue;
            }
            report.unreferenced_objects += 1;
            report.bytes_reclaimable += obj.size_bytes;
            if !dry_run {
                let path = self.object_path(&obj.content_id);
                if self.storage.delete_unreferenced_cas_object(&obj.content_id)? {
                    if path.is_file() {
                        let _ = std::fs::remove_file(&path);
                    }
                    report.deleted_objects += 1;
                }
            }
        }
        Ok(report)
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CasGcReport {
    pub dry_run: bool,
    pub reachable_objects: usize,
    pub unreferenced_objects: usize,
    pub skipped_young: usize,
    pub deleted_objects: usize,
    pub bytes_reclaimable: u64,
}


mod snapshot;
use snapshot::*;
pub use snapshot::diff_leaf_maps;

#[cfg(test)]
#[path = "cas_tests.rs"]
mod tests;
