use forge_domain::ForgeError;
pub mod backends;
pub mod changeset;
pub mod layerfs;
pub mod materialize;
pub mod virtual_ws;
pub use backends::*;
pub use changeset::*;
pub use layerfs::*;
pub use materialize::*;
pub use virtual_ws::*;
use std::path::{Component, Path, PathBuf};
use tokio::process::Command;

async fn git_stdout(root: &Path, args: &[&str]) -> Result<Vec<u8>, ForgeError> {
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
    Ok(output.stdout)
}

fn nul_paths(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect()
}

fn is_safe_relative(rel: &str) -> bool {
    !rel.is_empty()
        && Path::new(rel)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
        && !rel.starts_with(".git/")
}

fn copy_creating_parents(src: &Path, dst: &Path) -> Result<(), ForgeError> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(src, dst)?;
    Ok(())
}

pub struct WorkspaceManager;

impl WorkspaceManager {
    pub async fn head(project_root: &Path) -> Result<Option<String>, ForgeError> {
        let output = Command::new("git")
            .args(["rev-parse", "--verify", "HEAD"])
            .current_dir(project_root)
            .output()
            .await
            .map_err(|e| ForgeError::Command(format!("git not available: {e}")))?;
        if !output.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8_lossy(&output.stdout).trim().to_string()))
    }

    pub async fn is_git_repo(project_root: &Path) -> bool {
        Command::new("git")
            .args(["rev-parse", "--is-inside-work-tree"])
            .current_dir(project_root)
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Create a detached worktree at `dest` from the current HEAD.
    pub async fn create_worktree(project_root: &Path, dest: &Path) -> Result<(), ForgeError> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let output = Command::new("git")
            .args(["worktree", "add", "--detach"])
            .arg(dest)
            .arg("HEAD")
            .current_dir(project_root)
            .output()
            .await
            .map_err(|e| ForgeError::Command(format!("git worktree add failed to start: {e}")))?;
        if !output.status.success() {
            return Err(ForgeError::Command(format!(
                "git worktree add failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }

    pub async fn remove_worktree(project_root: &Path, dest: &Path, force: bool) -> Result<(), ForgeError> {
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        let output = Command::new("git")
            .args(&args)
            .arg(dest)
            .current_dir(project_root)
            .output()
            .await
            .map_err(|e| ForgeError::Command(format!("git worktree remove failed: {e}")))?;
        if !output.status.success() {
            return Err(ForgeError::Command(format!(
                "git worktree remove failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }

    pub fn worktree_path(data_dir: &Path, project_id: &str, run_id: &str) -> PathBuf {
        data_dir.join("worktrees").join(project_id).join(run_id)
    }

    /// Create a detached worktree and copy the main workspace's uncommitted
    /// tracked/untracked state into it, so isolated tasks see the same base
    /// as a shared-workspace run.
    pub async fn prepare_worktree(project_root: &Path, dest: &Path) -> Result<(), ForgeError> {
        if dest.exists() {
            let _ = std::fs::remove_dir_all(dest);
        }
        Self::create_worktree(project_root, dest).await?;
        let mut paths = nul_paths(&git_stdout(project_root, &["diff", "--name-only", "--no-renames", "-z", "HEAD"]).await?);
        paths.extend(nul_paths(&git_stdout(project_root, &["ls-files", "--others", "--exclude-standard", "-z"]).await?));
        paths.retain(|rel| is_safe_relative(rel));
        paths.sort();
        paths.dedup();
        for rel in paths {
            let src = project_root.join(&rel);
            let dst = dest.join(&rel);
            if src.is_file() {
                copy_creating_parents(&src, &dst)?;
            } else if !src.exists() && dst.exists() {
                let _ = std::fs::remove_file(&dst);
            }
        }
        // Freeze the synced base as the worktree's detached HEAD so diffs/merges only
        // contain this task's changes, not pre-existing dirty files from the main tree.
        git_stdout(dest, &["add", "-A"]).await?;
        git_stdout(
            dest,
            &[
                "-c", "user.name=Forge", "-c", "user.email=forge@example.com",
                "-c", "commit.gpgsign=false", "commit", "-q", "--no-verify", "--allow-empty",
                "-m", "forge-worktree-base",
            ],
        )
        .await?;
        Ok(())
    }

    /// Files changed, added or deleted inside a worktree relative to HEAD.
    pub async fn worktree_changed_files(worktree_root: &Path) -> Result<Vec<String>, ForgeError> {
        let mut paths = nul_paths(&git_stdout(worktree_root, &["diff", "--name-only", "--no-renames", "-z", "HEAD"]).await?);
        paths.extend(nul_paths(&git_stdout(worktree_root, &["ls-files", "--others", "--exclude-standard", "-z"]).await?));
        paths.retain(|rel| is_safe_relative(rel));
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Copy a worktree's changed files back into the main working tree.
    /// File-level write-scope leases make concurrent merges of disjoint tasks safe.
    /// Refuses the whole merge when the main workspace changed the same file since
    /// the worktree base was frozen (no silent last-writer-wins overwrite).
    pub async fn merge_worktree_changes(worktree_root: &Path, project_root: &Path) -> Result<Vec<String>, ForgeError> {
        let paths = Self::worktree_changed_files(worktree_root).await?;
        let mut conflicts: Vec<String> = Vec::new();
        for rel in &paths {
            let base = git_stdout(worktree_root, &["show", &format!("HEAD:{rel}")]).await.ok();
            let current = std::fs::read(project_root.join(rel)).ok();
            let base_matches_current = match (&base, &current) {
                (Some(b), Some(c)) => b == c,
                (None, None) => true,
                _ => false,
            };
            if base_matches_current {
                continue;
            }
            let incoming = std::fs::read(worktree_root.join(rel)).ok();
            let incoming_matches_current = match (&incoming, &current) {
                (Some(i), Some(c)) => i == c,
                (None, None) => true,
                _ => false,
            };
            if !incoming_matches_current {
                conflicts.push(rel.clone());
            }
        }
        if !conflicts.is_empty() {
            return Err(ForgeError::InvalidInput(format!(
                "worktree merge conflict: main workspace changed since the task started: {}",
                conflicts.join(", ")
            )));
        }
        for rel in &paths {
            let src = worktree_root.join(rel);
            let dst = project_root.join(rel);
            if src.is_file() {
                copy_creating_parents(&src, &dst)?;
            } else if dst.exists() {
                std::fs::remove_file(&dst)?;
            }
        }
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(super) async fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git").args(args).current_dir(dir).output().await.unwrap();
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[tokio::test]
    async fn creates_and_removes_detached_worktree() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("forge-wt-{}-{n}", std::process::id()));
        let repo = base.join("repo");
        let dest = base.join("wt");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("hello.txt"), "hi").unwrap();
        git(&repo, &["init", "-q"]).await;
        git(&repo, &["add", "."]).await;
        git(&repo, &["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]).await;
        assert!(WorkspaceManager::head(&repo).await.unwrap().is_some());
        WorkspaceManager::create_worktree(&repo, &dest).await.unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("hello.txt")).unwrap(), "hi");
        WorkspaceManager::remove_worktree(&repo, &dest, true).await.unwrap();
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(base);
    }
}

/// In-process Worktree Pool: idle detached worktrees are reset to the requested
/// base revision before reuse. Only release a worktree after its task and child
/// processes have finished.
pub struct WorktreePool {
    project_root: PathBuf,
    pool_root: PathBuf,
    max_size: usize,
    slots: tokio::sync::Mutex<Vec<(PathBuf, bool)>>,
}

impl WorktreePool {
    pub fn new(project_root: impl AsRef<Path>, pool_root: impl AsRef<Path>, max_size: usize) -> Self {
        Self {
            project_root: project_root.as_ref().to_path_buf(),
            pool_root: pool_root.as_ref().to_path_buf(),
            max_size: max_size.max(1),
            slots: tokio::sync::Mutex::new(Vec::new()),
        }
    }

    pub async fn acquire(&self, base_revision: &str) -> Result<PathBuf, ForgeError> {
        let mut slots = self.slots.lock().await;
        // reuse an idle slot after resetting + cleaning it
        for (path, in_use) in slots.iter_mut() {
            if !*in_use {
                let reset = Command::new("git")
                    .args(["reset", "--hard", base_revision])
                    .current_dir(&*path)
                    .output()
                    .await
                    .map_err(|e| ForgeError::Command(e.to_string()))?;
                if !reset.status.success() {
                    return Err(ForgeError::Command(format!(
                        "worktree reset failed: {}",
                        String::from_utf8_lossy(&reset.stderr).trim()
                    )));
                }
                let _ = Command::new("git").args(["clean", "-fd"]).current_dir(&*path).output().await;
                *in_use = true;
                return Ok(path.clone());
            }
        }
        if slots.len() >= self.max_size {
            return Err(ForgeError::Command("worktree pool exhausted".into()));
        }
        std::fs::create_dir_all(&self.pool_root)?;
        let path = self.pool_root.join(format!("slot-{}", slots.len()));
        WorkspaceManager::create_worktree(&self.project_root, &path).await?;
        let resolved = path.canonicalize().unwrap_or(path);
        slots.push((resolved.clone(), true));
        Ok(resolved)
    }

    pub async fn release(&self, path: &Path) {
        let mut slots = self.slots.lock().await;
        for (slot_path, in_use) in slots.iter_mut() {
            if slot_path == path {
                *in_use = false;
            }
        }
    }
}

#[cfg(test)]
mod pool_tests {
    use super::*;
    use super::tests::*;

    #[tokio::test]
    async fn pool_reuses_idle_worktree_after_reset() {
        let base = std::env::temp_dir().join(format!("forge-pool-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("a.txt"), "v1").unwrap();
        git(&repo, &["init", "-q"]).await;
        git(&repo, &["add", "."]).await;
        git(&repo, &["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]).await;
        let head = WorkspaceManager::head(&repo).await.unwrap().unwrap();
        let pool = WorktreePool::new(&repo, base.join("wt"), 1);
        let first = pool.acquire(&head).await.unwrap();
        std::fs::write(first.join("dirty.txt"), "x").unwrap();
        pool.release(&first).await;
        let second = pool.acquire(&head).await.unwrap();
        assert_eq!(first, second);
        assert!(!second.join("dirty.txt").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[tokio::test]
    async fn isolated_worktrees_copy_dirty_state_and_merge_disjoint_changes() {
        let base = std::env::temp_dir().join(format!("forge-iso-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.txt"), "v1").unwrap();
        std::fs::write(repo.join("src/b.txt"), "v2").unwrap();
        git(&repo, &["init", "-q"]).await;
        git(&repo, &["add", "."]).await;
        git(&repo, &["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]).await;
        // uncommitted main-workspace state must be visible in isolated worktrees
        std::fs::write(repo.join("src/a.txt"), "v1-local").unwrap();
        std::fs::write(repo.join("untracked.txt"), "u").unwrap();

        let wt1 = base.join("wt1");
        let wt2 = base.join("wt2");
        WorkspaceManager::prepare_worktree(&repo, &wt1).await.unwrap();
        WorkspaceManager::prepare_worktree(&repo, &wt2).await.unwrap();
        assert_eq!(std::fs::read_to_string(wt1.join("src/a.txt")).unwrap(), "v1-local");
        assert_eq!(std::fs::read_to_string(wt1.join("untracked.txt")).unwrap(), "u");

        std::fs::write(wt1.join("src/a.txt"), "a-wt1").unwrap();
        std::fs::write(wt1.join("only1.txt"), "one").unwrap();
        std::fs::write(wt2.join("src/b.txt"), "b-wt2").unwrap();
        std::fs::write(wt2.join("only2.txt"), "two").unwrap();

        let merged1 = WorkspaceManager::merge_worktree_changes(&wt1, &repo).await.unwrap();
        let merged2 = WorkspaceManager::merge_worktree_changes(&wt2, &repo).await.unwrap();
        assert!(merged1.contains(&"src/a.txt".to_string()));
        assert!(merged2.contains(&"src/b.txt".to_string()));
        assert_eq!(std::fs::read_to_string(repo.join("src/a.txt")).unwrap(), "a-wt1");
        assert_eq!(std::fs::read_to_string(repo.join("src/b.txt")).unwrap(), "b-wt2");
        assert_eq!(std::fs::read_to_string(repo.join("only1.txt")).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(repo.join("only2.txt")).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(repo.join("untracked.txt")).unwrap(), "u");

        WorkspaceManager::remove_worktree(&repo, &wt1, true).await.unwrap();
        WorkspaceManager::remove_worktree(&repo, &wt2, true).await.unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    #[tokio::test]
    async fn worktree_merge_reports_conflicts_when_main_workspace_changed_same_file() {
        let base = std::env::temp_dir().join(format!("forge-iso-conflict-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.txt"), "base").unwrap();
        git(&repo, &["init", "-q"]).await;
        git(&repo, &["add", "."]).await;
        git(&repo, &["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]).await;
        let wt = base.join("wt");
        WorkspaceManager::prepare_worktree(&repo, &wt).await.unwrap();
        std::fs::write(wt.join("src/a.txt"), "task-change").unwrap();
        // Another writer changes the same file in the main workspace while the task runs.
        std::fs::write(repo.join("src/a.txt"), "main-change").unwrap();
        let err = WorkspaceManager::merge_worktree_changes(&wt, &repo).await.unwrap_err();
        assert!(err.to_string().contains("conflict"), "unexpected error: {err}");
        assert_eq!(std::fs::read_to_string(repo.join("src/a.txt")).unwrap(), "main-change");
        WorkspaceManager::remove_worktree(&repo, &wt, true).await.unwrap();
        let _ = std::fs::remove_dir_all(base);
    }
}
