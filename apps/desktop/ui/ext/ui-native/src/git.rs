//! Git panel routes: workspace status, per-file diff, stage/unstage and commit.
//! Commands run directly in the opened project root (never through a shell).

use super::*;
use std::process::Command;

const MAX_FILES: usize = 500;
const MAX_DIFF_CHARS: usize = 120_000;
const MAX_COMMIT_CHARS: usize = 4000;
const MAX_STAGE_PATHS: usize = 200;
const MAX_BRANCHES: usize = 200;
const MAX_COMMITS: usize = 60;
const MAX_COMMIT_DIFF_CHARS: usize = 160_000;
const SYNC_TIMEOUT_MS: u64 = 60_000;

fn non_empty_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn safe_rel(raw: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw.contains('\0')
        || Path::new(raw).is_absolute()
        || raw
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err("invalid path".into());
    }
    Ok(raw.to_string())
}

pub(crate) fn git_output(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .current_dir(root)
        .arg("--no-pager")
        .args(args)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .output()
        .map_err(|e| format!("无法运行 git: {e}"))
}

pub(crate) fn stderr_text(out: &std::process::Output) -> String {
    let mut text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if text.is_empty() {
        text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    }
    text
}

pub(crate) fn git_ok(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_output(root, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = stderr_text(&out);
        Err(if err.is_empty() {
            "git 命令失败".into()
        } else {
            err
        })
    }
}

pub(crate) fn ensure_repo(root: &Path) -> Result<(), String> {
    let top = git_ok(root, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "当前项目不是 Git 仓库".to_string())?;
    let top =
        std::fs::canonicalize(top.trim()).map_err(|e| format!("无法定位 Git 仓库根目录: {e}"))?;
    if top != root {
        return Err(format!(
            "当前项目不是 Git 仓库根目录（仓库根目录为 {}）",
            top.display()
        ));
    }
    Ok(())
}

pub(crate) fn truncated(raw: &str, max: usize) -> (String, bool) {
    if raw.chars().count() <= max {
        (raw.to_string(), false)
    } else {
        (raw.chars().take(max).collect(), true)
    }
}

fn parse_status_header(header: &str) -> (String, String, i64, i64) {
    if let Some(rest) = header.strip_prefix("No commits yet on ") {
        return (rest.trim().to_string(), String::new(), 0, 0);
    }
    if let Some(rest) = header.strip_prefix("Initial commit on ") {
        return (rest.trim().to_string(), String::new(), 0, 0);
    }
    let left = header.split(" [").next().unwrap_or(header);
    let (branch, upstream) = if left.starts_with("HEAD (no branch)") {
        ("HEAD".to_string(), String::new())
    } else if let Some((local, remote)) = left.split_once("...") {
        (local.trim().to_string(), remote.trim().to_string())
    } else {
        (left.trim().to_string(), String::new())
    };
    let mut ahead = 0i64;
    let mut behind = 0i64;
    if let Some(open) = header.find('[') {
        let close = header.rfind(']').unwrap_or(header.len());
        let stats = header.get(open + 1..close).unwrap_or("");
        for part in stats.split(',') {
            let p = part.trim();
            if let Some(n) = p.strip_prefix("ahead ") {
                ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = p.strip_prefix("behind ") {
                behind = n.trim().parse().unwrap_or(0);
            }
        }
    }
    (branch, upstream, ahead, behind)
}

fn parse_status(raw: &str) -> (String, String, i64, i64, Vec<Value>, bool) {
    let mut branch = String::new();
    let mut upstream = String::new();
    let mut ahead = 0i64;
    let mut behind = 0i64;
    let mut files: Vec<Value> = Vec::new();
    let mut was_truncated = false;
    let mut tokens = raw.split('\0');
    while let Some(tok) = tokens.next() {
        if tok.is_empty() {
            continue;
        }
        if let Some(header) = tok.strip_prefix("## ") {
            let parsed = parse_status_header(header);
            branch = parsed.0;
            upstream = parsed.1;
            ahead = parsed.2;
            behind = parsed.3;
            continue;
        }
        if tok.len() < 4 {
            continue;
        }
        let x = &tok[0..1];
        let y = &tok[1..2];
        let path = &tok[3..];
        let mut old_path: Option<String> = None;
        if matches!(x, "R" | "C") || matches!(y, "R" | "C") {
            // Porcelain -z emits the original path as the following token for renames/copies.
            old_path = tokens.next().filter(|s| !s.is_empty()).map(str::to_string);
        }
        if files.len() >= MAX_FILES {
            was_truncated = true;
            continue;
        }
        let untracked = x == "?" && y == "?";
        let staged = !untracked && x != " ";
        let unstaged = untracked || y != " ";
        files.push(json!({
            "path": path,
            "oldPath": old_path,
            "index": x,
            "worktree": y,
            "status": format!("{x}{y}"),
            "staged": staged,
            "unstaged": unstaged,
            "untracked": untracked,
        }));
    }
    (branch, upstream, ahead, behind, files, was_truncated)
}

fn status_json(root: &Path) -> Result<Value, String> {
    ensure_repo(root)?;
    let raw = git_ok(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--untracked-files=all",
        ],
    )?;
    let (branch, upstream, ahead, behind, files, was_truncated) = parse_status(&raw);
    Ok(json!({
        "branch": branch,
        "upstream": upstream,
        "ahead": ahead,
        "behind": behind,
        "files": files,
        "truncated": was_truncated,
    }))
}

