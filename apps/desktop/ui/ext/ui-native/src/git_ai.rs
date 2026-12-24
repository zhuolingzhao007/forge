//! AI-assisted Git actions: commit message drafting, diff review and diff
//! explanation. All model calls are single-shot, tool-less sessions through the
//! shared Pi runtime (`model_once`); they only read git output and never modify
//! the repository, bypass ToolGateway or alter approval policy.

use super::*;
use std::path::Path;

const MAX_AI_DIFF_CHARS: usize = 48_000;
const MAX_AI_REVIEW_CHARS: usize = 60_000;
const MAX_REVIEW_ISSUES: usize = 20;
const MAX_UNTRACKED_FILES: usize = 40;
const MAX_UNTRACKED_FILE_DIFF_CHARS: usize = 12_000;

const COMMIT_SYSTEM_PROMPT: &str = r#"You write git commit messages for a software project. Reply with ONLY the commit message — no code fences, no surrounding quotes, no explanation. Use one concise subject line (<= 72 characters), then if the change is large an optional blank line and a short body wrapped at 72 characters. Match the language and style of the recent commit subjects when provided. Focus on what changed and why."#;

const REVIEW_SYSTEM_PROMPT: &str = r#"You review code changes for bugs, regressions, security issues and maintainability problems. Reply with ONLY a JSON object (no prose, no code fences) with this shape:
{
  "summary": "<short overall assessment in Chinese>",
  "issues": [
    {"severity": "high" | "medium" | "low", "path": "<file path>", "line": <number or null>, "title": "<short title>", "detail": "<why it matters and how to fix>"}
  ]
}
Rules: only report real issues grounded in the provided diff; if the change looks fine return an empty issues array and a positive summary; keep at most 15 issues; use file paths exactly as shown in the diff; write summary/title/detail in Chinese."#;

const EXPLAIN_SYSTEM_PROMPT: &str = r#"You explain code changes clearly and concisely in Chinese. Given a diff, explain what changed, why it likely changed, any risks or behavior changes, and how to verify it. Use short plain-text sections or bullets; do not output JSON or code fences. Base your answer only on the provided diff."#;

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Picks the model for a Git AI action: explicit request value, then the
/// remembered default in `ui-settings.json`, then the first configured model.
pub(crate) fn resolve_git_model(data_dir: &Path, params: &Value) -> Option<(String, String)> {
    let raw = str_param(params, "model")
        .or_else(|| str_param(params, "modelRef"))
        .filter(|s| *s != "auto")
        .map(str::to_string)
        .or_else(|| {
            load_ui_settings(data_dir)
                .model
                .filter(|m| !m.is_empty() && m != "auto")
        });
    if let Some(raw) = raw {
        if let Some((provider, id)) = raw.split_once("::") {
            let provider = provider.trim();
            let id = id.trim();
            if !provider.is_empty() && !id.is_empty() {
                return Some((provider.to_string(), id.to_string()));
            }
        }
    }
    let (models, _) = load_models(data_dir);
    models.first().map(|m| (m.provider.clone(), m.id.clone()))
}

fn resolve_thinking(data_dir: &Path, params: &Value) -> String {
    str_param(params, "thinkingLevel")
        .filter(|v| valid_thinking_level(v))
        .map(str::to_string)
        .or_else(|| {
            load_ui_settings(data_dir)
                .thinking_level
                .filter(|v| valid_thinking_level(v))
        })
        .unwrap_or_else(|| "low".into())
}

fn run_model_once(
    data_dir: &Path,
    system: &str,
    user: &str,
    model: Option<(String, String)>,
    thinking: String,
    timeout_secs: u64,
) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let data_dir = data_dir.to_path_buf();
    let system = system.to_string();
    let user = user.to_string();
    tokio_rt().spawn(async move {
        let result = model_once::prompt_model_once(
            &data_dir,
            &system,
            &user,
            model,
            thinking,
            timeout_secs,
        )
        .await;
        let _ = tx.send(result);
    });
    rx.recv().map_err(|e| format!("模型任务中断: {e}"))?
}

fn clean_model_text(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if let Some(rest) = text.strip_prefix("```") {
        text = match rest.find('\n') {
            Some(nl) => rest[nl + 1..].to_string(),
            None => rest.to_string(),
        };
        text = text.trim_end_matches("```").trim().to_string();
    }
    text.trim().to_string()
}

fn clean_commit_message(raw: &str) -> String {
    let mut text = clean_model_text(raw);
    for quote in ['"', '\'', '`'] {
        if text.chars().count() >= 2 && text.starts_with(quote) && text.ends_with(quote) {
            text = text[quote.len_utf8()..text.len() - quote.len_utf8()].trim().to_string();
        }
    }
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn extract_json_object(text: &str) -> Option<String> {
    let cleaned = clean_model_text(text);
    if cleaned.starts_with('{') && cleaned.ends_with('}') {
        return Some(cleaned);
    }
    let start = cleaned.find('{')?;
    let end = cleaned.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(cleaned[start..=end].to_string())
}

fn snippet(text: &str) -> String {
    let cleaned = clean_model_text(text);
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= 400 {
        cleaned
    } else {
        chars[..400].iter().collect::<String>() + "…"
    }
}

fn normalize_severity(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" | "critical" | "blocker" | "error" => "high",
        "low" | "minor" | "nit" | "info" => "low",
        _ => "medium",
    }
}

