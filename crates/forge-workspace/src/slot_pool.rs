//! Fixed-slot native workspace isolation pool using copy-on-write (`clonefile` via `cp -c` on
//! macOS APFS, regular copy fallback elsewhere).
//!
//! Designed from first principles to replace slow external LayerFS/NFSv3 mounts and prevent
//! cross-worker compile contamination in parallel missions:
//! - Fixed slot paths (`<base>/<project_hash>/slot-0..K`) keep `huacnlee/cargo` incremental
//!   caches warm without leaking unbounded `~/.cargo/targets/<hash>` directories.
//! - Copies ONLY tracked + unignored source files (skipping `target/`, `node_modules/`, `.nsh/`,
//!   `.codegraph/`, `dist/`, `.forge/`) and symlinks `node_modules` when present.
//! - Zero external daemon processes; failed attempts discard cleanly without dirtying `project_root`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use forge_domain::ForgeError;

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

static BUSY_SLOTS: LazyLock<Mutex<HashMap<PathBuf, HashSet<usize>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct SlotPool {
    base_dir: PathBuf,
    max_slots: usize,
}

#[derive(Debug)]
pub struct WorkspaceSlot {
    pool_key: PathBuf,
    slot_index: usize,
    pub path: PathBuf,
    pub project_root: PathBuf,
    released: bool,
}

impl WorkspaceSlot {
    pub fn index(&self) -> usize {
        self.slot_index
    }

    /// Copy verified changed files from this isolated slot back to `project_root`.
    /// Files deleted inside the slot are removed from `project_root`.
    pub fn merge_back(&self, changed_files: &[String]) -> Result<usize, ForgeError> {
        let mut applied = 0usize;
        for raw in changed_files {
            let rel = normalize_rel(raw)?;
            let src = self.path.join(&rel);
            let dst = self.project_root.join(&rel);
            if src.is_file() {
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&src, &dst)?;
                applied += 1;
            } else if !src.exists() && dst.is_file() {
                std::fs::remove_file(&dst)?;
                applied += 1;
            }
        }
        Ok(applied)
    }

    pub fn release(mut self) {
        self.release_inner();
    }

    fn release_inner(&mut self) {
        if self.released {
            return;
        }
        if let Ok(mut map) = BUSY_SLOTS.lock() {
            if let Some(set) = map.get_mut(&self.pool_key) {
                set.remove(&self.slot_index);
            }
        }
        self.released = true;
    }
}

impl Drop for WorkspaceSlot {
    fn drop(&mut self) {
        self.release_inner();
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
        let base_dir = self.base_dir.clone();
        let max_slots = self.max_slots;
        tokio::task::spawn_blocking(move || {
            let pool = SlotPool::new(base_dir, max_slots);
            pool.acquire(&project_root)
        })
        .await
        .map_err(|e| ForgeError::Other(format!("slot acquire task failed: {e}")))?
    }

    /// Acquire an idle fixed-path slot for `project_root` and synchronize source files into it.
    pub fn acquire(&self, project_root: &Path) -> Result<WorkspaceSlot, ForgeError> {
        let root = project_root.canonicalize()?;
        let project_hash = blake3::hash(root.to_string_lossy().as_bytes())
            .to_hex()
            .to_string()[..12]
            .to_string();
        let pool_key = self.base_dir.join(&project_hash);
        let slot_index = {
            let mut map = BUSY_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            let busy = map.entry(pool_key.clone()).or_default();
            let free = (0..self.max_slots).find(|i| !busy.contains(i));
            let Some(idx) = free else {
                return Err(ForgeError::Other(format!(
                    "all {} workspace slots busy for {}",
                    self.max_slots,
                    root.display()
                )));
            };
            busy.insert(idx);
            idx
        };

        let slot_path = pool_key.join(format!("slot-{slot_index}"));
        let mut slot = WorkspaceSlot {
            pool_key,
            slot_index,
            path: slot_path.clone(),
            project_root: root.clone(),
            released: false,
        };
        if let Err(err) = sync_source_tree(&root, &slot_path) {
            slot.release_inner();
            return Err(err);
        }
        Ok(slot)
    }
}

fn normalize_rel(raw: &str) -> Result<String, ForgeError> {
    let clean = raw.trim().replace('\\', "/");
    let clean = clean.trim_start_matches("./").trim_start_matches('/');
    if clean.is_empty() || clean.split('/').any(|seg| seg == "..") {
        return Err(ForgeError::InvalidInput(format!("invalid relative path: {raw}")));
    }
    Ok(clean.to_string())
}

/// Materialize a standalone kept isolated workspace at `destination` using APFS CoW / fast copy
/// (replaces external LayerFS worktree exports for `forge run --worktree`).
pub fn create_isolated_workspace(
    project_root: &Path,
    destination: &Path,
) -> Result<PathBuf, ForgeError> {
    let root = project_root.canonicalize()?;
    sync_source_tree(&root, destination)?;
    Ok(destination.canonicalize().unwrap_or_else(|_| destination.to_path_buf()))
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
fn sync_source_tree(src_root: &Path, dst_root: &Path) -> Result<(), ForgeError> {
    std::fs::create_dir_all(dst_root)?;
    let mut expected_files: HashSet<PathBuf> = HashSet::new();
    let source_files = git_source_files(src_root).unwrap_or_else(|| {
        let mut fallback = Vec::new();
        collect_source_files(src_root, src_root, &mut fallback);
        fallback
    });

    for rel in &source_files {
        expected_files.insert(rel.clone());
        let src = src_root.join(rel);
        let dst = dst_root.join(rel);
        if needs_sync(&src, &dst) {
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            copy_file_cow(&src, &dst)?;
        }
    }

    // Remove any leftover files in dst_root that no longer exist in src_root (e.g. from prior failed attempt).
    prune_stale_files(dst_root, dst_root, &expected_files);

    // Symlink read-only `node_modules` at top level when present so Node/TS tools work with 0 copy cost.
    let src_nm = src_root.join("node_modules");
    let dst_nm = dst_root.join("node_modules");
    if src_nm.is_dir() && !dst_nm.exists() && dst_nm.symlink_metadata().is_err() {
        #[cfg(unix)]
        let _ = std::os::unix::fs::symlink(&src_nm, &dst_nm);
    }
    Ok(())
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

fn needs_sync(src: &Path, dst: &Path) -> bool {
    let (Ok(sm), Ok(dm)) = (std::fs::metadata(src), std::fs::metadata(dst)) else {
        return true;
    };
    if sm.len() != dm.len() {
        return true;
    }
    // Check byte equality if mtimes differ (or copy when mtimes differ).
    let smt = sm.modified().ok();
    let dmt = dm.modified().ok();
    if smt != dmt {
        if let (Ok(a), Ok(b)) = (std::fs::read(src), std::fs::read(dst)) {
            return a != b;
        }
        return true;
    }
    false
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

fn prune_stale_files(root: &Path, dir: &Path, expected: &HashSet<PathBuf>) {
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
                if !expected.contains(rel) {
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
