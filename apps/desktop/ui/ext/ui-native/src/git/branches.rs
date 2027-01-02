//! Git branches operations share the validated command boundary.
use super::{MAX_BRANCHES, ensure_repo, git_ok, git_output, non_empty_param};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn current_branch(root: &Path) -> String {
    git_output(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default()
}

fn branch_exists(root: &Path, name: &str) -> bool {
    git_output(
        root,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ],
    )
    .map(|out| out.status.success())
    .unwrap_or(false)
}

pub(super) fn validate_branch_name(root: &Path, name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 200
        || name.starts_with('-')
        || name.ends_with('/')
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("@{")
        || name.chars().any(|c| {
            c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\' | '\0')
        })
    {
        return Err("分支名不合法".into());
    }
    let out = git_output(root, &["check-ref-format", "--branch", name])?;
    if !out.status.success() {
        return Err("分支名不合法".into());
    }
    Ok(())
}

pub(super) fn branches_route(root: &Path) -> Result<String, String> {
    ensure_repo(root)?;
    let current = current_branch(root);
    let raw = git_ok(
        root,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)%1f%(upstream:short)%1f%(objectname:short)%1f%(committerdate:unix)%1f%(contents:subject)",
            "refs/heads",
        ],
    )?;
    let mut branches = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.split('\x1f');
        let name = parts.next().unwrap_or("").trim().to_string();
        if name.is_empty() {
            continue;
        }
        let upstream = parts.next().unwrap_or("").trim().to_string();
        let short_sha = parts.next().unwrap_or("").trim().to_string();
        let time = parts
            .next()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let subject = parts.next().unwrap_or("").trim().to_string();
        if branches.len() >= MAX_BRANCHES {
            break;
        }
        branches.push(json!({
            "name": name,
            "upstream": upstream,
            "shortSha": short_sha,
            "subject": subject,
            "time": time,
            "isCurrent": !current.is_empty() && name == current,
        }));
    }
    Ok(json!({"current": current, "branches": branches}).to_string())
}

pub(super) fn branch_switch_route(root: &Path, params: &Value) -> Result<String, String> {
    let name = non_empty_param(params, "name")
        .ok_or("missing name")?
        .to_string();
    ensure_repo(root)?;
    validate_branch_name(root, &name)?;
    if !branch_exists(root, &name) {
        return Err(format!("分支不存在：{name}"));
    }
    if current_branch(root) != name {
        git_ok(root, &["switch", &name])?;
    }
    Ok(json!({"ok": true, "branch": name}).to_string())
}

pub(super) fn branch_create_route(root: &Path, params: &Value) -> Result<String, String> {
    let name = non_empty_param(params, "name")
        .ok_or("missing name")?
        .to_string();
    ensure_repo(root)?;
    validate_branch_name(root, &name)?;
    if branch_exists(root, &name) {
        return Err(format!("分支已存在：{name}"));
    }
    git_ok(root, &["switch", "-c", &name])?;
    Ok(json!({"ok": true, "branch": name}).to_string())
}