fn line_number(item: &Value) -> Option<i64> {
    match item.get("line") {
        Some(Value::Number(n)) => n.as_i64().filter(|v| *v > 0),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok().filter(|v| *v > 0),
        _ => None,
    }
}

/// Parses and normalizes the JSON review reply into `{ summary, issues }`.
pub(crate) fn parse_review_reply(text: &str) -> Result<Value, String> {
    let json_text = extract_json_object(text)
        .ok_or_else(|| format!("模型回复不是 JSON 对象：{}", snippet(text)))?;
    let value: Value = serde_json::from_str(&json_text)
        .map_err(|e| format!("解析 AI 审查结果失败: {e}；片段：{}", snippet(&json_text)))?;
    let summary = value
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mut issues = Vec::new();
    if let Some(list) = value.get("issues").and_then(|v| v.as_array()) {
        for item in list.iter().take(MAX_REVIEW_ISSUES) {
            let severity = normalize_severity(
                item.get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            );
            let path = item
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .trim_start_matches("./")
                .to_string();
            let line = line_number(item);
            let title = item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let detail = item
                .get("detail")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() && detail.is_empty() && path.is_empty() {
                continue;
            }
            issues.push(json!({
                "severity": severity,
                "path": path,
                "line": line,
                "title": title,
                "detail": detail,
            }));
        }
    }
    Ok(json!({"summary": summary, "issues": issues}))
}

fn staged_diff(root: &Path) -> Result<String, String> {
    crate::git::git_ok(
        root,
        &[
            "diff",
            "--cached",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
        ],
    )
}

fn unstaged_diff(root: &Path) -> Result<String, String> {
    crate::git::git_ok(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
        ],
    )
}

fn untracked_files(root: &Path) -> Result<Vec<String>, String> {
    let raw = crate::git::git_ok(root, &["ls-files", "--others", "--exclude-standard"])?;
    Ok(raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

fn untracked_diff(root: &Path, rel: &str, max_chars: usize) -> String {
    let Ok(out) = crate::git::git_output(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-index",
            "--",
            "/dev/null",
            rel,
        ],
    ) else {
        return String::new();
    };
    // `--no-index` exits 1 when the inputs differ; 0 means an empty file.
    if out.status.code() != Some(0) && out.status.code() != Some(1) {
        return String::new();
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (cut, _) = crate::git::truncated(&text, max_chars);
    cut
}

fn all_changes_diff(root: &Path) -> Result<String, String> {
    // Tracked changes against HEAD include staged + unstaged; on an unborn
    // branch fall back to separate staged/unstaged diffs.
    let tracked = match crate::git::git_ok(
        root,
        &[
            "diff",
            "HEAD",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
        ],
    ) {
        Ok(text) => text,
        Err(_) => {
            let mut parts: Vec<String> = Vec::new();
            let staged = staged_diff(root)?;
            if !staged.trim().is_empty() {
                parts.push(format!("### staged\n{staged}"));
            }
            let unstaged = unstaged_diff(root)?;
            if !unstaged.trim().is_empty() {
                parts.push(format!("### unstaged\n{unstaged}"));
            }
            parts.join("\n")
        }
    };
    let mut out = tracked;
    for rel in untracked_files(root)?.into_iter().take(MAX_UNTRACKED_FILES) {
        let diff = untracked_diff(root, &rel, MAX_UNTRACKED_FILE_DIFF_CHARS);
        if diff.trim().is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&diff);
    }
    Ok(out)
}

fn review_diff(root: &Path, scope: &str) -> Result<String, String> {
    if scope == "staged" {
        staged_diff(root)
    } else {
        all_changes_diff(root)
    }
}

fn file_diff_text(root: &Path, rel: &str) -> Result<String, String> {
    let mut parts: Vec<String> = Vec::new();
    let staged = crate::git::git_ok(
        root,
        &[
            "diff",
            "--cached",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--",
            rel,
        ],
    )?;
    if !staged.trim().is_empty() {
        parts.push(format!("### staged\n{staged}"));
    }
    let unstaged = crate::git::git_ok(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--",
            rel,
        ],
    )?;
    if !unstaged.trim().is_empty() {
        parts.push(format!("### unstaged\n{unstaged}"));
    }
    if parts.is_empty() {
        let tracked = crate::git::git_output(root, &["ls-files", "--error-unmatch", "--", rel])
            .map(|out| out.status.success())
            .unwrap_or(false);
        if !tracked {
            let diff = untracked_diff(root, rel, MAX_AI_DIFF_CHARS);
            if !diff.trim().is_empty() {
                parts.push(diff);
            }
        }
    }
    Ok(parts.join("\n"))
}

