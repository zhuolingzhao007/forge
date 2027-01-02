//! Git sync operations share the validated command boundary.
use super::branches::current_branch;
use super::{SYNC_TIMEOUT_MS, ensure_repo, git_ok, git_output};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

pub(super) fn git_output_with_timeout(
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

pub(super) fn sync_route(root: &Path, params: &Value) -> Result<String, String> {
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
