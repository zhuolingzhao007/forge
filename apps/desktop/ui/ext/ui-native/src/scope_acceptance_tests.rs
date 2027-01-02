//! Scope narrowing acceptance tests (SC-05): settings persistence, validation
//! and the `/settings` + `/bootstrap` routes.
//!
//! These tests only touch APIs that already exist on `feat/scope-narrowing`
//! (`load_ui_settings`, `save_ui_settings`, `settings_json`, `dispatch`,
//! `ui-settings.json`) so they compile before the Rust `scope` field lands and
//! fail RED until it does.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

use crate::ui_settings::{load_ui_settings, save_ui_settings, settings_json, settings_path};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "forge-scope-{tag}-{}-{}-{n}",
        std::process::id(),
        crate::now_ms()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_settings_file(data_dir: &Path, value: Value) {
    fs::create_dir_all(data_dir).unwrap();
    fs::write(settings_path(data_dir), value.to_string()).unwrap();
}

fn read_settings_file(data_dir: &Path) -> Value {
    let text = fs::read_to_string(settings_path(data_dir)).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn call_ok(data: &Path, route: &str, params: Value) -> Value {
    match crate::dispatch(route, params, data.to_path_buf()) {
        Ok(s) => serde_json::from_str(&s)
            .unwrap_or_else(|e| panic!("{route} returned non-JSON ok payload ({e}): {s}")),
        Err(e) => panic!("{route} expected Ok, got Err: {e}"),
    }
}

fn call_err(data: &Path, route: &str, params: Value) -> String {
    match crate::dispatch(route, params, data.to_path_buf()) {
        Ok(s) => panic!("{route} expected Err, got Ok({s})"),
        Err(e) => e,
    }
}

#[test]
fn sc_05_default_scope_is_minimal() {
    let json = settings_json(&Default::default(), false);
    assert_eq!(json["scope"], json!("minimal"), "{json}");
}

#[test]
fn sc_05_scope_load_save_roundtrip() {
    let base = temp_dir("roundtrip");
    let data_dir = base.join("data");
    let copied_dir = base.join("copied");

    // Loading raw team/full scope and projecting through settings_json.
    write_settings_file(&data_dir, json!({"scope": "team"}));
    let loaded = load_ui_settings(&data_dir);
    assert_eq!(settings_json(&loaded, false)["scope"], json!("team"));

    write_settings_file(&data_dir, json!({"scope": "full"}));
    let loaded = load_ui_settings(&data_dir);
    assert_eq!(settings_json(&loaded, false)["scope"], json!("full"));

    // Saving loaded settings preserves the valid scope in ui-settings.json.
    save_ui_settings(&copied_dir, &loaded).unwrap();
    let raw = read_settings_file(&copied_dir);
    assert_eq!(raw["scope"], json!("full"), "{raw}");

    write_settings_file(&data_dir, json!({"scope": "team"}));
    let loaded = load_ui_settings(&data_dir);
    save_ui_settings(&copied_dir, &loaded).unwrap();
    let raw = read_settings_file(&copied_dir);
    assert_eq!(raw["scope"], json!("team"), "{raw}");

    let _ = fs::remove_dir_all(base);
}

#[test]
fn sc_05_invalid_scope_dropped_on_load_and_settings_json_falls_back() {
    let base = temp_dir("invalid");
    let data_dir = base.join("data");
    let copied_dir = base.join("copied");

    for (index, bad) in [
        json!({"scope": "bogus"}),
        json!({"scope": 42}),
        json!({"scope": ""}),
        json!({"scope": null}),
    ]
    .into_iter()
    .enumerate()
    {
        write_settings_file(&data_dir, bad.clone());
        let loaded = load_ui_settings(&data_dir);
        assert_eq!(
            settings_json(&loaded, false)["scope"],
            json!("minimal"),
            "invalid persisted scope must fall back to minimal"
        );

        // A dropped scope must not be re-emitted when saving loaded settings.
        let copied_dir = copied_dir.join(format!("case-{index}"));
        save_ui_settings(&copied_dir, &loaded).unwrap();
        let raw = read_settings_file(&copied_dir);
        assert!(raw.get("scope").is_none(), "dropped scope must stay absent: {raw}");
    }

    let _ = fs::remove_dir_all(base);
}

#[test]
fn sc_05_settings_route_persists_scope_and_bootstrap_reflects() {
    let base = temp_dir("routes");
    let data_dir = base.join("data");

    // Default bootstrap reports minimal scope.
    let boot = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(boot["settings"]["scope"], json!("minimal"), "{boot}");

    // Switching to team persists and is reflected by /settings and /bootstrap.
    let saved = call_ok(&data_dir, "/settings", json!({"scope": "team"}));
    assert_eq!(saved["settings"]["scope"], json!("team"), "{saved}");
    assert_eq!(read_settings_file(&data_dir)["scope"], json!("team"));
    let boot = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(boot["settings"]["scope"], json!("team"), "{boot}");

    // Switching to full persists and is reflected by /settings and /bootstrap.
    let saved = call_ok(&data_dir, "/settings", json!({"scope": "full"}));
    assert_eq!(saved["settings"]["scope"], json!("full"), "{saved}");
    assert_eq!(read_settings_file(&data_dir)["scope"], json!("full"));
    let boot = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(boot["settings"]["scope"], json!("full"), "{boot}");

    // Invalid scope is rejected and does not overwrite the saved value.
    let err = call_err(&data_dir, "/settings", json!({"scope": "bogus"}));
    assert!(
        err.contains("scope")
            || err.contains("无效")
            || err.to_lowercase().contains("invalid"),
        "invalid scope error should identify scope/invalid: {err}"
    );
    assert_eq!(read_settings_file(&data_dir)["scope"], json!("full"));
    let boot = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(boot["settings"]["scope"], json!("full"), "{boot}");

    let _ = fs::remove_dir_all(base);
}