fn diff_route(root: &Path, params: &Value) -> Result<String, String> {
    let rel = safe_rel(
        params
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or("missing path")?,
    )?;
    ensure_repo(root)?;
    let staged_raw = git_ok(
        root,
        &[
            "diff",
            "--cached",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--",
            &rel,
        ],
    )?;
    let mut unstaged_raw = git_ok(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--",
            &rel,
        ],
    )?;
    let tracked = git_output(root, &["ls-files", "--error-unmatch", "--", &rel])
        .map(|out| out.status.success())
        .unwrap_or(false);
    let mut untracked = false;
    if !tracked && root.join(&rel).is_file() {
        untracked = true;
        let out = git_output(
            root,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-index",
                "--",
                "/dev/null",
                &rel,
            ],
        )?;
        // `--no-index` exits 1 when the inputs differ; 0 means an empty file.
        if out.status.code() != Some(0) && out.status.code() != Some(1) {
            let err = stderr_text(&out);
            return Err(if err.is_empty() {
                "读取文件差异失败".into()
            } else {
                err
            });
        }
        unstaged_raw = String::from_utf8_lossy(&out.stdout).into_owned();
    }
    let (staged, staged_cut) = truncated(&staged_raw, MAX_DIFF_CHARS);
    let (unstaged, unstaged_cut) = truncated(&unstaged_raw, MAX_DIFF_CHARS);
    Ok(json!({
        "path": rel,
        "staged": staged,
        "unstaged": unstaged,
        "untracked": untracked,
        "truncated": staged_cut || unstaged_cut,
    })
    .to_string())
}

fn stage_paths(params: &Value) -> Result<Vec<String>, String> {
    let mut paths: Vec<String> = Vec::new();
    if let Some(list) = params.get("paths").and_then(|v| v.as_array()) {
        for item in list {
            let raw = item.as_str().ok_or("invalid paths")?;
            let rel = safe_rel(raw)?;
            if !paths.contains(&rel) {
                paths.push(rel);
            }
        }
    } else if let Some(raw) = params.get("path").and_then(|v| v.as_str()) {
        paths.push(safe_rel(raw)?);
    }
    if paths.is_empty() {
        return Err("missing paths".into());
    }
    if paths.len() > MAX_STAGE_PATHS {
        return Err(format!("一次最多操作 {MAX_STAGE_PATHS} 个文件"));
    }
    Ok(paths)
}

fn stage_route(root: &Path, params: &Value) -> Result<String, String> {
    let paths = stage_paths(params)?;
    ensure_repo(root)?;
    let stage = params
        .get("stage")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mut args: Vec<&str> = if stage {
        vec!["add", "-A", "--"]
    } else {
        vec!["reset", "-q", "--"]
    };
    args.extend(paths.iter().map(String::as_str));
    git_ok(root, &args)?;
    Ok(json!({"ok": true, "stage": stage, "count": paths.len()}).to_string())
}

fn commit_route(root: &Path, params: &Value) -> Result<String, String> {
    let message = params
        .get("message")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if message.is_empty() {
        return Err("请填写提交信息".into());
    }
    if message.chars().count() > MAX_COMMIT_CHARS {
        return Err(format!("提交信息不能超过 {MAX_COMMIT_CHARS} 个字符"));
    }
    ensure_repo(root)?;
    let staged_probe = git_output(root, &["diff", "--cached", "--quiet", "--no-ext-diff"])?;
    if staged_probe.status.success() {
        return Err("没有已暂存的更改".into());
    }
    if staged_probe.status.code() != Some(1) {
        let err = stderr_text(&staged_probe);
        return Err(if err.is_empty() {
            "无法读取暂存区".into()
        } else {
            err
        });
    }
    let out = git_output(root, &["commit", "-m", message])?;
    if !out.status.success() {
        let err = stderr_text(&out);
        return Err(if err.is_empty() {
            "提交失败".into()
        } else {
            err
        });
    }
    let mut summary = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let err_text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !err_text.is_empty() {
        if !summary.is_empty() {
            summary.push('\n');
        }
        summary.push_str(&err_text);
    }
    Ok(json!({"ok": true, "output": summary}).to_string())
}

