//! Fixed-slot native workspace isolation pool using copy-on-write (`clonefile` via `cp -c` on
//! macOS APFS, regular copy fallback elsewhere).
//!
//! Designed from first principles to replace slow external LayerFS/NFSv3 mounts and prevent
//! cross-worker compile contamination in parallel missions:
//! - Fixed slot paths (`<base>/<project_hash>/slot-0..K`) keep `huacnlee/cargo` incremental
//!   caches warm without leaking unbounded `~/.cargo/targets/<hash>` directories.
//! - Copies ONLY tracked + unignored source files (skipping `target/`, `node_modules/`, `.nsh/`,
//!   `.codegraph/`, `dist/`, `.forge/`) and symlinks `node_modules` when present.
//! - Mission merges pin the verified result independently of slot reuse.

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use forge_domain::{ContentId, ForgeError};
use forge_store::MergeVersion;

mod merge;
pub use merge::MergeWorkspace;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    ".nsh",
    ".codegraph",
    ".forge",
    ".build",
    "DerivedData",
    ".venv",
    ".cache",
];

pub struct SlotPool {
    base_dir: PathBuf,
    max_slots: usize,
}

#[derive(Debug)]
pub struct WorkspaceSlot {
    _lock: File,
    baseline: HashMap<PathBuf, MergeVersion>,
    root_identity: Option<(u64, u64)>,
    slot_index: usize,
    pub path: PathBuf,
    pub project_root: PathBuf,
}

impl WorkspaceSlot {
    pub fn index(&self) -> usize {
        self.slot_index
    }

    /// Copy verified changed files from this isolated slot back to `project_root`.
    /// Files deleted inside the slot are removed from `project_root`.
    pub fn merge_back(&self, changed_files: &[String]) -> Result<usize, ForgeError> {
        self.merge_checked(changed_files, || Ok(()))
    }

    pub fn merge_checked(
        &self,
        changed_files: &[String],
        check_owner: impl Fn() -> Result<(), ForgeError>,
    ) -> Result<usize, ForgeError> {
        let merge = self.capture(changed_files, None)?;
        let lock = open_lock(self.path.with_file_name("merge.lock"))?;
        lock.lock()?;
        merge::install(&merge, |_, rel| self.path.join(rel), check_owner, false, |_| {})
    }

    pub fn release(self) {
        drop(self);
    }
}

impl SlotPool {
    pub fn new(base_dir: impl Into<PathBuf>, max_slots: usize) -> Self {
        Self {
            base_dir: base_dir.into(),
            max_slots: max_slots.max(1),
        }
    }

