use super::*;
use serde_json::json;

fn unique_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("forge-desktop-ui-{tag}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

fn file_entry(path: &str, bundle_path: &Path) -> Value {
    let bytes = std::fs::read(bundle_path).unwrap();
    json!({
        "path": path,
        "blake3": blake3::hash(&bytes).to_hex().to_string(),
        "bytes": bytes.len(),
        "bundle_path": bundle_path.to_string_lossy(),
    })
}

#[test]
fn apply_and_rollback_desktop_ui_files() {
    let base = unique_dir("apply");
    let data_dir = base.join("data");
    let repo_root = base.join("repo");
    let app_dir = repo_root.join("apps/desktop/ui");
    write_file(&app_dir.join("src/foo.tsx"), "export const foo = 'old';\n");
    write_file(&app_dir.join("src/keep.tsx"), "export const keep = true;\n");

    let bundle_dir = desktop_ui_bundle_dir(&data_dir, "bundle-1").join("files");
    let foo_new = bundle_dir.join("apps/desktop/ui/src/foo.tsx");
    write_file(&foo_new, "export const foo = 'new';\n");
    let added_new = bundle_dir.join("apps/desktop/ui/src/added.tsx");
    write_file(&added_new, "export const added = 1;\n");

    let manifest = json!({
        "desktop_ui": {
            "files": [
                file_entry("apps/desktop/ui/src/foo.tsx", &foo_new),
                file_entry("apps/desktop/ui/src/added.tsx", &added_new),
            ]
        }
    });

    let applied = apply_bundle_desktop_ui_in(&data_dir, "bundle-1", 3, &manifest, Some(&repo_root))
        .unwrap()
        .expect("marker");
    assert_eq!(applied["bundleId"], "bundle-1");
    assert_eq!(applied["revision"], 3);
    assert_eq!(applied["files"].as_array().unwrap().len(), 2);

    assert_eq!(
        std::fs::read_to_string(app_dir.join("src/foo.tsx")).unwrap(),
        "export const foo = 'new';\n"
    );
    assert!(app_dir.join("src/added.tsx").is_file());
    assert_eq!(
        std::fs::read_to_string(app_dir.join("src/keep.tsx")).unwrap(),
        "export const keep = true;\n"
    );
    // Backup holds the previous content.
    let backup_foo = data_dir.join("evolution-ui-backups/bundle-1/files/src/foo.tsx");
    assert_eq!(
        std::fs::read_to_string(&backup_foo).unwrap(),
        "export const foo = 'old';\n"
    );
    assert!(desktop_ui_active_marker(&data_dir).is_some());

    // Another bundle's rollback must not touch this marker.
    assert!(rollback_bundle_desktop_ui(&data_dir, Some("other-bundle"))
        .unwrap()
        .is_none());
    assert!(desktop_ui_active_marker(&data_dir).is_some());

    let rolled = rollback_bundle_desktop_ui(&data_dir, Some("bundle-1"))
        .unwrap()
        .expect("rollback summary");
    assert_eq!(rolled["restored"].as_array().unwrap().len(), 1);
    assert_eq!(rolled["removed"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(app_dir.join("src/foo.tsx")).unwrap(),
        "export const foo = 'old';\n"
    );
    assert!(!app_dir.join("src/added.tsx").exists());
    assert!(desktop_ui_active_marker(&data_dir).is_none());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn apply_without_ui_files_is_noop_and_rejects_bad_paths_or_hashes() {
    let base = unique_dir("reject");
    let data_dir = base.join("data");
    let repo_root = base.join("repo");
    let app_dir = repo_root.join("apps/desktop/ui");
    write_file(&app_dir.join("src/foo.tsx"), "old\n");
    let bundle_dir = desktop_ui_bundle_dir(&data_dir, "bundle-2").join("files");
    let foo_new = bundle_dir.join("apps/desktop/ui/src/foo.tsx");
    write_file(&foo_new, "new\n");

    // No desktop_ui section → no-op.
    assert!(
        apply_bundle_desktop_ui_in(&data_dir, "bundle-2", 1, &json!({}), Some(&repo_root))
            .unwrap()
            .is_none()
    );

    // Path outside apps/desktop/ui/ is refused.
    let outside = json!({
        "desktop_ui": { "files": [{
            "path": "crates/forge-application/src/lib.rs",
            "blake3": "",
            "bundle_path": foo_new.to_string_lossy(),
        }]}
    });
    assert!(
        apply_bundle_desktop_ui_in(&data_dir, "bundle-2", 1, &outside, Some(&repo_root)).is_err()
    );

    // Traversal is refused by path validation.
    let traversal = json!({
        "desktop_ui": { "files": [{
            "path": "apps/desktop/ui/src/../../../../etc/passwd",
            "blake3": "",
            "bundle_path": foo_new.to_string_lossy(),
        }]}
    });
    assert!(
        apply_bundle_desktop_ui_in(&data_dir, "bundle-2", 1, &traversal, Some(&repo_root)).is_err()
    );

    // Hash mismatch is refused.
    let mismatch = json!({
        "desktop_ui": { "files": [{
            "path": "apps/desktop/ui/src/foo.tsx",
            "blake3": "deadbeef",
            "bundle_path": foo_new.to_string_lossy(),
        }]}
    });
    assert!(
        apply_bundle_desktop_ui_in(&data_dir, "bundle-2", 1, &mismatch, Some(&repo_root)).is_err()
    );
    // Live file untouched after all refused applies.
    assert_eq!(
        std::fs::read_to_string(app_dir.join("src/foo.tsx")).unwrap(),
        "old\n"
    );
    let _ = std::fs::remove_dir_all(base);
}
