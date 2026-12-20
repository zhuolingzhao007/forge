//! Forge Fabric CAS: immutable blobs, deterministic tree objects and project
//! snapshots captured from the effective working tree (including dirty and
//! untracked files).
//!
//! Content lives under `$FORGE_HOME/objects/b3/<first two hex>/<rest>` — the
//! same physical namespace used by `ArtifactStore`; `cas_objects` is the shared
//! metadata index and `artifacts` remains the domain-level metadata for
//! user-facing artifacts.

use forge_domain::*;
use forge_store::Storage;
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
    storage: Arc<Storage>,
    max_bytes: u64,
}

impl ObjectStore {
    pub fn new(data_dir: impl AsRef<Path>, storage: Arc<Storage>) -> Self {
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

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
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
        self.put_object_reader(Cursor::new(bytes), "blob")
    }

    pub fn put_blob_file(&self, path: impl AsRef<Path>) -> Result<ContentId, ForgeError> {
        let file = File::open(path.as_ref())?;
        self.put_object_reader(file, "blob")
    }

    pub fn put_object_bytes(&self, bytes: &[u8], object_kind: &str) -> Result<ContentId, ForgeError> {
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

    // ----- Project snapshots -------------------------------------------

    pub fn capture_snapshot(
        &self,
        project_id: &ProjectId,
        root: impl AsRef<Path>,
        options: &CaptureOptions,
    ) -> Result<ProjectSnapshot, ForgeError> {
        let root = root.as_ref().canonicalize()?;
        if !root.is_dir() {
            return Err(ForgeError::InvalidInput(format!("not a directory: {}", root.display())));
        }
        let git_repo = is_git_repo(&root);
        let use_git = git_repo && !options.include_ignored && options.mode != SnapshotCaptureMode::Full;
        let mut skipped_large: Vec<String> = Vec::new();
        let mut skipped_non_utf8: usize = 0;
        let mut skipped_unreadable: Vec<String> = Vec::new();

        let file_list = if use_git {
            git_file_list(&root)
        } else {
            None
        };
        let (files, strategy) = match file_list {
            Some(list) => (list, "git"),
            None => {
                let mut list = Vec::new();
                walk_files(&root, &root, &mut list, &mut skipped_non_utf8);
                (list, "walk")
            }
        };

        let mut leaves: BTreeMap<String, TreeEntry> = BTreeMap::new();
        for rel in files {
            if rel.is_empty() || rel.starts_with(".git/") || rel == ".DS_Store" || rel.starts_with("._") {
                continue;
            }
            let full = root.join(&rel);
            let meta = match std::fs::symlink_metadata(&full) {
                Ok(m) => m,
                Err(_) => continue, // tracked file deleted in the working tree
            };
            if meta.file_type().is_symlink() {
                match std::fs::read_link(&full) {
                    Ok(target) => {
                        let target = target.to_string_lossy().into_owned();
                        leaves.insert(rel, TreeEntry::Symlink { target });
                    }
                    Err(_) => skipped_unreadable.push(rel),
                }
            } else if meta.is_file() {
                let size = meta.len();
                if size > self.max_bytes {
                    skipped_large.push(rel);
                    continue;
                }
                match std::fs::read(&full) {
                    Ok(bytes) => {
                        let content = self.put_blob_bytes(&bytes)?;
                        let mode = file_mode(&meta);
                        leaves.insert(rel, TreeEntry::File { content, size, mode });
                    }
                    Err(_) => skipped_unreadable.push(rel),
                }
            }
        }

        let root_tree = self.build_tree_from_leaves(&leaves)?;
        let source = match options.mode {
            SnapshotCaptureMode::Full => SnapshotSource::Full,
            SnapshotCaptureMode::Incremental => SnapshotSource::Incremental,
            SnapshotCaptureMode::GitBaseline => {
                if use_git {
                    SnapshotSource::GitBaseline
                } else {
                    SnapshotSource::Full
                }
            }
        };
        let git = if git_repo { capture_git_baseline(&root) } else { None };
        let metadata = json!({
            "file_count": leaves.len(),
            "capture_strategy": strategy,
            "mode": options.mode.as_str(),
            "include_ignored": options.include_ignored,
            "skipped_large": skipped_large,
            "skipped_non_utf8": skipped_non_utf8,
            "skipped_unreadable": skipped_unreadable,
            "git_available": git_repo,
        });
        let snapshot = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: project_id.clone(),
            root_tree,
            parent: options.parent.clone(),
            source,
            git,
            metadata,
            created_at: now_millis(),
        };
        self.storage.insert_project_snapshot(&snapshot)?;
        Ok(snapshot)
    }

