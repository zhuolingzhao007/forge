//! Desktop UI (NSH app) payload in runtime bundles and hot update.
//!
//! A runtime bundle may carry the candidate's built desktop-UI artifacts
//! (`nsh build`: bundle.nshc / bundle.js / app.json) plus the desktop-UI source
//! files changed by the code patch. On human-approved promotion those files are
//! written into the live desktop app directory (with a backup for rollback);
//! the running `nsh run` dev server watches `apps/desktop/ui` and hot-reloads
//! TSX in place (and rebuilds + restarts the app for `ext/ui-native` Rust
//! changes). Rollback restores the backup, so the dev server hot-reloads the
//! previous UI back.

use super::code_patch::{find_forge_repo_root, validate_patch_path};
use forge_domain::ForgeError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Relative path of the NSH desktop app inside the Forge repository.
pub const DESKTOP_UI_APP_REL: &str = "apps/desktop/ui";
const DESKTOP_UI_PREFIX: &str = "apps/desktop/ui/";
const UI_BUNDLES_DIR: &str = "evolution-ui-bundles";
const UI_BACKUPS_DIR: &str = "evolution-ui-backups";
const UI_ACTIVE_MARKER: &str = "evolution-ui-active.json";

/// Directory holding a bundle's desktop-UI payload (built artifacts + patched source files).
pub fn desktop_ui_bundle_dir(data_dir: &Path, bundle_id: &str) -> PathBuf {
    data_dir.join(UI_BUNDLES_DIR).join(bundle_id)
}

/// Reads the active desktop-UI hot-update marker, if any.
pub fn desktop_ui_active_marker(data_dir: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(data_dir.join(UI_ACTIVE_MARKER)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_json(path: &Path, value: &Value) -> Result<(), ForgeError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(value)?)?;
    Ok(())
}

/// Applies the desktop-UI files carried by a runtime bundle to the live desktop
/// app directory so the `nsh run` dev server rebuilds and hot-reloads the UI.
/// Every overwritten file is backed up first; returns `Ok(None)` when the bundle
/// carries no desktop-UI changes.
pub fn apply_bundle_desktop_ui(
    data_dir: &Path,
    bundle_id: &str,
    revision: u64,
    manifest: &Value,
) -> Result<Option<Value>, ForgeError> {
    apply_bundle_desktop_ui_in(data_dir, bundle_id, revision, manifest, None)
}

