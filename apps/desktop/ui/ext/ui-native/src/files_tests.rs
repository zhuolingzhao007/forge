use super::*;
use crate::files::{content_route, tree_route};

fn temp_project(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("forge-files-{tag}-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(root.join("README.md"), "# demo\n").unwrap();
    std::fs::write(root.join("node_modules/x/index.js"), "x").unwrap();
    let forge = forge_for(&data_dir).unwrap();
    forge.projects.open_project(&root).unwrap();
    (root, data_dir)
}

#[test]
fn tree_route_lists_project_files_and_rejects_unknown_workspace() {
    let (root, data_dir) = temp_project("tree");
    let out: Value = serde_json::from_str(
        &tree_route(&data_dir, &json!({"workspace": root.to_string_lossy()})).unwrap(),
    )
    .unwrap();
    let files: Vec<String> = out["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(files, vec!["README.md", "src/main.rs"]);
    assert_eq!(out["truncated"], false);

    let err = tree_route(&data_dir, &json!({"workspace": "/tmp"}));
    assert!(err.is_err());
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}

#[test]
fn content_route_reads_file_and_blocks_escape() {
    let (root, data_dir) = temp_project("content");
    let out: Value = serde_json::from_str(
        &content_route(&data_dir, &json!({"workspace": root.to_string_lossy(), "path": "src/main.rs"})).unwrap(),
    )
    .unwrap();
    assert_eq!(out["content"], "fn main() {}\n");
    assert_eq!(out["binary"], false);
    assert_eq!(out["truncated"], false);

    for bad in ["../outside.txt", "/etc/passwd", ""] {
        let err = content_route(&data_dir, &json!({"workspace": root.to_string_lossy(), "path": bad}));
        assert!(err.is_err(), "path {bad:?} must be rejected");
    }
    let missing = content_route(&data_dir, &json!({"workspace": root.to_string_lossy(), "path": "nope.txt"}));
    assert!(missing.is_err());
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}
