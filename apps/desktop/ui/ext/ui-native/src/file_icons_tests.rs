use super::*;

#[test]
fn file_icons_route_loads_builtin_resource_pack() {
    let base = std::env::temp_dir().join(format!("forge-file-icons-builtin-{}", now_ms()));
    std::fs::create_dir_all(&base).unwrap();
    let pack: Value = serde_json::from_str(&route(&base).unwrap()).unwrap();
    assert_eq!(pack["folders"]["open"], "folder-open");
    assert_eq!(pack["folders"]["closed"], "folder");
    assert_eq!(pack["default"]["icon"], "file");
    let groups = pack["groups"].as_array().unwrap();
    assert!(groups.iter().any(|g| g["id"] == "code" && g["icon"] == "file-code"));
    let icons = pack["icons"].as_object().unwrap();
    for name in ["file", "file-code", "file-text", "file-json", "file-terminal", "file-image", "folder", "folder-open"] {
        let markup = icons.get(name).and_then(|v| v.as_str()).unwrap_or("");
        assert!(markup.contains("<svg"), "missing svg markup for {name}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn file_icons_route_prefers_data_dir_override_and_rejects_unsafe_names() {
    let base = std::env::temp_dir().join(format!("forge-file-icons-override-{}", now_ms()));
    let data_dir = base.join("data");
    std::fs::create_dir_all(data_dir.join("file-icons")).unwrap();
    std::fs::write(
        data_dir.join("file-icons/custom.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M1 1h2"/></svg>"#,
    )
    .unwrap();
    std::fs::write(
        data_dir.join("file-icons.json"),
        json!({
            "folders": { "open": "custom", "closed": "custom" },
            "default": { "icon": "file", "color": "faint" },
            "groups": [{ "id": "custom", "icon": "custom", "color": "accent", "extensions": ["x"] }],
            "filenames": { "NOPE": { "icon": "../secret" } }
        })
        .to_string(),
    )
    .unwrap();
    let pack: Value = serde_json::from_str(&route(&data_dir).unwrap()).unwrap();
    let icons = pack["icons"].as_object().unwrap();
    assert!(icons["custom"].as_str().unwrap().contains("M1 1h2"));
    assert!(icons["file"].as_str().unwrap().contains("<svg"));
    assert!(!icons.contains_key("../secret"));
    assert_eq!(icons.len(), 2);
    let _ = std::fs::remove_dir_all(&base);
}