/// Same as [`apply_bundle_desktop_ui`] with an explicit repo root (tests).
pub fn apply_bundle_desktop_ui_in(
    data_dir: &Path,
    bundle_id: &str,
    revision: u64,
    manifest: &Value,
    repo_root_override: Option<&Path>,
) -> Result<Option<Value>, ForgeError> {
    let files = manifest
        .get("desktop_ui")
        .and_then(|v| v.get("files"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if files.is_empty() {
        return Ok(None);
    }
    let repo_root = match repo_root_override {
        Some(root) => root.to_path_buf(),
        None => find_forge_repo_root(data_dir, None).map_err(|e| {
            ForgeError::InvalidInput(format!(
                "无法定位 Forge 仓库根目录，桌面 UI 热更新未执行：{e}"
            ))
        })?,
    };
    let app_dir = repo_root.join(DESKTOP_UI_APP_REL);
    if !app_dir.is_dir() {
        return Err(ForgeError::InvalidInput(format!(
            "未找到桌面 UI 目录：{}（桌面 UI 热更新未执行）",
            app_dir.display()
        )));
    }
    let backup_dir = data_dir.join(UI_BACKUPS_DIR).join(bundle_id);
    std::fs::create_dir_all(&backup_dir)?;
    let bundle_files_dir = desktop_ui_bundle_dir(data_dir, bundle_id).join("files");

    let mut staged: Vec<(String, String, PathBuf, Vec<u8>)> = Vec::new();
    for entry in &files {
        let path = entry
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .ok_or_else(|| ForgeError::InvalidInput("desktop_ui.files 条目缺少 path".into()))?;
        let clean = validate_patch_path(path)?;
        if !clean.starts_with(DESKTOP_UI_PREFIX) {
            return Err(ForgeError::InvalidInput(format!(
                "桌面 UI 热更新只允许 apps/desktop/ui/ 下的源码文件：{path}"
            )));
        }
        let bundle_path = entry
            .get("bundle_path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| bundle_files_dir.join(&clean));
        if !bundle_path.is_file() {
            return Err(ForgeError::InvalidInput(format!(
                "bundle 缺少桌面 UI 文件：{}",
                bundle_path.display()
            )));
        }
        let bytes = std::fs::read(&bundle_path)?;
        let expected = entry.get("blake3").and_then(|v| v.as_str()).unwrap_or("");
        let actual = blake3::hash(&bytes).to_hex().to_string();
        if !expected.is_empty() && expected != actual {
            return Err(ForgeError::InvalidInput(format!(
                "桌面 UI 文件校验失败（BLAKE3 不匹配）：{clean}"
            )));
        }
        let rel_from_app = clean
            .strip_prefix(DESKTOP_UI_PREFIX)
            .unwrap_or(&clean)
            .to_string();
        let live_path = app_dir.join(clean.trim_start_matches(DESKTOP_UI_PREFIX));
        staged.push((clean, rel_from_app, live_path, bytes));
    }

    // Back up every file that will be replaced (or record that it did not exist).
    let mut backup_files: Vec<Value> = Vec::new();
    let mut applied_paths: Vec<String> = Vec::new();
    for (clean, rel, live_path, bytes) in &staged {
        let backup_path = backup_dir.join("files").join(rel);
        let existed = live_path.is_file();
        if existed {
            if let Some(parent) = backup_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(live_path, &backup_path)?;
        }
        backup_files.push(json!({
            "path": clean,
            "rel": rel,
            "existed": existed,
            "backupPath": if existed { Some(backup_path.to_string_lossy().to_string()) } else { None },
        }));
        applied_paths.push(clean.clone());
        if let Some(parent) = live_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(live_path, bytes)?;
    }
    write_json(
        &backup_dir.join("backup.json"),
        &json!({
            "bundleId": bundle_id,
            "revision": revision,
            "repoRoot": repo_root.to_string_lossy(),
            "appDir": app_dir.to_string_lossy(),
            "files": backup_files,
            "createdAt": forge_domain::now_millis(),
        }),
    )?;
    let marker = json!({
        "bundleId": bundle_id,
        "revision": revision,
        "repoRoot": repo_root.to_string_lossy(),
        "appDir": app_dir.to_string_lossy(),
        "backupDir": backup_dir.to_string_lossy(),
        "files": applied_paths,
        "appliedAt": forge_domain::now_millis(),
        "hotReload": "nsh run dev server watches apps/desktop/ui: TSX changes hot-reload in place; ext/ui-native Rust changes rebuild and restart the app automatically.",
    });
    write_json(&data_dir.join(UI_ACTIVE_MARKER), &marker)?;
    Ok(Some(marker))
}

/// Restores the desktop-UI files replaced by the active bundle's hot update
/// (or removes files the bundle created), so the dev server hot-reloads the
/// previous UI back. `only_bundle_id` limits rollback to that bundle.
pub fn rollback_bundle_desktop_ui(
    data_dir: &Path,
    only_bundle_id: Option<&str>,
) -> Result<Option<Value>, ForgeError> {
    let marker_path = data_dir.join(UI_ACTIVE_MARKER);
    let raw = match std::fs::read_to_string(&marker_path) {
        Ok(raw) => raw,
        Err(_) => return Ok(None),
    };
    let marker: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let bundle_id = marker
        .get("bundleId")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if let Some(expected) = only_bundle_id {
        if bundle_id != expected {
            return Ok(None);
        }
    }
    let app_dir = PathBuf::from(marker.get("appDir").and_then(|v| v.as_str()).unwrap_or(""));
    let backup_dir = PathBuf::from(
        marker
            .get("backupDir")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );
    let backup_raw = std::fs::read_to_string(backup_dir.join("backup.json")).unwrap_or_default();
    let backup: Value = serde_json::from_str(&backup_raw).unwrap_or(Value::Null);
    let mut restored: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    if let Some(files) = backup.get("files").and_then(|v| v.as_array()) {
        for entry in files {
            let rel = entry.get("rel").and_then(|v| v.as_str()).unwrap_or("");
            if rel.is_empty() || !app_dir.is_dir() {
                continue;
            }
            let live_path = app_dir.join(rel);
            let existed = entry
                .get("existed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let backup_path = backup_dir.join("files").join(rel);
            let label = entry
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or(rel)
                .to_string();
            if existed && backup_path.is_file() {
                if let Some(parent) = live_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&backup_path, &live_path)?;
                restored.push(label);
            } else if live_path.is_file() {
                std::fs::remove_file(&live_path)?;
                removed.push(label);
            }
        }
    }
    let _ = std::fs::remove_file(&marker_path);
    Ok(Some(json!({
        "bundleId": bundle_id,
        "revision": marker.get("revision"),
        "appDir": marker.get("appDir"),
        "restored": restored,
        "removed": removed,
        "rolledBackAt": forge_domain::now_millis(),
        "hotReload": "nsh run dev server hot-reloads the restored desktop UI",
    })))
}

#[cfg(test)]
#[path = "desktop_ui_tests.rs"]
mod tests;
