use forge_domain::ForgeError;
pub mod changeset;
pub use changeset::*;
use std::path::{Path, PathBuf};
use tokio::process::Command;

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

    pub fn release(&self, path: &Path) {
        // release is sync; slot bookkeeping happens under a try_lock or via runtime handle
        if let Ok(mut slots) = self.slots.try_lock() {
            for (slot_path, in_use) in slots.iter_mut() {
                if slot_path == path {
                    *in_use = false;
                }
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
        pool.release(&first);
        let second = pool.acquire(&head).await.unwrap();
        assert_eq!(first, second);
        assert!(!second.join("dirty.txt").exists());
        let _ = std::fs::remove_dir_all(base);
    }
}
