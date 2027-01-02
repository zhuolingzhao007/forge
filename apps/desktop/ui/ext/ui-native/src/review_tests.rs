use crate::now_ms;
use crate::host_runtime::forge_for;
use forge_domain::{ExecutionStrategy, RiskLevel};
use std::path::PathBuf;
use super::*;

fn call(route: &str, params: &Value, data_dir: &Path) -> Result<Value, String> {
    let raw = match route {
        "/run/hunks" => hunks_route(data_dir, params),
        "/run/revert-hunk" => revert_hunk_route(data_dir, params),
        other => return Err(format!("unexpected route {other}")),
    }?;
    Ok(serde_json::from_str(&raw).unwrap())
}

fn setup_project(tag: &str) -> (PathBuf, PathBuf, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!("forge-review-{tag}-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    (base, root, data_dir)
}

#[test]
fn hunks_route_reverts_single_hunk_and_preserves_other_hunks() {
    let (base, root, data_dir) = setup_project("hunks");
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(&project.id, "edit file", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    let original: String = (1..=15).map(|n| format!("line{n}\n")).collect();
    let mut changed_lines: Vec<String> = (1..=15).map(|n| format!("line{n}\n")).collect();
    changed_lines[1] = "LINE2\n".into();
    changed_lines[13] = "LINE14\n".into();
    let changed: String = changed_lines.concat();
    std::fs::write(root.join("a.txt"), &changed).unwrap();
    let run_dir = data_dir.join("checkpoints").join(run.id.as_str());
    std::fs::create_dir_all(run_dir.join("files")).unwrap();
    std::fs::write(run_dir.join("files/a.txt"), &original).unwrap();
    std::fs::write(
        run_dir.join("manifest.json"),
        json!([{"path": "a.txt", "existed": true}]).to_string(),
    )
    .unwrap();

    let params = json!({"runId": run.id.as_str(), "path": "a.txt"});
    let listed = call("/run/hunks", &params, &data_dir).unwrap();
    let hunks = listed["hunks"].as_array().unwrap();
    assert_eq!(hunks.len(), 2);
    assert!(hunks[0]["text"].as_str().unwrap().contains("+LINE2"));
    assert!(hunks[0]["text"].as_str().unwrap().contains("-line2"));
    assert!(hunks[1]["text"].as_str().unwrap().contains("+LINE14"));

    let reverted = call(
        "/run/revert-hunk",
        &json!({"runId": run.id.as_str(), "path": "a.txt", "hunkIndex": 0}),
        &data_dir,
    )
    .unwrap();
    assert_eq!(reverted["clearsFile"], false);
    assert_eq!(reverted["remainingHunks"], 1);
    let after = std::fs::read_to_string(root.join("a.txt")).unwrap();
    assert!(after.contains("line2\n"));
    assert!(!after.contains("LINE2"));
    assert!(after.contains("LINE14\n"));
    assert!(run_dir.join("manifest.json").exists());

    let listed = call("/run/hunks", &params, &data_dir).unwrap();
    let hunks = listed["hunks"].as_array().unwrap();
    assert_eq!(hunks.len(), 1);
    assert!(hunks[0]["text"].as_str().unwrap().contains("+LINE14"));
    assert!(!hunks[0]["text"].as_str().unwrap().contains("LINE2"));

    assert!(call(
        "/run/revert-hunk",
        &json!({"runId": run.id.as_str(), "path": "a.txt", "hunkIndex": 9}),
        &data_dir
    )
    .is_err());
    assert!(call(
        "/run/hunks",
        &json!({"runId": run.id.as_str(), "path": "../escape"}),
        &data_dir
    )
    .is_err());
    assert!(call(
        "/run/hunks",
        &json!({"runId": run.id.as_str(), "path": "missing.txt"}),
        &data_dir
    )
    .is_err());

    let reverted = call(
        "/run/revert-hunk",
        &json!({"runId": run.id.as_str(), "path": "a.txt", "hunkIndex": 0}),
        &data_dir,
    )
    .unwrap();
    assert_eq!(reverted["clearsFile"], true);
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), original);
    assert!(!run_dir.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn reject_all_hunks_of_new_file_removes_it() {
    let (base, root, data_dir) = setup_project("newfile");
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(&project.id, "create file", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    std::fs::write(root.join("new.txt"), "fresh\ntext\n").unwrap();
    let run_dir = data_dir.join("checkpoints").join(run.id.as_str());
    std::fs::create_dir_all(run_dir.join("files")).unwrap();
    std::fs::write(
        run_dir.join("manifest.json"),
        json!([{"path": "new.txt", "existed": false}]).to_string(),
    )
    .unwrap();
    let params = json!({"runId": run.id.as_str(), "path": "new.txt"});
    let listed = call("/run/hunks", &params, &data_dir).unwrap();
    assert_eq!(listed["existed"], false);
    assert_eq!(listed["hunks"].as_array().unwrap().len(), 1);
    let reverted = call(
        "/run/revert-hunk",
        &json!({"runId": run.id.as_str(), "path": "new.txt", "hunkIndex": 0}),
        &data_dir,
    )
    .unwrap();
    assert_eq!(reverted["clearsFile"], true);
    assert!(!root.join("new.txt").exists());
    assert!(!run_dir.exists());
    let _ = std::fs::remove_dir_all(&base);
}
