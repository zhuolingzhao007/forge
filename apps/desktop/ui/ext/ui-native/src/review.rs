//! Per-hunk review: recompute canonical diff hunks between a run's pre-edit
//! backup and the current file, and revert a single hunk back to the backup.

use crate::tasks::{is_safe_id, resolve_run_checkpoint};
use serde_json::{Value, json};
use std::path::Path;
use similar::{DiffOp, TextDiff};

const CONTEXT_RADIUS: usize = 3;

fn safe_rel(raw: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw.contains('\0')
        || Path::new(raw).is_absolute()
        || raw.split('/').any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err("invalid path".into());
    }
    Ok(raw.to_string())
}

fn run_id_param(params: &Value) -> Result<&str, String> {
    let run_id = params
        .get("runId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing runId")?;
    if !is_safe_id(run_id) {
        return Err("invalid runId".into());
    }
    Ok(run_id)
}

fn op_ranges(op: &DiffOp) -> (usize, usize, usize, usize) {
    match *op {
        DiffOp::Equal { old_index, new_index, len } => (old_index, len, new_index, len),
        DiffOp::Delete { old_index, old_len, new_index } => (old_index, old_len, new_index, 0),
        DiffOp::Insert { old_index, new_index, new_len } => (old_index, 0, new_index, new_len),
        DiffOp::Replace { old_index, old_len, new_index, new_len } => (old_index, old_len, new_index, new_len),
    }
}

fn group_ranges(group: &[DiffOp]) -> (usize, usize, usize, usize) {
    let mut old_start = usize::MAX;
    let mut old_end = 0usize;
    let mut new_start = usize::MAX;
    let mut new_end = 0usize;
    for op in group {
        let (os, ol, ns, nl) = op_ranges(op);
        old_start = old_start.min(os);
        old_end = old_end.max(os + ol);
        new_start = new_start.min(ns);
        new_end = new_end.max(ns + nl);
    }
    if old_start == usize::MAX {
        return (0, 0, 0, 0);
    }
    (old_start, old_end, new_start, new_end)
}

/// Describes whether the checkpoint manifest has an entry for `rel`, and if the
/// file existed before the run. Missing manifest/entry returns `None`.
fn manifest_existed(run_dir: &Path, rel: &str) -> Result<Option<bool>, String> {
    let Ok(text) = std::fs::read_to_string(run_dir.join("manifest.json")) else {
        return Ok(None);
    };
    let entries: Vec<Value> = serde_json::from_str(&text).map_err(|e| format!("撤销清单损坏: {e}"))?;
    Ok(entries
        .iter()
        .find(|e| e.get("path").and_then(|v| v.as_str()) == Some(rel))
        .map(|e| e.get("existed").and_then(|v| v.as_bool()).unwrap_or(false)))
}

fn load_original(run_dir: &Path, rel: &str, existed: bool) -> Result<String, String> {
    if !existed {
        return Ok(String::new());
    }
    std::fs::read_to_string(run_dir.join("files").join(rel))
        .map_err(|e| format!("原始文件备份缺失或不是 UTF-8 文本: {e}"))
}

fn load_current(root: &Path, rel: &str) -> Result<String, String> {
    match std::fs::read_to_string(root.join(rel)) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("无法读取当前文件（可能不是 UTF-8 文本）: {e}")),
    }
}

pub(crate) fn remove_checkpoint_entry(run_dir: &Path, rel: &str) {
    let manifest_path = run_dir.join("manifest.json");
    let Ok(text) = std::fs::read_to_string(&manifest_path) else {
        return;
    };
    let Ok(entries) = serde_json::from_str::<Vec<Value>>(&text) else {
        return;
    };
    let remaining: Vec<Value> = entries
        .into_iter()
        .filter(|e| e.get("path").and_then(|v| v.as_str()) != Some(rel))
        .collect();
    let _ = std::fs::remove_file(run_dir.join("files").join(rel));
    if remaining.is_empty() {
        let _ = std::fs::remove_dir_all(run_dir);
    } else if let Ok(serialized) = serde_json::to_string(&remaining) {
        let _ = std::fs::write(manifest_path, serialized);
    }
}

