use forge_domain::ForgeError;
pub mod backends;
pub mod changeset;
pub mod layerfs;
pub mod materialize;
pub mod slot_pool;
pub mod virtual_ws;
pub use backends::*;
pub use changeset::*;
pub use layerfs::*;
pub use materialize::*;
pub use slot_pool::*;
pub use virtual_ws::*;
use std::path::Path;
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
}