    pub fn get_snapshot(&self, id: &str) -> Result<ProjectSnapshot, ForgeError> {
        self.storage
            .get_project_snapshot(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("snapshot not found: {id}")))
    }

    pub fn list_snapshots(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<ProjectSnapshot>, ForgeError> {
        Ok(self.storage.list_project_snapshots(project_id, limit)?)
    }

    pub fn latest_snapshot(&self, project_id: &str) -> Result<Option<ProjectSnapshot>, ForgeError> {
        Ok(self.storage.latest_project_snapshot(project_id)?)
    }

    pub fn read_snapshot_file(&self, snapshot_id: &str, path: &str) -> Result<Vec<u8>, ForgeError> {
        let snapshot = self.get_snapshot(snapshot_id)?;
        let parts = Self::normalize_rel_path(path)?;
        let mut current = snapshot.root_tree;
        for (idx, part) in parts.iter().enumerate() {
            let tree = self.load_tree(&current)?;
            let entry = tree.entries.get(*part).ok_or_else(|| {
                ForgeError::InvalidInput(format!("path not found in snapshot: {path}"))
            })?;
            if idx + 1 == parts.len() {
                return match entry {
                    TreeEntry::File { content, .. } => self.read_object(content),
                    TreeEntry::Symlink { target } => Ok(target.as_bytes().to_vec()),
                    TreeEntry::Directory { .. } => Err(ForgeError::InvalidInput(format!(
                        "path is a directory: {path}"
                    ))),
                };
            }
            current = match entry {
                TreeEntry::Directory { tree } => *tree,
                _ => {
                    return Err(ForgeError::InvalidInput(format!(
                        "path component is not a directory: {part}"
                    )))
                }
            };
        }
        Err(ForgeError::InvalidInput(format!("path not found in snapshot: {path}")))
    }

    pub fn diff_snapshots(&self, from_id: &str, to_id: &str) -> Result<SnapshotDiff, ForgeError> {
        let from = self.get_snapshot(from_id)?;
        let to = self.get_snapshot(to_id)?;
        let left = self.flatten_tree(from.root_tree)?;
        let right = self.flatten_tree(to.root_tree)?;
        let changes = diff_leaf_maps(&left, &right);
        Ok(SnapshotDiff::new(from.id, to.id, changes))
    }

    /// Verify that every tree/blob reachable from a snapshot exists in the CAS.
    pub fn verify_snapshot(&self, snapshot_id: &str) -> Result<SnapshotIntegrity, ForgeError> {
        let snapshot = self.get_snapshot(snapshot_id)?;
        let mut checked = 0usize;
        let mut missing = Vec::new();
        let mut corrupt = Vec::new();
        let mut visited_trees = BTreeSet::new();
        self.verify_tree(snapshot.root_tree, 0, &mut checked, &mut missing, &mut corrupt, &mut visited_trees);
        Ok(SnapshotIntegrity {
            ok: missing.is_empty() && corrupt.is_empty(),
            checked_objects: checked,
            missing,
            corrupt,
        })
    }

    fn verify_tree(
        &self,
        tree_id: ContentId,
        depth: usize,
        checked: &mut usize,
        missing: &mut Vec<String>,
        corrupt: &mut Vec<String>,
        visited: &mut BTreeSet<ContentId>,
    ) {
        if depth > 64 || !visited.insert(tree_id) {
            return;
        }
        *checked += 1;
        if self.storage.get_cas_object(&tree_id).ok().flatten().is_none() {
            missing.push(tree_id.to_hex());
            return;
        }
        let tree = match self.load_tree(&tree_id) {
            Ok(t) => t,
            Err(_) => {
                corrupt.push(tree_id.to_hex());
                return;
            }
        };
        for entry in tree.entries.values() {
            match entry {
                TreeEntry::Directory { tree } => {
                    self.verify_tree(*tree, depth + 1, checked, missing, corrupt, visited);
                }
                TreeEntry::File { content, size, .. } => {
                    *checked += 1;
                    match self.storage.get_cas_object(content).ok().flatten() {
                        None => missing.push(content.to_hex()),
                        Some(record) if record.size_bytes != *size => corrupt.push(content.to_hex()),
                        Some(_) if !self.has_object(content) => missing.push(content.to_hex()),
                        _ => {}
                    }
                }
                TreeEntry::Symlink { .. } => {}
            }
        }
    }

    // ----- References and staging recovery -----------------------------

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

fn head_name(path: &str) -> String {
    path.to_string()
}

/// Compare two flattened leaf maps (`path -> File/Symlink`) and produce sorted
/// snapshot changes. Used by both filesystem snapshots and virtual layers.
pub fn diff_leaf_maps(
    left: &BTreeMap<String, TreeEntry>,
    right: &BTreeMap<String, TreeEntry>,
) -> Vec<SnapshotChange> {
    let mut changes = Vec::new();
    let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
    for key in keys {
        match (left.get(key), right.get(key)) {
            (None, Some(after)) => changes.push(SnapshotChange {
                path: key.clone(),
                kind: SnapshotChangeKind::Created,
                before: None,
                after: leaf_content(after),
                before_size: None,
                after_size: leaf_size(after),
                before_mode: None,
                after_mode: leaf_mode(after),
            }),
            (Some(before), None) => changes.push(SnapshotChange {
                path: key.clone(),
                kind: SnapshotChangeKind::Deleted,
                before: leaf_content(before),
                after: None,
                before_size: leaf_size(before),
                after_size: None,
                before_mode: leaf_mode(before),
                after_mode: None,
            }),
            (Some(before), Some(after)) if before != after => changes.push(SnapshotChange {
                path: key.clone(),
                kind: SnapshotChangeKind::Modified,
                before: leaf_content(before),
                after: leaf_content(after),
                before_size: leaf_size(before),
                after_size: leaf_size(after),
                before_mode: leaf_mode(before),
                after_mode: leaf_mode(after),
            }),
            _ => {}
        }
    }
    changes
}

fn leaf_content(entry: &TreeEntry) -> Option<ContentId> {
    match entry {
        TreeEntry::File { content, .. } => Some(*content),
        _ => None,
    }
}

fn leaf_size(entry: &TreeEntry) -> Option<u64> {
    match entry {
        TreeEntry::File { size, .. } => Some(*size),
        _ => None,
    }
}

fn leaf_mode(entry: &TreeEntry) -> Option<u32> {
    match entry {
        TreeEntry::File { mode, .. } => Some(*mode),
        _ => None,
    }
}

fn file_mode(meta: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        0o644
    }
}

