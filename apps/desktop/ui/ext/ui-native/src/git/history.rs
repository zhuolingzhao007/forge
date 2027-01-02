//! Git history operations share the validated command boundary.
use super::{
    MAX_COMMIT_DIFF_CHARS, MAX_COMMITS, ensure_repo, git_ok, git_output, stderr_text, truncated,
};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn log_route(root: &Path, params: &Value) -> Result<String, String> {
    ensure_repo(root)?;
    let has_head = git_output(root, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .map(|out| out.status.success())
        .unwrap_or(false);
    if !has_head {
        return Ok(json!({"commits": []}).to_string());
    }
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, MAX_COMMITS as u64) as usize)
        .unwrap_or(40);
    let max_count = format!("--max-count={limit}");
    let out = git_output(
        root,
        &[
            "log",
            &max_count,
            "--date=unix",
            "--decorate=short",
            "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s%x1f%D%x1e",
        ],
    )?;
    if !out.status.success() {
        let err = stderr_text(&out);
        if err.contains("does not have any commits")
            || err.contains("bad default revision")
            || err.contains("unknown revision")
        {
            return Ok(json!({"commits": []}).to_string());
        }
        return Err(if err.is_empty() {
            "读取提交历史失败".into()
        } else {
            err
        });
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut commits = Vec::new();
    for record in raw.split('\x1e') {
        let record = record.trim();
        if record.is_empty() {
            continue;
        }
        let mut parts = record.split('\x1f');
        let sha = parts.next().unwrap_or("").trim().to_string();
        if sha.is_empty() {
            continue;
        }
        let short_sha = parts.next().unwrap_or("").trim().to_string();
        let author = parts.next().unwrap_or("").trim().to_string();
        let time = parts
            .next()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let subject = parts.next().unwrap_or("").trim().to_string();
        let refs = parts.next().unwrap_or("").trim().to_string();
        commits.push(json!({
            "sha": sha,
            "shortSha": short_sha,
            "author": author,
            "time": time,
            "subject": subject,
            "refs": refs,
        }));
    }
    Ok(json!({"commits": commits}).to_string())
}

pub(crate) fn validate_sha(raw: &str) -> Result<String, String> {
    let sha = raw.trim();
    if sha.len() < 4 || sha.len() > 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid commit sha".into());
    }
    Ok(sha.to_string())
}

pub(super) fn show_route(root: &Path, params: &Value) -> Result<String, String> {
    let sha = validate_sha(
        params
            .get("sha")
            .and_then(|v| v.as_str())
            .ok_or("missing sha")?,
    )?;
    ensure_repo(root)?;
    let meta_raw = git_ok(
        root,
        &[
            "show",
            "-s",
            "--date=unix",
            "--format=%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%b",
            &sha,
        ],
    )?;
    let mut parts = meta_raw.splitn(7, '\x1f');
    let full_sha = parts.next().unwrap_or("").trim().to_string();
    let short_sha = parts.next().unwrap_or("").trim().to_string();
    let author = parts.next().unwrap_or("").trim().to_string();
    let email = parts.next().unwrap_or("").trim().to_string();
    let time = parts
        .next()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let subject = parts.next().unwrap_or("").trim().to_string();
    let body = parts.next().unwrap_or("").trim().to_string();
    let numstat = git_ok(root, &["show", "--numstat", "--format=", &sha])?;
    let mut files = Vec::new();
    for line in numstat.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut cols = line.splitn(3, '\t');
        let additions = cols.next().unwrap_or("").trim().parse::<i64>().ok();
        let deletions = cols.next().unwrap_or("").trim().parse::<i64>().ok();
        let path = cols.next().unwrap_or("").trim().to_string();
        if path.is_empty() {
            continue;
        }
        files.push(json!({"path": path, "additions": additions, "deletions": deletions}));
    }
    let diff_raw = git_ok(
        root,
        &[
            "show",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--format=",
            &sha,
        ],
    )?;
    let (diff, was_truncated) = truncated(&diff_raw, MAX_COMMIT_DIFF_CHARS);
    Ok(json!({
        "sha": full_sha,
        "shortSha": short_sha,
        "author": author,
        "email": email,
        "time": time,
        "subject": subject,
        "body": body,
        "files": files,
        "diff": diff,
        "truncated": was_truncated,
    })
    .to_string())
}
