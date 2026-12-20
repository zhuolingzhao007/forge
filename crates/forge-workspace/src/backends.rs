//! Pluggable workspace backends (Forge 2.0 Batch 06 / section 28).
//!
//! `SharedWorkspaceBackend`, `NativeCloneBackend` (APFS CoW on macOS with copy
//! fallback) and `GitWorktreeBackend` implement the same `WorkspaceBackend`
//! boundary. Base snapshots are content manifests (path -> BLAKE3), used for
//! diffing and cross-backend contract tests. LayerFS and remote backends are not
//! implemented in this build.

use crate::WorkspaceManager;
use async_trait::async_trait;
use forge_domain::{now_millis, ForgeError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tokio::process::Command;

const SKIP_DIRS: &[&str] = &[
    ".git", "target", "node_modules", "dist", ".nsh", ".forge", ".build", ".swiftpm",
    "DerivedData", "__pycache__", ".venv", ".pytest_cache", ".cache",
];
const TOP_SKIP_DIRS: &[&str] = &[
    "target", "node_modules", "dist", ".nsh", ".forge", ".build", ".swiftpm", "DerivedData",
    ".cache",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BackendCapabilities {
    pub id: String,
    pub independent_file_view: bool,
    pub independent_git: bool,
    pub copy_on_write: bool,
    pub requires_git: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BaseSnapshotOptions {
    /// Include gitignored files in the base manifest (default: git-aware list).
    #[serde(default)]
    pub include_ignored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BaseSnapshot {
    pub id: String,
    pub root: PathBuf,
    /// Relative path -> BLAKE3 digest (or `symlink:<target>`).
    pub manifest: BTreeMap<String, String>,
    pub git_head: Option<String>,
    pub fingerprint: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceHandle {
    pub id: String,
    pub backend: String,
    pub root: PathBuf,
    pub base_root: PathBuf,
    pub base_snapshot: BaseSnapshot,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceSnapshot {
    pub id: String,
    pub root: PathBuf,
    pub manifest: BTreeMap<String, String>,
    pub file_count: usize,
    pub fingerprint: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkspaceChange {
    Created { path: String, after: String },
    Modified { path: String, before: String, after: String },
    Deleted { path: String, before: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceDiff {
    pub changes: Vec<WorkspaceChange>,
    pub fingerprint: String,
}

#[async_trait]
pub trait WorkspaceBackend: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> BackendCapabilities;
    async fn probe(&self, root: &Path) -> Result<BackendCapabilities, ForgeError>;
    async fn create_base(&self, root: &Path, options: &BaseSnapshotOptions) -> Result<BaseSnapshot, ForgeError>;
    async fn fork(&self, base: &BaseSnapshot, dest: &Path) -> Result<WorkspaceHandle, ForgeError>;
    async fn checkpoint(&self, handle: &WorkspaceHandle) -> Result<WorkspaceSnapshot, ForgeError>;
    async fn diff(&self, handle: &WorkspaceHandle) -> Result<WorkspaceDiff, ForgeError>;
    async fn release(&self, handle: WorkspaceHandle) -> Result<(), ForgeError>;
}

pub fn default_backend_ids() -> &'static [&'static str] {
    &["git-worktree", "native-clone", "shared"]
}

pub fn backend_by_id(id: &str) -> Option<Box<dyn WorkspaceBackend>> {
    match id {
        "shared" | "shared-workspace" => Some(Box::new(SharedWorkspaceBackend)),
        "native-clone" | "apfs-clone" => Some(Box::new(NativeCloneBackend)),
        "git-worktree" | "worktree" => Some(Box::new(GitWorktreeBackend)),
        _ => None,
    }
}

fn manifest_fingerprint(manifest: &BTreeMap<String, String>) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, hash) in manifest {
        hasher.update(path.as_bytes());
        hasher.update(b"\0");
        hasher.update(hash.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

fn changes_fingerprint(changes: &[WorkspaceChange]) -> String {
    let canonical = serde_json::to_string(changes).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()
}

fn is_skipped_name(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || name == ".DS_Store" || name.starts_with("._")
}

/// Copy/clone skips build caches but keeps `.git` so native clones remain valid
/// Git workspaces.
fn is_skipped_copy_name(name: &str) -> bool {
    TOP_SKIP_DIRS.contains(&name) || name == ".DS_Store" || name.starts_with("._")
}

fn hash_file(path: &Path) -> Result<String, ForgeError> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            let target = std::fs::read_link(path)?;
            return Ok(format!("symlink:{}", target.to_string_lossy()));
        }
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        use std::io::Read;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn walk_manifest(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> Result<(), ForgeError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if is_skipped_name(name) {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, hash_file(&path)?);
        } else if meta.is_dir() {
            walk_manifest(root, &path, out)?;
        }
    }
    Ok(())
}

async fn git_listing(root: &Path) -> Option<Vec<String>> {
    let output = Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut files = Vec::new();
    for part in output.stdout.split(|b| *b == 0) {
        if part.is_empty() {
            continue;
        }
        files.push(String::from_utf8_lossy(part).into_owned());
    }
    Some(files)
}

async fn capture_manifest(root: &Path, include_ignored: bool) -> Result<BTreeMap<String, String>, ForgeError> {
    let mut manifest = BTreeMap::new();
    if !include_ignored && WorkspaceManager::is_git_repo(root).await {
        if let Some(files) = git_listing(root).await {
            for rel in files {
                let path = root.join(&rel);
                let meta = match std::fs::symlink_metadata(&path) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if meta.is_dir() {
                    continue;
                }
                if meta.is_file() || meta.file_type().is_symlink() {
                    manifest.insert(rel.replace('\\', "/"), hash_file(&path)?);
                }
            }
            return Ok(manifest);
        }
    }
    walk_manifest(root, root, &mut manifest)?;
    Ok(manifest)
}

async fn capture_base(root: &Path, options: &BaseSnapshotOptions) -> Result<BaseSnapshot, ForgeError> {
    let root = root.canonicalize()?;
    let manifest = capture_manifest(&root, options.include_ignored).await?;
    let fingerprint = manifest_fingerprint(&manifest);
    let git_head = WorkspaceManager::head(&root).await.ok().flatten();
    Ok(BaseSnapshot {
        id: format!("snap-{}", uuid::Uuid::new_v4()),
        root,
        manifest,
        git_head,
        fingerprint,
        created_at: now_millis(),
    })
}

fn compute_diff(base: &BTreeMap<String, String>, current: &BTreeMap<String, String>) -> WorkspaceDiff {
    let mut changes = Vec::new();
    for (path, hash) in current {
        match base.get(path) {
            None => changes.push(WorkspaceChange::Created { path: path.clone(), after: hash.clone() }),
            Some(before) if before != hash => changes.push(WorkspaceChange::Modified {
                path: path.clone(),
                before: before.clone(),
                after: hash.clone(),
            }),
            _ => {}
        }
    }
    for (path, hash) in base {
        if !current.contains_key(path) {
            changes.push(WorkspaceChange::Deleted { path: path.clone(), before: hash.clone() });
        }
    }
    let fingerprint = changes_fingerprint(&changes);
    WorkspaceDiff { changes, fingerprint }
}

async fn make_snapshot(handle: &WorkspaceHandle, include_ignored: bool) -> Result<WorkspaceSnapshot, ForgeError> {
    let manifest = capture_manifest(&handle.root, include_ignored).await?;
    let fingerprint = manifest_fingerprint(&manifest);
    Ok(WorkspaceSnapshot {
        id: format!("snap-{}", uuid::Uuid::new_v4()),
        root: handle.root.clone(),
        file_count: manifest.len(),
        manifest,
        fingerprint,
        created_at: now_millis(),
    })
}

async fn run_git(root: &Path, args: &[&str]) -> Result<(), ForgeError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .await
        .map_err(|e| ForgeError::Command(format!("git failed to start: {e}")))?;
    if !output.status.success() {
        return Err(ForgeError::Command(format!(
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

fn copy_tree_filtered(src: &Path, dest: &Path) -> Result<(), ForgeError> {
    std::fs::create_dir_all(dest)?;
    let entries = std::fs::read_dir(src)?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if is_skipped_copy_name(name) {
            continue;
        }
        let dst = dest.join(name);
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&path)?;
            #[cfg(unix)]
            {
                let _ = std::fs::remove_file(&dst);
                std::os::unix::fs::symlink(target, &dst)?;
            }
            #[cfg(not(unix))]
            {
                let _ = target;
            }
        } else if meta.is_dir() {
            copy_tree_filtered(&path, &dst)?;
        } else if meta.is_file() {
            std::fs::copy(&path, &dst)?;
        }
    }
    Ok(())
}

async fn clone_tree_filtered(src: &Path, dest: &Path) -> Result<(), ForgeError> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    std::fs::create_dir_all(dest)?;
    #[cfg(target_os = "macos")]
    {
        let entries = std::fs::read_dir(src)?;
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        let mut all_ok = true;
        for path in paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_skipped_copy_name(name) {
                continue;
            }
            let output = Command::new("cp")
                .arg("-cR")
                .arg(&path)
                .arg(dest)
                .output()
                .await;
            match output {
                Ok(o) if o.status.success() => {}
                _ => {
                    all_ok = false;
                    break;
                }
            }
        }
        if all_ok {
            return Ok(());
        }
        // fall back to a plain copy if APFS cloning is unavailable or fails
        let _ = std::fs::remove_dir_all(dest);
    }
    copy_tree_filtered(src, dest)
}

async fn ensure_worktree_base(project_root: &Path, dest: &Path) -> Result<(), ForgeError> {
    if !WorkspaceManager::is_git_repo(project_root).await {
        return Err(ForgeError::InvalidInput(format!(
            "git-worktree backend requires a git repository: {}",
            project_root.display()
        )));
    }
    WorkspaceManager::prepare_worktree(project_root, dest).await
}

#[derive(Debug, Default)]
pub struct SharedWorkspaceBackend;

#[async_trait]
impl WorkspaceBackend for SharedWorkspaceBackend {
    fn id(&self) -> &'static str {
        "shared"
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            id: self.id().into(),
            independent_file_view: false,
            independent_git: true,
            copy_on_write: false,
            requires_git: false,
        }
    }

    async fn probe(&self, _root: &Path) -> Result<BackendCapabilities, ForgeError> {
        Ok(self.capabilities())
    }

    async fn create_base(&self, root: &Path, options: &BaseSnapshotOptions) -> Result<BaseSnapshot, ForgeError> {
        capture_base(root, options).await
    }

    async fn fork(&self, base: &BaseSnapshot, _dest: &Path) -> Result<WorkspaceHandle, ForgeError> {
        Ok(WorkspaceHandle {
            id: format!("ws-{}", uuid::Uuid::new_v4()),
            backend: self.id().into(),
            root: base.root.clone(),
            base_root: base.root.clone(),
            base_snapshot: base.clone(),
            created_at: now_millis(),
        })
    }

    async fn checkpoint(&self, handle: &WorkspaceHandle) -> Result<WorkspaceSnapshot, ForgeError> {
        make_snapshot(handle, false).await
    }

    async fn diff(&self, handle: &WorkspaceHandle) -> Result<WorkspaceDiff, ForgeError> {
        let current = capture_manifest(&handle.root, false).await?;
        Ok(compute_diff(&handle.base_snapshot.manifest, &current))
    }

    async fn release(&self, _handle: WorkspaceHandle) -> Result<(), ForgeError> {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct NativeCloneBackend;

#[async_trait]
impl WorkspaceBackend for NativeCloneBackend {
    fn id(&self) -> &'static str {
        "native-clone"
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            id: self.id().into(),
            independent_file_view: true,
            independent_git: true,
            copy_on_write: cfg!(target_os = "macos"),
            requires_git: false,
        }
    }

    async fn probe(&self, _root: &Path) -> Result<BackendCapabilities, ForgeError> {
        Ok(self.capabilities())
    }

    async fn create_base(&self, root: &Path, options: &BaseSnapshotOptions) -> Result<BaseSnapshot, ForgeError> {
        capture_base(root, options).await
    }

    async fn fork(&self, base: &BaseSnapshot, dest: &Path) -> Result<WorkspaceHandle, ForgeError> {
        let dest = if dest.is_absolute() {
            dest.to_path_buf()
        } else {
            std::env::current_dir()?.join(dest)
        };
        clone_tree_filtered(&base.root, &dest).await?;
        Ok(WorkspaceHandle {
            id: format!("ws-{}", uuid::Uuid::new_v4()),
            backend: self.id().into(),
            root: dest,
            base_root: base.root.clone(),
            base_snapshot: base.clone(),
            created_at: now_millis(),
        })
    }

    async fn checkpoint(&self, handle: &WorkspaceHandle) -> Result<WorkspaceSnapshot, ForgeError> {
        make_snapshot(handle, false).await
    }

    async fn diff(&self, handle: &WorkspaceHandle) -> Result<WorkspaceDiff, ForgeError> {
        let current = capture_manifest(&handle.root, false).await?;
        Ok(compute_diff(&handle.base_snapshot.manifest, &current))
    }

    async fn release(&self, handle: WorkspaceHandle) -> Result<(), ForgeError> {
        if handle.root != handle.base_root && handle.root.exists() {
            std::fs::remove_dir_all(&handle.root)?;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct GitWorktreeBackend;

#[async_trait]
impl WorkspaceBackend for GitWorktreeBackend {
    fn id(&self) -> &'static str {
        "git-worktree"
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            id: self.id().into(),
            independent_file_view: true,
            independent_git: true,
            copy_on_write: false,
            requires_git: true,
        }
    }

    async fn probe(&self, root: &Path) -> Result<BackendCapabilities, ForgeError> {
        if !WorkspaceManager::is_git_repo(root).await {
            return Err(ForgeError::InvalidInput(format!(
                "git-worktree backend requires a git repository: {}",
                root.display()
            )));
        }
        Ok(self.capabilities())
    }

    async fn create_base(&self, root: &Path, options: &BaseSnapshotOptions) -> Result<BaseSnapshot, ForgeError> {
        if !WorkspaceManager::is_git_repo(root).await {
            return Err(ForgeError::InvalidInput(format!(
                "git-worktree backend requires a git repository: {}",
                root.display()
            )));
        }
        capture_base(root, options).await
    }

    async fn fork(&self, base: &BaseSnapshot, dest: &Path) -> Result<WorkspaceHandle, ForgeError> {
        let dest = if dest.is_absolute() {
            dest.to_path_buf()
        } else {
            std::env::current_dir()?.join(dest)
        };
        ensure_worktree_base(&base.root, &dest).await?;
        let root = dest.canonicalize().unwrap_or(dest);
        Ok(WorkspaceHandle {
            id: format!("ws-{}", uuid::Uuid::new_v4()),
            backend: self.id().into(),
            root,
            base_root: base.root.clone(),
            base_snapshot: base.clone(),
            created_at: now_millis(),
        })
    }

    async fn checkpoint(&self, handle: &WorkspaceHandle) -> Result<WorkspaceSnapshot, ForgeError> {
        make_snapshot(handle, false).await
    }

    async fn diff(&self, handle: &WorkspaceHandle) -> Result<WorkspaceDiff, ForgeError> {
        let current = capture_manifest(&handle.root, false).await?;
        Ok(compute_diff(&handle.base_snapshot.manifest, &current))
    }

    async fn release(&self, handle: WorkspaceHandle) -> Result<(), ForgeError> {
        if handle.root.exists() {
            WorkspaceManager::remove_worktree(&handle.base_root, &handle.root, true).await?;
        }
        let _ = run_git(&handle.base_root, &["worktree", "prune"]).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
        assert!(backend_by_id("layerfs").is_none());
    }
}
