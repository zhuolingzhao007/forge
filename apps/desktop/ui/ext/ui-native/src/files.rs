//! Read-only workspace browsing routes: project tree and file content for the
//! task-overview panel's "项目目录" tab and the in-app file review overlay.

use crate::project;
use crate::host_runtime::forge_for;
use forge_application::Forge;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use forge_tools::workspace_files;

const MAX_TREE_FILES: usize = 5000;
const MAX_FILE_BYTES: u64 = 1_000_000;
/// `forge_tools::workspace_files` walks with its own scan cap; hitting it means the tree is cut off.
const SCAN_CAP: usize = 5000;

pub(crate) fn project_root(forge: &Forge, workspace: &str) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(workspace).map_err(|e| format!("无效的项目目录: {e}"))?;
    forge.storage.find_project_by_root(&root.to_string_lossy())
        .map_err(|e| e.to_string())?.ok_or("项目目录未打开")?;
    Ok(root)
}

fn request_root(forge: &Forge, workspace: &str, params: &Value) -> Result<PathBuf,String> {
    match params.get("projectId").and_then(Value::as_str) {
        Some(id) => project::resolve(forge, Some(id), Some(workspace)).map(|p| PathBuf::from(p.root)),
        None => project_root(forge, workspace),
    }
}

/// `/project/tree { workspace }` → `{ files: [relative paths], truncated }`.
pub(crate) fn tree_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let forge = forge_for(data_dir)?;
    let root = request_root(&forge, workspace, params)?;
    let files = workspace_files(&root, MAX_TREE_FILES);
    let truncated = files.len() >= MAX_TREE_FILES.min(SCAN_CAP);
    Ok(json!({"files": files, "truncated": truncated}).to_string())
}

/// `/file/content { workspace, path }` → `{ content, truncated, binary }`.
pub(crate) fn content_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let rel = params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?;
    if rel.is_empty() || Path::new(rel).is_absolute() || rel.split('/').any(|c| c == "..") {
        return Err("path not allowed".into());
    }
    let forge = forge_for(data_dir)?;
    let root = request_root(&forge, workspace, params)?;
    let target = std::fs::canonicalize(root.join(rel)).map_err(|e| format!("无法读取文件: {e}"))?;
    if !target.starts_with(&root) {
        return Err("path not allowed".into());
    }
    let meta = std::fs::metadata(&target).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("不是文件".into());
    }
    let bytes = std::fs::read(&target).map_err(|e| e.to_string())?;
    let binary = bytes.iter().take(8192).any(|b| *b == 0);
    if binary {
        return Ok(json!({"content": "", "truncated": false, "binary": true}).to_string());
    }
    let truncated = meta.len() > MAX_FILE_BYTES;
    let slice = if truncated { &bytes[..MAX_FILE_BYTES as usize] } else { &bytes[..] };
    let content = String::from_utf8_lossy(slice).into_owned();
    Ok(json!({"content": content, "truncated": truncated, "binary": false}).to_string())
}
