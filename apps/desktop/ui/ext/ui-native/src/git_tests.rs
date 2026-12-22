use super::*;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn call(route: &str, params: &Value, data_dir: &Path) -> Value {
    serde_json::from_str(&handle(route, params, data_dir).unwrap()).unwrap()
}

fn find_file<'a>(status: &'a Value, path: &str) -> &'a Value {
    let files = status["files"].as_array().unwrap();
    files.iter().find(|f| f["path"] == path).unwrap_or_else(|| panic!("missing file {path} in {status}"))
}

#[test]
fn git_routes_report_status_diff_stage_unstage_and_commit() {
    let base = std::env::temp_dir().join(format!("forge-git-routes-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let ws = root.to_str().unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "ui-test@example.com"]);
    git(&root, &["config", "user.name", "UI Test"]);
    std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-q", "-m", "initial"]);
    let branch = git(&root, &["symbolic-ref", "--short", "HEAD"]).trim().to_string();

    let forge = forge_for(&data_dir).unwrap();
    forge.projects.open_project(&root).unwrap();

    std::fs::write(root.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    std::fs::write(root.join("new.txt"), "fresh\n").unwrap();

    let status = call("/git/status", &json!({"workspace": ws}), &data_dir);
    assert_eq!(status["branch"], branch);
    assert_eq!(status["truncated"], false);
    let a = find_file(&status, "a.txt");
    assert_eq!(a["staged"], false);
    assert_eq!(a["unstaged"], true);
    assert_eq!(a["untracked"], false);
    let new = find_file(&status, "new.txt");
    assert_eq!(new["untracked"], true);
    assert_eq!(new["unstaged"], true);

    let diff_a = call("/git/diff", &json!({"workspace": ws, "path": "a.txt"}), &data_dir);
    assert_eq!(diff_a["untracked"], false);
    assert_eq!(diff_a["staged"], "");
    assert!(diff_a["unstaged"].as_str().unwrap().contains("+TWO"));
    let diff_new = call("/git/diff", &json!({"workspace": ws, "path": "new.txt"}), &data_dir);
    assert_eq!(diff_new["untracked"], true);
    assert!(diff_new["unstaged"].as_str().unwrap().contains("+fresh"));

    call(
        "/git/stage",
        &json!({"workspace": ws, "paths": ["a.txt", "new.txt"], "stage": true}),
        &data_dir,
    );
    let staged_status = call("/git/status", &json!({"workspace": ws}), &data_dir);
    assert_eq!(find_file(&staged_status, "a.txt")["staged"], true);
    assert_eq!(find_file(&staged_status, "new.txt")["staged"], true);
    let staged_diff = call("/git/diff", &json!({"workspace": ws, "path": "a.txt"}), &data_dir);
    assert!(staged_diff["staged"].as_str().unwrap().contains("+TWO"));
    assert_eq!(staged_diff["unstaged"], "");

    call(
        "/git/stage",
        &json!({"workspace": ws, "path": "new.txt", "stage": false}),
        &data_dir,
    );
    let unstaged_status = call("/git/status", &json!({"workspace": ws}), &data_dir);
    assert_eq!(find_file(&unstaged_status, "new.txt")["untracked"], true);
    assert_eq!(find_file(&unstaged_status, "a.txt")["staged"], true);

    for bad in [
        json!({"workspace": ws, "path": "../escape", "stage": true}),
        json!({"workspace": ws, "paths": [], "stage": true}),
        json!({"workspace": ws, "paths": "a.txt", "stage": true}),
    ] {
        assert!(handle("/git/stage", &bad, &data_dir).is_err());
    }
    assert!(handle("/git/commit", &json!({"workspace": ws, "message": "  "}), &data_dir).is_err());

    let committed = call("/git/commit", &json!({"workspace": ws, "message": "update a.txt"}), &data_dir);
    assert_eq!(committed["ok"], true);
    let after = call("/git/status", &json!({"workspace": ws}), &data_dir);
    assert!(after["files"].as_array().unwrap().iter().all(|f| f["path"] != "a.txt"));
    assert_eq!(find_file(&after, "new.txt")["untracked"], true);
    assert!(handle("/git/commit", &json!({"workspace": ws, "message": "again"}), &data_dir).is_err());

    let outside = base.join("not-git");
    std::fs::create_dir_all(&outside).unwrap();
    let outside = std::fs::canonicalize(&outside).unwrap();
    forge.projects.open_project(&outside).unwrap();
    let err = handle("/git/status", &json!({"workspace": outside.to_str().unwrap()}), &data_dir).unwrap_err();
    assert!(err.contains("不是 Git 仓库"));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn parse_status_reads_rename_and_ahead_behind_headers() {
    let raw = "## feat/x...origin/feat/x [ahead 2, behind 1]\0R  new.txt\0old.txt\0?? n.txt\0";
    let (branch, upstream, ahead, behind, files, truncated) = parse_status(raw);
    assert_eq!(branch, "feat/x");
    assert_eq!(upstream, "origin/feat/x");
    assert_eq!(ahead, 2);
    assert_eq!(behind, 1);
    assert!(!truncated);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["path"], "new.txt");
    assert_eq!(files[0]["oldPath"], "old.txt");
    assert_eq!(files[0]["staged"], true);
    assert_eq!(files[1]["path"], "n.txt");
    assert_eq!(files[1]["untracked"], true);
    let (branch, _, _, _, _, _) = parse_status("## No commits yet on main\0");
    assert_eq!(branch, "main");
    let (branch, _, _, _, _, _) = parse_status("## HEAD (no branch)\0");
    assert_eq!(branch, "HEAD");
}
