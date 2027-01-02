use crate::now_ms;
use super::*;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn clean_commit_message_strips_fences_and_quotes() {
    assert_eq!(
        clean_commit_message("```\nfeat: add git panel\n```"),
        "feat: add git panel"
    );
    assert_eq!(
        clean_commit_message("```text\nfix: handle empty diff\n\nbody line\n```"),
        "fix: handle empty diff\n\nbody line"
    );
    assert_eq!(
        clean_commit_message("\"fix: quoted message\""),
        "fix: quoted message"
    );
    assert_eq!(
        clean_commit_message("  `chore: backticks`  "),
        "chore: backticks"
    );
    assert_eq!(clean_commit_message("   "), "");
}

#[test]
fn parse_review_reply_normalizes_structure_and_severity() {
    let reply = r#"```json
{
  "summary": "整体改动合理，但有一处边界问题。",
  "issues": [
    {"severity": "HIGH", "path": "./src/a.ts", "line": 12, "title": "空指针风险", "detail": "未判空"},
    {"severity": "weird", "path": "src/b.ts", "line": "7", "title": "命名不清", "detail": "建议重命名"},
    {"severity": "nit", "path": "", "line": 0, "title": "", "detail": ""}
  ]
}
```"#;
    let parsed = parse_review_reply(reply).unwrap();
    assert_eq!(parsed["summary"], "整体改动合理，但有一处边界问题。");
    let issues = parsed["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0]["severity"], "high");
    assert_eq!(issues[0]["path"], "src/a.ts");
    assert_eq!(issues[0]["line"], 12);
    assert_eq!(issues[0]["title"], "空指针风险");
    assert_eq!(issues[1]["severity"], "medium");
    assert_eq!(issues[1]["line"], 7);
}

#[test]
fn parse_review_reply_extracts_json_from_prose_and_rejects_garbage() {
    let prose = "Here is the review:\n{\"summary\":\"ok\",\"issues\":[]}\nThanks.";
    let parsed = parse_review_reply(prose).unwrap();
    assert_eq!(parsed["summary"], "ok");
    assert_eq!(parsed["issues"].as_array().unwrap().len(), 0);

    let err = parse_review_reply("no json here").unwrap_err();
    assert!(err.contains("JSON"));
}

#[test]
fn review_and_explain_diff_collectors_read_working_tree() {
    let base = std::env::temp_dir().join(format!("forge-git-ai-{}", now_ms()));
    let root = base.join("project");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "ui-test@example.com"]);
    git(&root, &["config", "user.name", "UI Test"]);
    std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-q", "-m", "initial commit"]);

    // Staged change only.
    std::fs::write(root.join("a.txt"), "one\nTWO\n").unwrap();
    git(&root, &["add", "a.txt"]);
    let staged = review_diff(&root, "staged").unwrap();
    assert!(staged.contains("+TWO"));
    assert!(!staged.contains("scratch"));

    // Unstaged tracked + untracked file are only in the "all" scope.
    std::fs::write(root.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    std::fs::write(root.join("scratch.txt"), "fresh\n").unwrap();
    let all = review_diff(&root, "all").unwrap();
    assert!(all.contains("+TWO"));
    assert!(all.contains("+three"));
    assert!(all.contains("+fresh"));
    let staged_only = review_diff(&root, "staged").unwrap();
    assert!(!staged_only.contains("+fresh"));

    let file_text = file_diff_text(&root, "a.txt").unwrap();
    assert!(file_text.contains("### staged"));
    assert!(file_text.contains("### unstaged"));
    assert!(file_text.contains("+three"));
    let untracked_text = file_diff_text(&root, "scratch.txt").unwrap();
    assert!(untracked_text.contains("+fresh"));

    let sha = git(&root, &["rev-parse", "HEAD"]).trim().to_string();
    let (meta, diff) = commit_diff_text(&root, &sha).unwrap();
    assert!(meta.contains("initial commit"));
    assert!(diff.contains("+two"));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn review_handles_unborn_branch_without_head() {
    let base = std::env::temp_dir().join(format!("forge-git-ai-unborn-{}", now_ms()));
    let root = base.join("project");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "ui-test@example.com"]);
    git(&root, &["config", "user.name", "UI Test"]);
    std::fs::write(root.join("first.txt"), "hello\n").unwrap();
    git(&root, &["add", "first.txt"]);
    let diff = review_diff(&root, "all").unwrap();
    assert!(diff.contains("+hello"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn resolve_git_model_prefers_params_then_settings() {
    let base = std::env::temp_dir().join(format!("forge-git-ai-model-{}", now_ms()));
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(
        base.join("ui-settings.json"),
        r#"{"model":"magpie::flash","thinkingLevel":"high"}"#,
    )
    .unwrap();
    assert_eq!(
        resolve_git_model(&base, &json!({})),
        Some(("magpie".into(), "flash".into()))
    );
    assert_eq!(
        resolve_git_model(&base, &json!({"model": "other::big"})),
        Some(("other".into(), "big".into()))
    );
    assert_eq!(resolve_thinking(&base, &json!({})), "high");
    assert_eq!(
        resolve_thinking(&base, &json!({"thinkingLevel": "low"})),
        "low"
    );
    assert_eq!(
        resolve_thinking(&base, &json!({"thinkingLevel": "bogus"})),
        "high"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn ai_routes_validate_inputs_before_calling_the_model() {
    let base = std::env::temp_dir().join(format!("forge-git-ai-routes-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let ws = root.to_str().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "ui-test@example.com"]);
    git(&root, &["config", "user.name", "UI Test"]);
    let forge = crate::forge_for(&data_dir).unwrap();
    forge.projects.open_project(&root).unwrap();

    // Nothing staged / no changes: routes fail before any model call.
    let err = crate::git::handle(
        "/git/ai/commit-message",
        &json!({"workspace": ws}),
        &data_dir,
    )
    .unwrap_err();
    assert!(err.contains("没有已暂存的更改"));
    let err =
        crate::git::handle("/git/ai/review", &json!({"workspace": ws}), &data_dir).unwrap_err();
    assert!(err.contains("没有可审查的更改"));
    let err = crate::git::handle(
        "/git/ai/review",
        &json!({"workspace": ws, "scope": "staged"}),
        &data_dir,
    )
    .unwrap_err();
    assert!(err.contains("没有已暂存的更改可审查"));
    let err =
        crate::git::handle("/git/ai/explain", &json!({"workspace": ws}), &data_dir).unwrap_err();
    assert!(err.contains("missing path or sha"));
    let err = crate::git::handle(
        "/git/ai/explain",
        &json!({"workspace": ws, "path": "../escape"}),
        &data_dir,
    )
    .unwrap_err();
    assert!(err.contains("invalid path"));
    let err = crate::git::handle(
        "/git/ai/explain",
        &json!({"workspace": ws, "sha": "zzzz"}),
        &data_dir,
    )
    .unwrap_err();
    assert!(err.contains("invalid commit sha"));

    // Existing tracked file with no changes: explain reports no diff.
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-q", "-m", "init"]);
    let err = crate::git::handle(
        "/git/ai/explain",
        &json!({"workspace": ws, "path": "a.txt"}),
        &data_dir,
    )
    .unwrap_err();
    assert!(err.contains("没有可解释的差异"));

    let _ = std::fs::remove_dir_all(&base);
}