    /// Acquire an idle fixed-path slot for `project_root` asynchronously on Tokio's blocking pool
    /// so directory scanning and file cloning never stall async executor threads.
    pub async fn acquire_async(&self, project_root: PathBuf) -> Result<WorkspaceSlot, ForgeError> {
        loop {
            let pool = SlotPool::new(self.base_dir.clone(), self.max_slots);
            let root = project_root.clone();
            let slot = tokio::task::spawn_blocking(move || pool.try_acquire(&root))
                .await
                .map_err(|e| ForgeError::Other(format!("slot acquire task failed: {e}")))??;
            if let Some(slot) = slot {
                return Ok(slot);
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    pub fn acquire(&self, project_root: &Path) -> Result<WorkspaceSlot, ForgeError> {
        self.try_acquire(project_root)?.ok_or_else(|| {
            ForgeError::Other(format!(
                "all {} workspace slots busy for {}",
                self.max_slots,
                project_root.display()
            ))
        })
    }

    fn try_acquire(&self, project_root: &Path) -> Result<Option<WorkspaceSlot>, ForgeError> {
        let root = project_root.canonicalize()?;
        let pool_key = pool_dir(&self.base_dir, &root);
        std::fs::create_dir_all(&pool_key)?;
        for slot_index in 0..self.max_slots {
            let lock = open_lock(pool_key.join(format!("slot-{slot_index}.lock")))?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(err)) => return Err(err.into()),
            }
            let path = pool_key.join(format!("slot-{slot_index}"));
            let merge_lock = open_lock(pool_key.join("merge.lock"))?;
            merge_lock.lock_shared()?;
            let baseline = sync_source_tree(&root, &path)?;
            return Ok(Some(WorkspaceSlot {
                _lock: lock,
                baseline,
                root_identity: merge::root_identity(&root)?,
                slot_index,
                path,
                project_root: root,
            }));
        }
        Ok(None)
    }
}

fn pool_dir(base: &Path, root: &Path) -> PathBuf {
    let hash = blake3::hash(root.to_string_lossy().as_bytes()).to_hex();
    base.join(&hash[..12])
}

fn open_lock(path: PathBuf) -> std::io::Result<File> {
    File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
}

fn normalize_rel(raw: &str) -> Result<PathBuf, ForgeError> {
    let rel = Path::new(raw);
    if raw.trim() != raw
        || (cfg!(unix) && raw.contains('\\'))
        || rel.file_name().is_none()
        || rel.components().any(|segment| {
            !matches!(
                segment,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(ForgeError::InvalidInput(format!(
            "invalid relative path: {raw}"
        )));
    }
    Ok(rel
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect())
}

fn reject_symlinks(root: &Path, rel: &Path) -> Result<(), ForgeError> {
    let mut path = root.to_path_buf();
    for part in rel.components() {
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => {
                return Err(ForgeError::InvalidInput(format!(
                    "symlink in workspace path: {}",
                    path.display()
                )));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

fn git_source_files(root: &Path) -> Option<Vec<PathBuf>> {
    if !root.join(".git").exists() {
        return None;
    }
    let output = std::process::Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard", "-z"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let mut files = Vec::new();
    for raw in output.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let rel_str = String::from_utf8_lossy(raw);
        let rel = PathBuf::from(rel_str.as_ref());
        if rel.components().any(|c| {
            SKIP_DIRS.contains(&c.as_os_str().to_string_lossy().as_ref())
        }) {
            continue;
        }
        let abs = root.join(&rel);
        if abs.symlink_metadata().map(|m| m.file_type().is_file()).unwrap_or(false) {
            files.push(rel);
        }
    }
    Some(files)
}

/// Synchronize non-ignored source files from `src_root` into `dst_root`, removing stale files
/// from prior slot usage while keeping build/vendor dirs excluded (and symlinking `node_modules`).
fn sync_source_tree(
    src_root: &Path,
    dst_root: &Path,
) -> Result<HashMap<PathBuf, MergeVersion>, ForgeError> {
    std::fs::create_dir_all(dst_root)?;
    let mut baseline = HashMap::new();
    let source_files = git_source_files(src_root).unwrap_or_else(|| {
        let mut fallback = Vec::new();
        collect_source_files(src_root, src_root, &mut fallback);
        fallback
    });

    for rel in &source_files {
        let src = src_root.join(rel);
        let dst = dst_root.join(rel);
        let Some(hash) = file_version(&src)? else {
            continue;
        };
        baseline.insert(rel.clone(), hash);
        reject_symlinks(dst_root, rel)?;
        if file_version(&dst)? != Some(hash) {
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            copy_file_cow(&src, &dst)?;
        }
    }

    // Remove any leftover files in dst_root that no longer exist in src_root (e.g. from prior failed attempt).
    prune_stale_files(dst_root, dst_root, &baseline);

    // Symlink read-only `node_modules` at top level when present so Node/TS tools work with 0 copy cost.
    let src_nm = src_root.join("node_modules");
    let dst_nm = dst_root.join("node_modules");
    if src_nm.is_dir() && !dst_nm.exists() && dst_nm.symlink_metadata().is_err() {
        #[cfg(unix)]
        let _ = std::os::unix::fs::symlink(&src_nm, &dst_nm);
    }
    Ok(baseline)
}

fn collect_source_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if SKIP_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            collect_source_files(root, &path, out);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_path_buf());
            }
        }
    }
}

fn file_version(path: &Path) -> Result<Option<MergeVersion>, ForgeError> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    if !metadata.is_file() {
        return Err(ForgeError::InvalidInput(format!(
            "not a regular file: {}",
            path.display()
        )));
    }
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o777;
    #[cfg(not(unix))]
    let mode = if metadata.permissions().readonly() { 0o444 } else { 0o644 };
    let hash = blake3::Hasher::new().update_reader(File::open(path)?)?.finalize();
    Ok(Some(MergeVersion {
        content: ContentId::from_raw(*hash.as_bytes()),
        mode,
    }))
}

fn copy_file_cow(src: &Path, dst: &Path) -> Result<(), ForgeError> {
    if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    #[cfg(target_os = "macos")]
    {
        // Try macOS APFS clonefile(2) via libc-free fast fallback: standard copy for tiny files
        // (< 64 KiB, where spawning `cp` costs more than copying bytes in-process) and `cp -c` for larger files.
        let size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
        if size >= 65_536 {
            if let Ok(status) = std::process::Command::new("/bin/cp")
                .arg("-c")
                .arg(src)
                .arg(dst)
                .status()
            {
                if status.success() {
                    return Ok(());
                }
            }
        }
    }
    std::fs::copy(src, dst)?;
    Ok(())
}

