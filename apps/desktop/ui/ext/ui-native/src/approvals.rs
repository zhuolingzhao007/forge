//! Per-conversation approval memory: remembered command prefixes and `tool:path`
//! actions that bypass the Ask gate for this thread.

use super::*;

const MAX_RULES: usize = 64;
const MAX_RULE_CHARS: usize = 200;

#[derive(Default, Clone)]
pub(crate) struct ThreadApprovals {
    pub(crate) command_prefixes: Vec<String>,
    pub(crate) actions: Vec<String>,
}

impl ThreadApprovals {
    pub(crate) fn json(&self) -> Value {
        json!({"commandPrefixes": self.command_prefixes, "actions": self.actions})
    }
}

fn approvals_path(data_dir: &Path, thread_id: &str) -> Result<PathBuf, String> {
    if !is_safe_id(thread_id) {
        return Err("invalid threadId".into());
    }
    Ok(data_dir.join("approvals").join(format!("{thread_id}.json")))
}

fn clean_rules(value: Option<&Value>) -> Vec<String> {
    let Some(list) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let Some(raw) = item.as_str() else { continue };
        let cleaned = raw.replace(['\r', '\n'], " ").trim().to_string();
        if cleaned.is_empty() || cleaned.chars().count() > MAX_RULE_CHARS {
            continue;
        }
        if !out.iter().any(|x| x == &cleaned) {
            out.push(cleaned);
        }
        if out.len() >= MAX_RULES {
            break;
        }
    }
    out
}

pub(crate) fn load(data_dir: &Path, thread_id: &str) -> ThreadApprovals {
    let Ok(path) = approvals_path(data_dir, thread_id) else {
        return ThreadApprovals::default();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return ThreadApprovals::default();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return ThreadApprovals::default();
    };
    ThreadApprovals {
        command_prefixes: clean_rules(value.get("commandPrefixes")),
        actions: clean_rules(value.get("actions")),
    }
}

pub(crate) fn save(data_dir: &Path, thread_id: &str, approvals: ThreadApprovals) -> Result<ThreadApprovals, String> {
    let path = approvals_path(data_dir, thread_id)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let cleaned = ThreadApprovals {
        command_prefixes: clean_rules(Some(&json!(approvals.command_prefixes))),
        actions: clean_rules(Some(&json!(approvals.actions))),
    };
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, cleaned.json().to_string()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(cleaned)
}

/// Extract the command prefix remembered for a run_command approval summary.
pub(crate) fn command_prefix(summary: &str) -> Option<String> {
    let rest = summary.trim().strip_prefix("run ")?;
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let mut prefix = tokens[0].to_string();
    if tokens.len() > 1 && !tokens[1].starts_with('-') {
        prefix.push(' ');
        prefix.push_str(tokens[1]);
    }
    Some(prefix)
}

/// Remember an approved action for this thread (called by the approval gate).
pub(crate) fn remember(data_dir: &Path, thread_id: &str, request: &ApprovalRequest) {
    let mut current = load(data_dir, thread_id);
    if request.tool == "run_command" {
        if let Some(prefix) = command_prefix(&request.summary) {
            if !current.command_prefixes.iter().any(|x| x == &prefix) {
                current.command_prefixes.push(prefix);
            }
        }
    } else {
        let path = request.path.as_deref().map(str::trim).unwrap_or("");
        let key = if path.is_empty() {
            request.tool.clone()
        } else {
            format!("{}:{}", request.tool, path)
        };
        if !current.actions.iter().any(|x| x == &key) {
            current.actions.push(key);
        }
    }
    let _ = save(data_dir, thread_id, current);
}

/// `/thread/approvals { threadId, commandPrefixes?, actions?, clear? }`
pub(crate) fn route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let thread_id = params
        .get("threadId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing threadId")?;
    if !is_safe_id(thread_id) {
        return Err("invalid threadId".into());
    }
    let updating = params.get("commandPrefixes").is_some()
        || params.get("actions").is_some()
        || params.get("clear").is_some();
    if !updating {
        return Ok(load(data_dir, thread_id).json().to_string());
    }
    let next = if params.get("clear").and_then(|v| v.as_bool()).unwrap_or(false) {
        ThreadApprovals::default()
    } else {
        let mut current = load(data_dir, thread_id);
        if params.get("commandPrefixes").is_some() {
            current.command_prefixes = clean_rules(params.get("commandPrefixes"));
        }
        if params.get("actions").is_some() {
            current.actions = clean_rules(params.get("actions"));
        }
        current
    };
    let saved = save(data_dir, thread_id, next)?;
    Ok(saved.json().to_string())
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;