/// `/run/hunks {runId, path}` → canonical hunks between the pre-run backup and current file.
pub(crate) fn hunks_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let run_id = run_id_param(params)?;
    let rel = safe_rel(params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?)?;
    let (root, run_dir) = resolve_run_checkpoint(data_dir, run_id)?;
    let existed = manifest_existed(&run_dir, &rel)?.ok_or("这轮修改没有该文件的备份")?;
    let original = load_original(&run_dir, &rel, existed)?;
    let current = load_current(&root, &rel)?;
    let diff = TextDiff::from_lines(&original, &current);
    let mut unified = diff.unified_diff();
    unified.context_radius(CONTEXT_RADIUS);
    let mut hunks = Vec::new();
    for (index, hunk) in unified.iter_hunks().enumerate() {
        let text = hunk.to_string();
        let text = text.strip_suffix('\n').unwrap_or(&text);
        let header = text.lines().next().unwrap_or("").to_string();
        let (old_start, old_end, new_start, new_end) = group_ranges(hunk.ops());
        hunks.push(json!({
            "index": index,
            "header": header,
            "text": text,
            "oldStart": old_start,
            "oldLines": old_end.saturating_sub(old_start),
            "newStart": new_start,
            "newLines": new_end.saturating_sub(new_start),
        }));
    }
    Ok(json!({"path": rel, "existed": existed, "hunks": hunks}).to_string())
}

/// `/run/revert-hunk {runId, path, hunkIndex}` → rebuild the file keeping every
/// other hunk and restoring the selected hunk to its pre-run text.
pub(crate) fn revert_hunk_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let run_id = run_id_param(params)?;
    let rel = safe_rel(params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?)?;
    let index = params
        .get("hunkIndex")
        .and_then(|v| v.as_u64())
        .ok_or("missing hunkIndex")? as usize;
    let (root, run_dir) = resolve_run_checkpoint(data_dir, run_id)?;
    let existed = manifest_existed(&run_dir, &rel)?.ok_or("这轮修改没有该文件的备份")?;
    let original = load_original(&run_dir, &rel, existed)?;
    let current = load_current(&root, &rel)?;
    let diff = TextDiff::from_lines(&original, &current);
    let groups = diff.grouped_ops(CONTEXT_RADIUS);
    if groups.is_empty() {
        return Err("当前文件没有可拒绝的差异块".into());
    }
    if index >= groups.len() {
        return Err("差异块不存在，文件可能已被修改，请刷新后重试".into());
    }
    let old_slices = diff.old_slices();
    let new_slices = diff.new_slices();
    let mut rebuilt = String::new();
    let mut cursor = 0usize;
    for (i, group) in groups.iter().enumerate() {
        let (old_start, old_end, new_start, new_end) = group_ranges(group);
        if new_start < cursor || new_end > new_slices.len() || old_end > old_slices.len() {
            return Err("差异结构异常，无法安全还原".into());
        }
        for line in &new_slices[cursor..new_start] {
            rebuilt.push_str(line);
        }
        let source = if i == index {
            &old_slices[old_start..old_end]
        } else {
            &new_slices[new_start..new_end]
        };
        for line in source {
            rebuilt.push_str(line);
        }
        cursor = new_end;
    }
    for line in &new_slices[cursor..] {
        rebuilt.push_str(line);
    }
    let target = root.join(&rel);
    let clears_file = if existed {
        std::fs::write(&target, &rebuilt).map_err(|e| e.to_string())?;
        rebuilt == original
    } else if rebuilt.is_empty() {
        if target.exists() {
            std::fs::remove_file(&target).map_err(|e| e.to_string())?;
        }
        true
    } else {
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&target, &rebuilt).map_err(|e| e.to_string())?;
        false
    };
    crate::project::file_changed(data_dir, &root, &rel);
    if clears_file {
        remove_checkpoint_entry(&run_dir, &rel);
    }
    Ok(json!({
        "ok": true,
        "path": rel,
        "clearsFile": clears_file,
        "remainingHunks": groups.len().saturating_sub(1),
    })
    .to_string())
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