fn is_git_repo(root: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn git_output(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git").args(args).current_dir(root).output().ok()?;
    if output.status.success() {
        Some(output.stdout)
    } else {
        None
    }
}

fn git_file_list(root: &Path) -> Option<Vec<String>> {
    let stdout = git_output(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let mut files = Vec::new();
    for part in stdout.split(|b| *b == 0) {
        if part.is_empty() {
            continue;
        }
        if let Ok(rel) = std::str::from_utf8(part) {
            files.push(rel.to_string());
        }
    }
    Some(files)
}

fn capture_git_baseline(root: &Path) -> Option<GitBaseline> {
    let head = git_output(root, &["rev-parse", "--verify", "HEAD"])
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
        .filter(|s| !s.is_empty());
    let status = git_output(root, &["status", "--porcelain=v1", "-z"]).unwrap_or_default();
    let mut dirty_paths = Vec::new();
    let mut untracked_paths = Vec::new();
    let mut parts = status.split(|b| *b == 0).filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        if entry.len() < 3 {
            continue;
        }
        let code = &entry[..2];
        let path = String::from_utf8_lossy(&entry[3..]).into_owned();
        if code == b"??" {
            untracked_paths.push(path);
        } else {
            dirty_paths.push(path);
            // Rename/copy entries have a second path field.
            if code.contains(&b'R') || code.contains(&b'C') {
                let _ = parts.next();
            }
        }
    }
    let dirty = !dirty_paths.is_empty() || !untracked_paths.is_empty();
    Some(GitBaseline { head, dirty, dirty_paths, untracked_paths })
}

fn walk_files(root: &Path, dir: &Path, out: &mut Vec<String>, skipped_non_utf8: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            *skipped_non_utf8 += 1;
            continue;
        };
        if SKIP_DIRS.contains(&name) || name == ".DS_Store" || name.starts_with("._") {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || meta.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                if let Some(rel) = rel.to_str() {
                    out.push(rel.replace('\\', "/"));
                } else {
                    *skipped_non_utf8 += 1;
                }
            }
        } else if meta.is_dir() {
            walk_files(root, &path, out, skipped_non_utf8);
        }
    }
    out.sort();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        let orphan = store2.put_blob_bytes(orphan_bytes).unwrap();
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
}
