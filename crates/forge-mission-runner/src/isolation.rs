//! Unified workspace isolation layer for team execution (`slot` | `shared` | `layerfs`).

use std::path::{Path, PathBuf};

use forge_domain::ForgeError;
use forge_workspace::{SlotPool, WorkspaceSlot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationMode {
    /// Fixed-slot APFS CoW isolation for parallel write tasks; 0ms direct for single-task/read-only.
    Slot,
    /// Direct shared workspace guarded by ToolGateway write_scope.
    Shared,
    /// Opt-in legacy LayerFS isolation (handled at run level when requested explicitly).
    LayerFs,
}

impl IsolationMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "slot" | "slots" | "cow" | "worktree" => Ok(Self::Slot),
            "shared" => Ok(Self::Shared),
            "layerfs" | "layer-fs" => Ok(Self::LayerFs),
            other => Err(format!(
                "unsupported isolation '{other}' (expected slot, shared, or layerfs)"
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Slot => "slot",
            Self::Shared => "shared",
            Self::LayerFs => "layerfs",
        }
    }
}

/// Workspace lease held by one running Mission attempt.
pub enum TaskWorkspace {
    Direct(PathBuf),
    Slot(WorkspaceSlot),
}

impl TaskWorkspace {
    pub async fn acquire_async(
        mode: IsolationMode,
        data_dir: &Path,
        project_root: &Path,
        needs_isolation: bool,
    ) -> Result<Self, String> {
        match mode {
            IsolationMode::Shared => Ok(Self::Direct(project_root.to_path_buf())),
            IsolationMode::Slot | IsolationMode::LayerFs => {
                if !needs_isolation {
                    return Ok(Self::Direct(project_root.to_path_buf()));
                }
                let pool = SlotPool::new(data_dir.join("slots"), 8);
                pool.acquire_async(project_root.to_path_buf())
                    .await
                    .map(Self::Slot)
                    .map_err(|e| e.to_string())
            }
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Direct(p) => p.as_path(),
            Self::Slot(s) => s.path.as_path(),
        }
    }

    pub fn is_isolated(&self) -> bool {
        matches!(self, Self::Slot(_))
    }

    pub async fn merge_back(
        self,
        changed_files: &[String],
        check_owner: impl Fn() -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let Self::Slot(slot) = self else {
            return Ok(());
        };
        let files = changed_files.to_vec();
        tokio::task::spawn_blocking(move || {
            slot.merge_checked(&files, || check_owner().map_err(ForgeError::Other))
        })
        .await
        .map_err(|e| e.to_string())?
        .map(|_| ())
        .map_err(|e| format!("合并隔离槽位变更失败：{e}"))
    }
}