fn commit_diff_text(root: &Path, sha: &str) -> Result<(String, String), String> {
    let meta = crate::git::git_ok(
        root,
        &["show", "-s", "--date=unix", "--format=%h %s%n%b", sha],
    )?;
    let diff = crate::git::git_ok(
        root,
        &[
            "show",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--format=",
            sha,
        ],
    )?;
    Ok((meta.trim().to_string(), diff))
}

fn truncation_note(cut: bool) -> &'static str {
    if cut {
        "\n(diff truncated)"
    } else {
        ""
    }
}

pub(crate) fn commit_message_route(
    root: &Path,
    params: &Value,
    data_dir: &Path,
) -> Result<String, String> {
    crate::git::ensure_repo(root)?;
    let diff = staged_diff(root)?;
    if diff.trim().is_empty() {
        return Err("没有已暂存的更改，请先暂存要提交的文件".into());
    }
    let (diff_text, cut) = crate::git::truncated(&diff, MAX_AI_DIFF_CHARS);
    let recent = crate::git::git_output(root, &["log", "-5", "--format=%s"])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();
    let mut user_prompt = String::new();
    if !recent.is_empty() {
        user_prompt.push_str("Recent commit subjects (for style reference):\n");
        user_prompt.push_str(&recent);
        user_prompt.push_str("\n\n");
    }
    user_prompt.push_str("Staged diff:\n");
    user_prompt.push_str(&diff_text);
    user_prompt.push_str(truncation_note(cut));
    let raw = run_model_once(
        data_dir,
        COMMIT_SYSTEM_PROMPT,
        &user_prompt,
        resolve_git_model(data_dir, params),
        resolve_thinking(data_dir, params),
        60,
    )?;
    let message = clean_commit_message(&raw);
    if message.is_empty() {
        return Err("模型没有返回提交信息".into());
    }
    Ok(json!({"message": message}).to_string())
}

pub(crate) fn review_route(
    root: &Path,
    params: &Value,
    data_dir: &Path,
) -> Result<String, String> {
    crate::git::ensure_repo(root)?;
    let scope = if str_param(params, "scope") == Some("staged") {
        "staged"
    } else {
        "all"
    };
    let diff = review_diff(root, scope)?;
    if diff.trim().is_empty() {
        return Err(if scope == "staged" {
            "没有已暂存的更改可审查".into()
        } else {
            "没有可审查的更改".into()
        });
    }
    let (diff_text, cut) = crate::git::truncated(&diff, MAX_AI_REVIEW_CHARS);
    let user_prompt = format!(
        "Scope: {scope}\n\nDiff:\n{diff_text}{}",
        truncation_note(cut)
    );
    let raw = run_model_once(
        data_dir,
        REVIEW_SYSTEM_PROMPT,
        &user_prompt,
        resolve_git_model(data_dir, params),
        resolve_thinking(data_dir, params),
        120,
    )?;
    let mut result = parse_review_reply(&raw)?;
    if let Some(obj) = result.as_object_mut() {
        obj.insert("truncated".into(), json!(cut));
    }
    Ok(result.to_string())
}

pub(crate) fn explain_route(
    root: &Path,
    params: &Value,
    data_dir: &Path,
) -> Result<String, String> {
    crate::git::ensure_repo(root)?;
    let (target, diff) = if let Some(sha_raw) = str_param(params, "sha") {
        let sha = crate::git::validate_sha(sha_raw)?;
        let (meta, diff) = commit_diff_text(root, &sha)?;
        (format!("Commit {sha}\n{meta}"), diff)
    } else {
        let raw_path = str_param(params, "path").ok_or("missing path or sha")?;
        let rel = crate::git::safe_rel(raw_path)?;
        let diff = file_diff_text(root, &rel)?;
        (format!("File {rel}"), diff)
    };
    if diff.trim().is_empty() {
        return Err("没有可解释的差异".into());
    }
    let (diff_text, cut) = crate::git::truncated(&diff, MAX_AI_DIFF_CHARS);
    let user_prompt = format!("{target}\n\nDiff:\n{diff_text}{}", truncation_note(cut));
    let raw = run_model_once(
        data_dir,
        EXPLAIN_SYSTEM_PROMPT,
        &user_prompt,
        resolve_git_model(data_dir, params),
        resolve_thinking(data_dir, params),
        120,
    )?;
    let explanation = clean_model_text(&raw);
    if explanation.is_empty() {
        return Err("模型没有返回解释".into());
    }
    Ok(json!({"explanation": explanation, "truncated": cut}).to_string())
}

#[cfg(test)]
#[path = "git_ai_tests.rs"]
mod tests;
