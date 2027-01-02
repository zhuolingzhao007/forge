use crate::now_ms;
use serde_json::json;
use super::*;

#[test]
fn file_icons_route_loads_material_icon_pack() {
    let base = std::env::temp_dir().join(format!("forge-file-icons-builtin-{}", now_ms()));
    std::fs::create_dir_all(&base).unwrap();
    let pack: Value = serde_json::from_str(&route(&base).unwrap()).unwrap();
    assert_eq!(pack["pack"], "material-icon-theme@5.41.0");
    assert_eq!(pack["defaults"]["file"], "file");
    assert_eq!(pack["defaults"]["folder"], "folder");
    assert_eq!(pack["defaults"]["folderExpanded"], "folder-open");
    assert_eq!(pack["fileExtensions"]["ts"], "typescript");
    assert_eq!(pack["fileExtensions"]["tsx"], "react_ts");
    assert_eq!(pack["fileNames"]["package.json"], "nodejs");
    assert_eq!(pack["folderNames"]["src"], "folder-src");
    assert_eq!(pack["folderNamesExpanded"]["src"], "folder-src-open");
    let icons = pack["icons"].as_object().unwrap();
    for (id, svg) in icons {
        assert!(
            svg.as_str().is_some_and(|s| s.contains("<svg")),
            "missing svg markup for {id}"
        );
    }
    for map in ["fileNames", "fileExtensions", "folderNames", "folderNamesExpanded"] {
        for (key, id) in pack[map].as_object().unwrap() {
            let id = id.as_str().unwrap();
            assert!(icons.contains_key(id), "{map}[{key}] references missing icon {id}");
        }
    }
    assert!(icons.len() > 500, "icons={}", icons.len());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn file_icons_route_prefers_data_dir_override_and_validates_json() {
    let base = std::env::temp_dir().join(format!("forge-file-icons-override-{}", now_ms()));
    let data_dir = base.join("data");
    std::fs::create_dir_all(data_dir.join("file-icons")).unwrap();
    let override_path = data_dir.join("file-icons/material.json");

    std::fs::write(&override_path, "{not json").unwrap();
    assert!(route(&data_dir).is_err(), "malformed override must be rejected");

    std::fs::write(&override_path, "[1, 2]").unwrap();
    assert!(route(&data_dir).is_err(), "non-object override must be rejected");

    std::fs::write(
        &override_path,
        json!({
            "defaults": { "file": "custom", "folder": "folder", "folderExpanded": "folder-open" },
            "fileNames": { "Special.xyz": "custom" },
            "fileExtensions": {},
            "folderNames": {},
            "folderNamesExpanded": {},
            "icons": { "custom": "<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M1 1h2\"/></svg>" }
        })
        .to_string(),
    )
    .unwrap();
    let pack: Value = serde_json::from_str(&route(&data_dir).unwrap()).unwrap();
    assert_eq!(pack["defaults"]["file"], "custom");
    assert_eq!(pack["fileNames"]["Special.xyz"], "custom");
    assert!(pack["icons"]["custom"].as_str().unwrap().contains("M1 1h2"));
    let _ = std::fs::remove_dir_all(&base);
}
