//! Where a Mission attempt reads and writes (`auto` | `layerfs` | `shared`).

use std::path::{Path, PathBuf};

use forge_workspace::{find_layerfs, LayerFs, LayerWorkspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationMode {
    /// LayerFS when it is installed, otherwise the project directory itself.
    Auto,
    /// A private LayerFS branch per write attempt; fails without LayerFS.
    LayerFs,
    /// Direct shared workspace guarded by ToolGateway write_scope.
    Shared,
    /// Git worktree per write attempt (no LayerFS required).
    Worktree,
}

impl IsolationMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" | "cow" => Ok(Self::Auto),
            "worktree" => Ok(Self::Worktree),
            "layerfs" | "layer-fs" => Ok(Self::LayerFs),
            "shared" => Ok(Self::Shared),
            other => Err(format!(
                "unsupported isolation '{other}' (expected auto, worktree, layerfs, or shared)"
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::LayerFs => "layerfs",
            Self::Shared => "shared",
            Self::Worktree => "worktree",
        }
    }
}

/// Workspace lease held by one running Mission attempt.
pub enum TaskWorkspace {
    Direct(PathBuf),
    LayerFs(LayerWorkspace),
    GitWorktree(crate::worktree_ws::GitWorktreeWorkspace),
}

impl TaskWorkspace {
    pub async fn acquire_async(
        mode: IsolationMode,
        data_dir: &Path,
        project_root: &Path,
        writes: bool,
    ) -> Result<Self, String> {
        let direct = || Self::Direct(project_root.to_path_buf());
        if !writes || mode == IsolationMode::Shared {
            return Ok(direct());
        }
        if mode == IsolationMode::Worktree {
            let (data_dir, root) = (data_dir.to_path_buf(), project_root.to_path_buf());
            return tokio::task::spawn_blocking(move || {
                crate::worktree_ws::GitWorktreeWorkspace::acquire(&data_dir, &root)
            })
            .await
            .map_err(|e| e.to_string())?
            .map(Self::GitWorktree);
        }
        let Some(cli) = find_layerfs() else {
            return match mode {
                IsolationMode::LayerFs => {
                    Err("未找到 layerfs 命令（可设置 FORGE_LAYERFS_BIN）".into())
                }
                _ if std::env::var_os("FORGE_REQUIRE_LAYERFS").is_some() => {
                    Err("FORGE_REQUIRE_LAYERFS is set but layerfs was not found".into())
                }
                _ => Ok(direct()),
            };
        };
        let (data_dir, root) = (data_dir.to_path_buf(), project_root.to_path_buf());
        tokio::task::spawn_blocking(move || LayerFs::new(cli, &data_dir, &root)?.acquire())
            .await
            .map_err(|e| e.to_string())?
            .map(Self::LayerFs)
            .map_err(|e| format!("创建 LayerFS 工作区失败：{e}"))
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Direct(p) => p.as_path(),
            Self::LayerFs(w) => w.path(),
            Self::GitWorktree(w) => w.path(),
        }
    }

    pub fn is_isolated(&self) -> bool {
        !matches!(self, Self::Direct(_))
    }
}