fn prune_stale_files(root: &Path, dir: &Path, expected: &HashMap<PathBuf, MergeVersion>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if SKIP_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            prune_stale_files(root, &path, expected);
            let _ = std::fs::remove_dir(&path);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                if !expected.contains_key(rel) {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_rechecks_the_destination_after_ownership_validation() {
        use std::{cell::Cell, fs};
        let base = std::env::temp_dir().join(format!("forge-merge-{}", uuid::Uuid::new_v4()));
        let project = base.join("repo");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("source");
        fs::write(&file, "original").unwrap();
        let slot = SlotPool::new(base.join("slots"), 1).acquire(&project).unwrap();
        fs::write(slot.path.join("source"), "worker").unwrap();
        let checks = Cell::new(0);
        let result = slot.merge_checked(&["source".into()], || {
            checks.set(checks.get() + 1);
            if checks.get() == 2 {
                let saved = project.join("editor-save");
                fs::write(&saved, "modified")?;
                fs::rename(saved, &file)?;
            }
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"modified");
        assert_eq!(fs::read_dir(&project).unwrap().count(), 1);
        assert!(normalize_rel(" source").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(normalize_rel(r"a\b").is_err());
            fs::write(&file, "original").unwrap();
            let mode = fs::metadata(&file).unwrap().permissions().mode() ^ 0o100;
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            assert!(slot.merge_back(&["source".into()]).is_err());
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode(), mode);
        }
        drop(slot);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn slot_pool_isolates_parallel_edits_discards_failures_and_reuses_fixed_paths() {
        let stamp = forge_domain::now_millis();
        let base = std::env::temp_dir().join(format!("forge-slot-pool-{}-{stamp}", std::process::id()));
        let project = base.join("repo");
        let slots_dir = base.join("slots");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(project.join("target")).unwrap();
        std::fs::write(project.join("src/a.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
        std::fs::write(project.join("src/b.rs"), "pub fn b() -> i32 { 2 }\n").unwrap();
        std::fs::write(project.join("target/big.bin"), "ignored-build-artifact").unwrap();

        let pool = SlotPool::new(&slots_dir, 2);
        let s0 = pool.acquire(&project).unwrap();
        let s1 = pool.acquire(&project).unwrap();
        assert!(SlotPool::new(&slots_dir, 2).acquire(&project).is_err());
        assert_eq!(s0.index(), 0);
        assert_eq!(s1.index(), 1);
        assert!(!s0.path.join("target/big.bin").exists(), "target/ must be excluded");

        // Slot 0 simulates a broken attempt that must NOT pollute project or slot 1.
        std::fs::write(s0.path.join("src/a.rs"), "BROKEN SYNTAX {{{{").unwrap();
        std::fs::write(s0.path.join("src/stray.rs"), "temp").unwrap();
        assert_eq!(
            std::fs::read_to_string(project.join("src/a.rs")).unwrap(),
            "pub fn a() -> i32 { 1 }\n"
        );
        // Slot 1 succeeds and merges back ONLY its changed file.
        std::fs::write(s1.path.join("src/b.rs"), "pub fn b() -> i32 { 42 }\n").unwrap();
        assert_eq!(s1.merge_back(&["src/b.rs".into()]).unwrap(), 1);
        assert_eq!(
            std::fs::read_to_string(project.join("src/b.rs")).unwrap(),
            "pub fn b() -> i32 { 42 }\n"
        );
        assert_eq!(
            std::fs::read_to_string(project.join("src/a.rs")).unwrap(),
            "pub fn a() -> i32 { 1 }\n"
        );

        // A conflicting later file blocks the whole batch, including the first file.
        assert!(s0
            .merge_back(&["src/a.rs".into(), "src/b.rs".into()])
            .is_err());
        assert!(s0.merge_back(&["../repo/src/a.rs".into()]).is_err());
        assert!(s0
            .merge_checked(&["src/a.rs".into()], || Err(ForgeError::Other(
                "expired".into()
            )))
            .is_err());
        assert_eq!(
            std::fs::read_to_string(project.join("src/a.rs")).unwrap(),
            "pub fn a() -> i32 { 1 }\n"
        );

        let s0_path = s0.path.clone();
        s0.release();
        s1.release();

        // Re-acquiring slot 0 reuses the exact same fixed path and prunes stray/dirty files!
        let reused = pool.acquire(&project).unwrap();
        assert_eq!(reused.path, s0_path);
        assert!(!reused.path.join("src/stray.rs").exists(), "stale file must be pruned");
        assert_eq!(
            std::fs::read_to_string(reused.path.join("src/a.rs")).unwrap(),
            "pub fn a() -> i32 { 1 }\n"
        );
        assert_eq!(
            std::fs::read_to_string(reused.path.join("src/b.rs")).unwrap(),
            "pub fn b() -> i32 { 42 }\n"
        );
        reused.release();
        let _ = std::fs::remove_dir_all(&base);
    }
}