fn current_branch(root: &Path) -> String {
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

fn validate_branch_name(root: &Path, name: &str) -> Result<(), String> {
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

fn branches_route(root: &Path) -> Result<String, String> {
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

fn branch_switch_route(root: &Path, params: &Value) -> Result<String, String> {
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

fn branch_create_route(root: &Path, params: &Value) -> Result<String, String> {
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

fn log_route(root: &Path, params: &Value) -> Result<String, String> {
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

fn show_route(root: &Path, params: &Value) -> Result<String, String> {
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

fn discard_route(root: &Path, params: &Value) -> Result<String, String> {
    let rel = safe_rel(
        params
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or("missing path")?,
    )?;
    ensure_repo(root)?;
    let tracked = git_output(root, &["ls-files", "--error-unmatch", "--", &rel])
        .map(|out| out.status.success())
        .unwrap_or(false);
    if tracked {
        git_ok(root, &["restore", "--worktree", "--", &rel])?;
        return Ok(json!({"ok": true, "path": rel, "untracked": false}).to_string());
    }
    let abs = root.join(&rel);
    let meta = std::fs::symlink_metadata(&abs).map_err(|_| "文件不存在".to_string())?;
    if meta.is_dir() {
        return Err("只能还原文件，不能删除目录".into());
    }
    std::fs::remove_file(&abs).map_err(|e| format!("删除文件失败: {e}"))?;
    Ok(json!({"ok": true, "path": rel, "untracked": true}).to_string())
}

fn git_output_with_timeout(
    root: &Path,
    args: &[&str],
    timeout_ms: u64,
) -> Result<std::process::Output, String> {
    use std::io::Read;
    let mut child = Command::new("git")
        .current_dir(root)
        .arg("--no-pager")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .spawn()
        .map_err(|e| format!("无法运行 git: {e}"))?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = out_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = err_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed().as_millis() as u64 >= timeout_ms {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_reader.join();
                    let _ = err_reader.join();
                    return Err(format!("git 操作超时（{} 秒）", timeout_ms / 1000));
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("等待 git 进程失败: {e}"));
            }
        }
    };
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn sync_route(root: &Path, params: &Value) -> Result<String, String> {
    let op = params
        .get("op")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    ensure_repo(root)?;
    let remotes_raw = git_ok(root, &["remote"])?;
    let remotes: Vec<&str> = remotes_raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if remotes.is_empty() {
        return Err("未配置远程仓库".into());
    }
    let args: Vec<String>;
    match op.as_str() {
        "fetch" => args = vec!["fetch".into(), "--prune".into()],
        "pull" => args = vec!["pull".into()],
        "push" => {
            let has_upstream = git_output(
                root,
                &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
            )
            .map(|out| out.status.success())
            .unwrap_or(false);
            if has_upstream {
                args = vec!["push".into()];
            } else {
                let branch = current_branch(root);
                if branch.is_empty() {
                    return Err("当前不在分支上，无法推送".into());
                }
                let remote = if remotes.contains(&"origin") {
                    "origin"
                } else {
                    remotes[0]
                };
                args = vec!["push".into(), "-u".into(), remote.into(), branch];
            }
        }
        _ => return Err("不支持的同步操作".into()),
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = git_output_with_timeout(root, &arg_refs, SYNC_TIMEOUT_MS)?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let text = [stdout, stderr]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if !out.status.success() {
        return Err(if text.is_empty() {
            format!("{op} 失败")
        } else {
            text
        });
    }
    Ok(json!({"ok": true, "op": op, "output": text}).to_string())
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    let workspace = non_empty_param(params, "workspace").ok_or("missing workspace")?;
    let forge = forge_for(data_dir)?;
    let root = files::project_root(&forge, workspace)?;
    let result = match route {
        "/git/status" => Ok(status_json(&root)?.to_string()),
        "/git/diff" => diff_route(&root, params),
        "/git/stage" => stage_route(&root, params),
        "/git/commit" => commit_route(&root, params),
        "/git/branches" => branches_route(&root),
        "/git/branch/switch" => branch_switch_route(&root, params),
        "/git/branch/create" => branch_create_route(&root, params),
        "/git/log" => log_route(&root, params),
        "/git/show" => show_route(&root, params),
        "/git/discard" => discard_route(&root, params),
        "/git/sync" => sync_route(&root, params),
        "/git/ai/commit-message" => crate::git_ai::commit_message_route(&root, params, data_dir),
        "/git/ai/review" => crate::git_ai::review_route(&root, params, data_dir),
        "/git/ai/explain" => crate::git_ai::explain_route(&root, params, data_dir),
        other => Err(format!("unknown route: {other}")),
    };
    // A failed pull can still leave conflict markers on disk.
    if matches!(route, "/git/branch/switch" | "/git/branch/create" | "/git/discard" | "/git/sync") {
        if let Ok(Some(project)) = forge.storage.find_project_by_root(&root.to_string_lossy()) {
            if let Ok(graph) = forge.workspace_graph(&project) { graph.invalidate(&[]); }
        }
    }
    result
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
