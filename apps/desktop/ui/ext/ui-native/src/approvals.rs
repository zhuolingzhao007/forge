//! Per-conversation approval memory: remembered command prefixes and `tool:path`
//! actions that bypass the Ask gate for this thread.

use crate::truncate_chars;
use crate::tasks::is_safe_id;
use forge_application::Forge;
use forge_tools::ApprovalRequest;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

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

fn overview_json(data_dir: &Path, forge: &Forge) -> Result<String, String> {
    let mut titles: HashMap<String, (String, String)> = HashMap::new();
    if let Ok(rows) = forge.storage.list_recent_runs_with_project(1000) {
        for (run, thread_id, project_name) in rows {
            titles
                .entry(thread_id)
                .or_insert_with(|| (truncate_chars(&run.request, 60), project_name));
        }
    }

    let mut threads: Vec<(usize, String, String, String, ThreadApprovals)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(data_dir.join("approvals")) {
        let mut paths: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|ft| ft.is_file()).unwrap_or(false))
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let stem = name.strip_suffix(".json")?;
                if is_safe_id(stem) { Some(stem.to_string()) } else { None }
            })
            .collect();
        paths.sort();
        for thread_id in paths.into_iter().take(200) {
            let rules = load(data_dir, &thread_id);
            let count = rules.command_prefixes.len() + rules.actions.len();
            if count == 0 {
                continue;
            }
            let (title, project) = titles
                .get(&thread_id)
                .filter(|(t, _)| !t.is_empty())
                .cloned()
                .unwrap_or_else(|| (thread_id.chars().take(8).collect(), String::new()));
            threads.push((count, thread_id, title, project, rules));
        }
    }

    threads.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    let total_rules: usize = threads.iter().map(|t| t.0).sum();
    let items: Vec<Value> = threads
        .into_iter()
        .map(|(count, thread_id, title, project, rules)| {
            json!({
                "threadId": thread_id,
                "title": title,
                "project": project,
                "commandPrefixes": rules.command_prefixes,
                "actions": rules.actions,
                "count": count,
            })
        })
        .collect();
    Ok(json!({"threads": items, "totalRules": total_rules}).to_string())
}

/// `/approvals/overview { clearAll?, clearThread?, threadId?, removeCommand?, removeAction? }`
pub(crate) fn overview_route(data_dir: &Path, forge: &Forge, params: &Value) -> Result<String, String> {
    let dir = data_dir.join("approvals");
    if params.get("clearAll").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                if !entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
                let Some(stem) = name.strip_suffix(".json") else { continue };
                if is_safe_id(stem) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
    if params.get("clearThread").and_then(|v| v.as_bool()).unwrap_or(false) {
        let thread_id = params
            .get("threadId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("missing threadId")?;
        let path = approvals_path(data_dir, thread_id)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let remove_command = params
        .get("removeCommand")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let remove_action = params
        .get("removeAction")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if remove_command.is_some() || remove_action.is_some() {
        let thread_id = params
            .get("threadId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("missing threadId")?;
        if !is_safe_id(thread_id) {
            return Err("invalid threadId".into());
        }
        let mut current = load(data_dir, thread_id);
        if let Some(cmd) = remove_command {
            current.command_prefixes.retain(|x| x != cmd);
        }
        if let Some(action) = remove_action {
            current.actions.retain(|x| x != action);
        }
        if current.command_prefixes.is_empty() && current.actions.is_empty() {
            let _ = std::fs::remove_file(approvals_path(data_dir, thread_id)?);
        } else {
            save(data_dir, thread_id, current)?;
        }
    }
    overview_json(data_dir, forge)
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;
