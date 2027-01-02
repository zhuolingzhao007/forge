use crate::now_ms;
use super::*;

#[test]
fn mentions_route_and_items_resolve_files_symbols_and_repository_map() {
    let base = std::env::temp_dir().join(format!("forge-mentions-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn greet(name: &str) -> String {\n    format!(\"hi {name}\")\n}\n",
    )
    .unwrap();
    std::fs::write(root.join("README.md"), "# Demo\n").unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    forge.projects.open_project(&root).unwrap();
    let ws = root.to_str().unwrap();

    let files: Value = serde_json::from_str(
        &mentions_route(&data_dir, &json!({"workspace": ws, "query": "lib"})).unwrap(),
    )
    .unwrap();
    assert!(files["files"].as_array().unwrap().iter().any(|f| f["path"] == "src/lib.rs"));
    let symbols: Value = serde_json::from_str(
        &mentions_route(&data_dir, &json!({"workspace": ws, "query": "greet"})).unwrap(),
    )
    .unwrap();
    assert!(symbols["symbols"].as_array().unwrap().iter().any(|s| s["name"] == "greet"));
    assert!(mentions_route(&data_dir, &json!({"workspace": "/tmp/not-open", "query": "x"})).is_err());

    let graph = forge_codegraph::LocalCodeGraphProvider::new();
    let file_ctx = mention_items(&graph, &root, "please update @src/lib.rs", 88).expect("file mention");
    assert!(file_ctx.content.contains("Referenced file @src/lib.rs"));
    assert!(file_ctx.content.contains("format!(\"hi {name}\")"));
    let sym_ctx = mention_items(&graph, &root, "explain @greet behavior", 88).expect("symbol mention");
    assert!(sym_ctx.content.contains("Referenced symbol @greet"));
    assert!(sym_ctx.content.contains("src/lib.rs"));
    let missing = mention_items(&graph, &root, "look at @missing_thing", 88).expect("unresolved mention");
    assert!(missing.content.contains("not found"));
    assert!(mention_items(&graph, &root, "no mentions here", 88).is_none());

    std::fs::write(root.join("src/other file.rs"), "pub fn greet() { distinct(); }").unwrap();
    let file = mention_items(&graph, &root, "@src/other%20file.rs", 88).unwrap();
    assert!(file.content.contains("distinct()"));
    let exact = mention_items(&graph, &root, "@src/other%20file.rs:1#greet", 88).unwrap();
    assert!(exact.content.contains("distinct()"));
    assert!(!exact.content.contains("hi {name}"));
    let moved = mention_items(&graph, &root, "@src/other%20file.rs:3#greet", 88).unwrap();
    assert!(moved.content.contains("location changed"));
    let map = repository_map(&root).expect("repo map");
    assert!(map.contains("src/"));
    assert!(map.contains("README.md"));
    assert_eq!(repo_map_item(&root, 80).unwrap().id, "repository-map");
    let _ = std::fs::remove_dir_all(&base);
}
