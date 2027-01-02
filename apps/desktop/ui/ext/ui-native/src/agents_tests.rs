use crate::now_ms;
use serde_json::Value;
use super::*;

#[test]
fn agents_route_lists_builtin_presets_with_revision_details() {
    let base = std::env::temp_dir().join(format!("forge-agents-{}", now_ms()));
    let data_dir = base.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let raw = list_route(&data_dir).unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    let agents = value["agents"].as_array().unwrap();
    assert!(agents.len() >= 6);
    let general = agents.iter().find(|a| a["id"] == "builtin:general").unwrap();
    assert_eq!(general["alias"], "general");
    assert_eq!(general["builtin"], true);
    assert!(!general["name"].as_str().unwrap().is_empty());
    let implementer = agents.iter().find(|a| a["id"] == "builtin:implementer").unwrap();
    assert!(!implementer["skills"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&base);
}
