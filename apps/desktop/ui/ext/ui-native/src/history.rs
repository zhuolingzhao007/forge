//! Multi-step checkpoint history: list write steps recorded by the tool gateway
//! and roll the workspace back to the state after any recorded step.

use crate::review;
use crate::tasks::{is_safe_id, resolve_run_checkpoint};
use serde_json::{Value, json};
use std::path::Path;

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

fn read_history(run_dir: &Path) -> Result<Vec<Value>, String> {
    let path = run_dir.join("history.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(Vec::new());
    };
    serde_json::from_str::<Vec<Value>>(&text).map_err(|e| format!("步骤历史损坏: {e}"))
}

fn restored_equals_run_start(run_dir: &Path, rel: &str, bytes: &[u8]) -> bool {
    let Ok(text) = std::fs::read_to_string(run_dir.join("manifest.json")) else {
        return false;
    };
    let Ok(entries) = serde_json::from_str::<Vec<Value>>(&text) else {
        return false;
    };
    let Some(entry) = entries.iter().find(|e| e.get("path").and_then(|v| v.as_str()) == Some(rel)) else {
        return false;
    };
    if !entry.get("existed").and_then(|v| v.as_bool()).unwrap_or(false) {
        return false;
    }
    std::fs::read(run_dir.join("files").join(rel))
        .map(|original| original == bytes)
        .unwrap_or(false)
}

/// `/run/steps {runId}` → `{steps: [{step, path, existed, tool}]}`.
pub(crate) fn steps_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let run_id = run_id_param(params)?;
    let (_root, run_dir) = resolve_run_checkpoint(data_dir, run_id)?;
    let entries = read_history(&run_dir)?;
    let steps: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "step": e.get("step").and_then(|v| v.as_u64()).unwrap_or(0),
                "path": e.get("path").and_then(|v| v.as_str()).unwrap_or(""),
                "existed": e.get("existed").and_then(|v| v.as_bool()).unwrap_or(false),
                "tool": e.get("tool").and_then(|v| v.as_str()).unwrap_or(""),
            })
        })
        .collect();
    Ok(json!({"steps": steps}).to_string())
}

/// `/run/rollback-step {runId, step}` → restore files changed after `step` to
/// their state at that step, truncating later history and clearing checkpoints
/// for files that match their pre-run state again.
pub(crate) fn rollback_step_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let run_id = run_id_param(params)?;
    let step = params.get("step").and_then(|v| v.as_u64()).ok_or("missing step")?;
    let (root, run_dir) = resolve_run_checkpoint(data_dir, run_id)?;
    let entries = read_history(&run_dir)?;
    if step as usize > entries.len() {
        return Err("步骤不存在".into());
    }
    let mut affected: Vec<String> = Vec::new();
    for entry in entries.iter().filter(|e| e.get("step").and_then(|v| v.as_u64()).unwrap_or(0) > step) {
        if let Some(path) = entry.get("path").and_then(|v| v.as_str()) {
            if !affected.iter().any(|p| p == path) {
                affected.push(path.to_string());
            }
        }
    }
    let mut cleared: Vec<String> = Vec::new();
    for path in &affected {
        let rel = safe_rel(path)?;
        let Some(first_after) = entries.iter().find(|e| {
            e.get("path").and_then(|v| v.as_str()) == Some(rel.as_str())
                && e.get("step").and_then(|v| v.as_u64()).unwrap_or(0) > step
        }) else {
            continue;
        };
        let existed = first_after.get("existed").and_then(|v| v.as_bool()).unwrap_or(false);
        let target = root.join(&rel);
        if existed {
            let first_step = first_after.get("step").and_then(|v| v.as_u64()).unwrap_or(0);
            let backup = run_dir.join("history").join(format!("{first_step}.bak"));
            let bytes = std::fs::read(&backup).map_err(|e| format!("步骤备份缺失 ({rel}): {e}"))?;
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&target, &bytes).map_err(|e| e.to_string())?;
            if restored_equals_run_start(&run_dir, &rel, &bytes) {
                review::remove_checkpoint_entry(&run_dir, &rel);
                cleared.push(rel);
            }
        } else {
            if target.exists() {
                std::fs::remove_file(&target).map_err(|e| e.to_string())?;
            }
            review::remove_checkpoint_entry(&run_dir, &rel);
            cleared.push(rel);
        }
        crate::project::file_changed(data_dir, &root, path);
    }
    let keep: Vec<Value> = entries
        .iter()
        .filter(|e| e.get("step").and_then(|v| v.as_u64()).unwrap_or(0) <= step)
        .cloned()
        .collect();
    if run_dir.exists() {
        let history_dir = run_dir.join("history");
        if keep.is_empty() {
            let _ = std::fs::remove_dir_all(&history_dir);
            let _ = std::fs::remove_file(run_dir.join("history.json"));
        } else {
            for entry in entries.iter().filter(|e| e.get("step").and_then(|v| v.as_u64()).unwrap_or(0) > step) {
                if let Some(s) = entry.get("step").and_then(|v| v.as_u64()) {
                    let _ = std::fs::remove_file(history_dir.join(format!("{s}.bak")));
                }
            }
            let text = serde_json::to_string_pretty(&keep).map_err(|e| e.to_string())?;
            std::fs::write(run_dir.join("history.json"), text).map_err(|e| e.to_string())?;
        }
    }
    Ok(json!({
        "ok": true,
        "step": step,
        "steps": keep.len(),
        "restored": affected.len(),
        "clearedPaths": cleared,
    })
    .to_string())
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
