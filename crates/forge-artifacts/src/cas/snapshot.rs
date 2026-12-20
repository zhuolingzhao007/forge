use super::*;

impl ObjectStore {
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

}

pub(super) fn head_name(path: &str) -> String {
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

pub(super) fn leaf_content(entry: &TreeEntry) -> Option<ContentId> {
    match entry {
        TreeEntry::File { content, .. } => Some(*content),
        _ => None,
    }
}

pub(super) fn leaf_size(entry: &TreeEntry) -> Option<u64> {
    match entry {
        TreeEntry::File { size, .. } => Some(*size),
        _ => None,
    }
}

pub(super) fn leaf_mode(entry: &TreeEntry) -> Option<u32> {
    match entry {
        TreeEntry::File { mode, .. } => Some(*mode),
        _ => None,
    }
}

pub(super) fn file_mode(meta: &std::fs::Metadata) -> u32 {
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

pub(super) fn is_git_repo(root: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub(super) fn git_output(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git").args(args).current_dir(root).output().ok()?;
    if output.status.success() {
        Some(output.stdout)
    } else {
        None
    }
}

pub(super) fn git_file_list(root: &Path) -> Option<Vec<String>> {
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

pub(super) fn capture_git_baseline(root: &Path) -> Option<GitBaseline> {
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

pub(super) fn walk_files(root: &Path, dir: &Path, out: &mut Vec<String>, skipped_non_utf8: &mut usize) {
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

