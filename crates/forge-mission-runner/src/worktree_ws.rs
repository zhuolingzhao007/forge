//! Git worktree workspace lease for Mission write attempts.
//!
//! Each write attempt forks a detached `git worktree` under `data_dir/worktrees`.
//! Changes are pinned into CAS via `MergeWorkspace::prepare` before the worktree
//! directory is removed and pruned from the repository's worktree metadata.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use forge_domain::MergeVersion;

static WORKTREE_SEQ: AtomicU64 = AtomicU64::new(1);

/// One detached git worktree leased by a single Mission attempt.
pub struct GitWorktreeWorkspace {
    dir: PathBuf,
    repo_root: PathBuf,
    active: bool,
}

impl GitWorktreeWorkspace {
    /// Create a detached worktree at `HEAD` for a git repository with commits.
    /// Fails closed (returns `Err`) when `project_root` is not a git repo with a commit.
    pub fn acquire(data_dir: &Path, project_root: &Path) -> Result<Self, String> {
        let root = project_root
            .canonicalize()
            .map_err(|e| format!("worktree isolation requires a git repository root: {e}"))?;
        let head = git(&root, &["rev-parse", "--verify", "HEAD"])?;
        if !head.status.success() || String::from_utf8_lossy(&head.stdout).trim().is_empty() {
            return Err(
                "worktree isolation requires a git repository with at least one commit".into(),
            );
        }
        let top = git(&root, &["rev-parse", "--show-toplevel"])?;
        let repo_root = if top.status.success() {
            let raw = String::from_utf8_lossy(&top.stdout);
            let candidate = PathBuf::from(raw.trim());
            candidate.canonicalize().unwrap_or(candidate)
        } else {
            root
        };

        let parent = data_dir.join("worktrees");
        fs::create_dir_all(&parent)
            .map_err(|e| format!("create worktree parent {}: {e}", parent.display()))?;
        let seq = WORKTREE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!("wt-{}-{seq}", std::process::id()));
        let _ = git(&repo_root, &["worktree", "prune"]);

        let dir_str = dir.to_string_lossy().into_owned();
        let added = git(&repo_root, &["worktree", "add", "--detach", &dir_str, "HEAD"])?;
        if !added.status.success() {
            let _ = fs::remove_dir_all(&dir);
            let _ = git(&repo_root, &["worktree", "prune"]);
            return Err(format!(
                "git worktree add failed: {}",
                String::from_utf8_lossy(&added.stderr).trim()
            ));
        }
        let dir = dir.canonicalize().unwrap_or(dir);
        Ok(Self {
            dir,
            repo_root,
            active: true,
        })
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    /// Remove the linked worktree directory and prune its git admin entry. Idempotent.
    pub fn cleanup(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let dir_arg = self.dir.to_string_lossy().into_owned();
        let removed = git(
            &self.repo_root,
            &["worktree", "remove", "--force", dir_arg.as_str()],
        )
        .map(|o| o.status.success())
        .unwrap_or(false);
        if !removed || self.dir.exists() {
            let _ = fs::remove_dir_all(&self.dir);
        }
        let _ = git(&self.repo_root, &["worktree", "prune"]);
    }

    /// Collect modified, deleted, and untracked relative paths (sorted, deduped)
    /// together with each path's current version in the main repository root.
    pub fn collect_changes(&self) -> Result<Vec<(String, Option<MergeVersion>)>, String> {
        let mut set = BTreeSet::new();
        let tracked = git(&self.dir, &["diff", "--name-only", "-z", "HEAD"])?;
        if !tracked.status.success() {
            return Err(format!(
                "git diff failed in worktree: {}",
                String::from_utf8_lossy(&tracked.stderr).trim()
            ));
        }
        for raw in tracked.stdout.split(|b| *b == 0) {
            if !raw.is_empty() {
                set.insert(String::from_utf8_lossy(raw).into_owned());
            }
        }
        let untracked = git(
            &self.dir,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )?;
        if !untracked.status.success() {
            return Err(format!(
                "git ls-files failed in worktree: {}",
                String::from_utf8_lossy(&untracked.stderr).trim()
            ));
        }
        for raw in untracked.stdout.split(|b| *b == 0) {
            if !raw.is_empty() {
                set.insert(String::from_utf8_lossy(raw).into_owned());
            }
        }
        let mut out = Vec::with_capacity(set.len());
        for rel in set {
            let before = forge_workspace::file_version(&self.repo_root.join(&rel))
                .map_err(|e| e.to_string())?;
            out.push((rel, before));
        }
        Ok(out)
    }
}

impl Drop for GitWorktreeWorkspace {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn git(repo: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| format!("run git {}: {e}", args.join(" ")))
}
