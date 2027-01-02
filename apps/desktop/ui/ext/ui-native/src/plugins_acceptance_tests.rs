//! Pluginization acceptance tests (PL-01..PL-05, CT-01..CT-06, IS-01..IS-03).
//!
//! Written against the public pluginization contract only: `forge_plugins`
//! manifests/registry, `forge_tools::PluginTools` and `ToolGateway`, the
//! mission-runner isolation registry, and ui-native's JSON routes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use forge_mission_runner::isolation::{IsolationRegistry, TaskWorkspace};
use forge_mission_runner::IsolationMode;
use forge_plugins::{
    parse_manifest, set_plugin_enabled, validate_manifests, PluginRegistry, PluginSource,
};
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult, ToolHandler};
use forge_store::Storage;
use forge_tools::{PluginTools, ToolGateway, WritePolicy};
use serde_json::{json, Value};

use crate::mission::runner_e2e_tests::E2E_LOCK;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_base(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "forge-plugins-{tag}-{}-{}-{n}",
        std::process::id(),
        crate::now_ms()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup_dir(base: &Path) {
    let _ = fs::remove_dir_all(base);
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

fn tool_params(name: &str, args: Value) -> ToolExecuteParams {
    ToolExecuteParams {
        session_id: "plugins-test-session".into(),
        invocation_id: "plugins-test-invocation".into(),
        tool_call_id: "plugins-test-call".into(),
        name: name.into(),
        arguments: args,
    }
}

fn text_of(result: &ToolExecuteResult) -> String {
    result
        .content
        .iter()
        .map(|part| part.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn error_code(result: &ToolExecuteResult) -> String {
    result
        .error
        .as_ref()
        .map(|err| err.code.clone())
        .unwrap_or_default()
}

fn plugin_tools_gateway(root: &Path, enabled: &[&str]) -> (ToolGateway, Arc<Storage>) {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let gateway = ToolGateway::new(root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage.clone(), None)
        .with_plugins(PluginTools::builtin_with_enabled(enabled));
    (gateway, storage)
}

fn find_plugin<'a>(payload: &'a Value, id: &str) -> &'a Value {
    payload["plugins"]
        .as_array()
        .unwrap_or_else(|| panic!("/plugins must return plugins array: {payload}"))
        .iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("plugin {id} missing from {payload}"))
}

const READONLY_CONTEXT_TOOLS: [&str; 5] = [
    "ctx_index",
    "ctx_search",
    "ctx_resume",
    "ctx_stats",
    "ctx_doctor",
];

const ALL_CONTEXT_TOOLS: [&str; 8] = [
    "ctx_execute",
    "ctx_batch",
    "ctx_index",
    "ctx_search",
    "ctx_resume",
    "ctx_stats",
    "ctx_doctor",
    "ctx_purge",
];

const CONTEXT_MODE_MANIFEST: &str = r#"
id = "context-mode"
name = "Context Mode"
version = "1.0.0"
description = "Test context mode"
category = "context"
default_enabled = false
disabled_code = "CONTEXT_MODE_DISABLED"
disabled_message = "Context Mode is disabled for this run; enable it first"
instructions = "Context Mode is ON. Use ctx_* tools."

[[tools]]
name = "ctx_execute"
description = "execute"
requires_exec = true

[[tools]]
name = "ctx_batch"
description = "batch"
requires_exec = true

[[tools]]
name = "ctx_index"
description = "index"
readonly = true

[[tools]]
name = "ctx_search"
description = "search"
readonly = true

[[tools]]
name = "ctx_resume"
description = "resume"
readonly = true

[[tools]]
name = "ctx_stats"
description = "stats"
readonly = true

[[tools]]
name = "ctx_doctor"
description = "doctor"
readonly = true

[[tools]]
name = "ctx_purge"
description = "purge"
requires_exec = true
"#;

fn minimal_manifest(id: &str, extra: &str) -> String {
    format!(
        "id = \"{id}\"\nname = \"Plugin {id}\"\nversion = \"1.0.0\"\ndescription = \"test plugin\"\ncategory = \"custom\"\n{extra}\n"
    )
}

#[test]
fn pl_01_builtin_plugins_loaded_with_manifests_and_defaults() {
    let base = unique_base("pl01");
    let data_dir = base.join("data");
    fs::create_dir_all(&data_dir).unwrap();

    let registry = PluginRegistry::load(&data_dir);
    assert!(
        registry.errors().is_empty(),
        "clean data dir must not report errors: {:?}",
        registry.errors()
    );
    let ids: Vec<&str> = registry.list().iter().map(|e| e.manifest.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["codegraph", "context-mode", "layerfs"],
        "sorted builtin plugins"
    );
    let cg_entry = registry.get("codegraph").expect("codegraph builtin");
    assert_eq!(cg_entry.source, PluginSource::Builtin);
    assert!(cg_entry.manifest.default_enabled, "codegraph defaults on");
    assert_eq!(cg_entry.manifest.disabled_code, "CODEGRAPH_DISABLED");
    let cg_tools: Vec<&str> = cg_entry
        .manifest
        .tools
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(
        cg_tools,
        vec!["codegraph_context", "codegraph_impact", "engineering_context"]
    );

    let ctx_entry = registry.get("context-mode").expect("context-mode builtin");
    assert_eq!(ctx_entry.source, PluginSource::Builtin);
    assert_eq!(ctx_entry.manifest.name, "Context Mode");
    assert_eq!(ctx_entry.manifest.category, "context");
    assert_eq!(ctx_entry.manifest.disabled_code, "CONTEXT_MODE_DISABLED");
    assert!(
        !ctx_entry.manifest.default_enabled,
        "context-mode must default off"
    );
    assert!(
        ctx_entry
            .manifest
            .instructions
            .contains("Context Mode is ON."),
        "context-mode must carry instructions: {}",
        ctx_entry.manifest.instructions
    );
    let ctx_tools: Vec<(&str, bool, bool)> = ctx_entry
        .manifest
        .tools
        .iter()
        .map(|t| (t.name.as_str(), t.readonly, t.requires_exec))
        .collect();
    assert_eq!(
        ctx_tools,
        vec![
            ("ctx_execute", false, true),
            ("ctx_batch", false, true),
            ("ctx_index", true, false),
            ("ctx_search", true, false),
            ("ctx_resume", true, false),
            ("ctx_stats", true, false),
            ("ctx_doctor", true, false),
            ("ctx_purge", false, true),
        ],
        "context-mode tool declarations, readonly and requires_exec flags"
    );

    let layer_entry = registry.get("layerfs").expect("layerfs builtin");
    assert_eq!(layer_entry.source, PluginSource::Builtin);
    assert_eq!(layer_entry.manifest.name, "LayerFS Isolation");
    assert_eq!(layer_entry.manifest.category, "isolation");
    assert!(
        layer_entry.manifest.default_enabled,
        "layerfs must default on"
    );
    let iso = layer_entry
        .manifest
        .isolation
        .as_ref()
        .expect("layerfs isolation declaration");
    assert_eq!(iso.mode, "layerfs");
    assert_eq!(iso.protocol, "layerfs-cli");
    assert!(iso.aliases.iter().any(|a| a == "layer-fs"), "{:?}", iso.aliases);
    assert_eq!(iso.priority, 10);

    assert!(!registry.is_enabled("context-mode"));
    assert!(registry.is_enabled("layerfs"));

    cleanup_dir(&base);
}

#[test]
fn pl_02_user_plugin_loaded_and_corrupt_manifest_isolated() {
    let base = unique_base("pl02");
    let data_dir = base.join("data");
    let user_dir = data_dir.join("plugins").join("acme");
    fs::create_dir_all(&user_dir).unwrap();
    fs::write(
        user_dir.join("plugin.toml"),
        r#"
id = "acme-demo"
name = "Acme Demo"
version = "1.2.3"
description = "User-provided demo plugin"
category = "custom"
default_enabled = true
instructions = "ACME-DEMO-INSTRUCTIONS: use acme_echo for data."
disabled_code = "ACME_DISABLED"

[[tools]]
name = "acme_echo"
description = "Echo input"
readonly = true

[[tools]]
name = "acme_write"
description = "Write data"
requires_exec = true

[isolation]
mode = "acme-ws"
protocol = "custom-cli"
aliases = ["acme"]
priority = 5
"#,
    )
    .unwrap();

    let registry = PluginRegistry::load(&data_dir);
    assert!(
        registry.errors().is_empty(),
        "valid user manifest must load cleanly: {:?}",
        registry.errors()
    );
    let entry = registry.get("acme-demo").expect("user plugin discovered");
    assert_eq!(entry.source, PluginSource::User);
    assert!(entry.path.is_some(), "user plugin should record its manifest path");
    assert!(registry.is_enabled("acme-demo"), "default_enabled=true user plugin");

    assert!(registry
        .declared_tools(true)
        .contains(&"acme_echo".to_string()));
    assert!(registry
        .declared_tools(true)
        .contains(&"acme_write".to_string()));
    assert!(registry
        .declared_tools(false)
        .contains(&"acme_echo".to_string()));
    assert!(
        !registry
            .declared_tools(false)
            .contains(&"acme_write".to_string()),
        "requires_exec plugin tool must be hidden in readonly context"
    );
    assert_eq!(
        registry.tool_owner("acme_echo").map(|e| e.manifest.id.as_str()),
        Some("acme-demo")
    );
    assert!(
        registry
            .enabled_instructions()
            .contains("ACME-DEMO-INSTRUCTIONS"),
        "{}",
        registry.enabled_instructions()
    );
    let modes = registry.isolation_modes();
    let acme_mode = modes
        .iter()
        .find(|m| m.mode == "acme-ws")
        .expect("user isolation mode exposed");
    assert_eq!(acme_mode.plugin_id, "acme-demo");
    assert_eq!(acme_mode.protocol, "custom-cli");
    assert!(acme_mode.aliases.iter().any(|a| a == "acme"));
    assert_eq!(acme_mode.priority, 5);
    assert!(acme_mode.enabled);
    assert!(registry
        .enabled_isolation()
        .iter()
        .any(|(e, decl)| e.manifest.id == "acme-demo" && decl.mode == "acme-ws"));

    // A broken manifest records an error but must not break builtin or valid user plugins.
    let broken_dir = data_dir.join("plugins").join("broken");
    fs::create_dir_all(&broken_dir).unwrap();
    fs::write(broken_dir.join("plugin.toml"), "id = [unclosed toml").unwrap();

    let reloaded = PluginRegistry::load(&data_dir);
    assert!(
        !reloaded.errors().is_empty(),
        "corrupt manifest must be recorded in errors"
    );
    assert!(reloaded.get("context-mode").is_some(), "builtin context-mode survives");
    assert!(reloaded.get("layerfs").is_some(), "builtin layerfs survives");
    assert!(reloaded.get("acme-demo").is_some(), "valid user plugin survives");
    assert_eq!(
        reloaded.get("acme-demo").unwrap().source,
        PluginSource::User
    );

    cleanup_dir(&base);
}

#[test]
fn pl_03_plugin_toggle_persistence_and_declared_tools() {
    let base = unique_base("pl03");
    let data_dir = base.join("data");
    fs::create_dir_all(&data_dir).unwrap();

    let registry = PluginRegistry::load(&data_dir);
    assert!(!registry.is_enabled("context-mode"), "context-mode defaults off");
    assert!(registry.is_enabled("layerfs"), "layerfs defaults on");
    let cg_tools = vec![
        "codegraph_context".to_string(),
        "codegraph_impact".to_string(),
        "engineering_context".to_string(),
    ];
    assert_eq!(
        registry.declared_tools(true),
        cg_tools,
        "only default-on codegraph contributes tools while context-mode is off"
    );
    assert!(
        registry
            .enabled_disabled_codes()
            .contains(&"CONTEXT_MODE_DISABLED".to_string()),
        "disabled context-mode exposes its disabled error code: {:?}",
        registry.enabled_disabled_codes()
    );

    // Enable context-mode through the persisted state API.
    let enabled = set_plugin_enabled(&data_dir, "context-mode", true).unwrap();
    assert!(enabled.is_enabled("context-mode"));
    let state_path = forge_plugins::plugin_state_path(&data_dir);
    assert_eq!(state_path, data_dir.join("plugins.json"));
    let state_text = fs::read_to_string(&state_path).expect("plugins.json written");
    let state: Value = serde_json::from_str(&state_text).expect("plugins.json is JSON");
    assert_eq!(state["enabled"]["context-mode"], json!(true), "{state_text}");
    assert_eq!(state["enabled"]["layerfs"], json!(true), "{state_text}");

    let reloaded = PluginRegistry::load(&data_dir);
    assert!(reloaded.is_enabled("context-mode"), "toggle persists across reload");
    let with_exec: Vec<String> = reloaded.declared_tools(true);
    let mut expected_with_exec = cg_tools.clone();
    expected_with_exec.extend(ALL_CONTEXT_TOOLS.iter().map(|s| s.to_string()));
    assert_eq!(
        with_exec,
        expected_with_exec,
        "allow_exec=true exposes codegraph plus all 8 declared ctx tools"
    );
    let readonly: Vec<String> = reloaded.declared_tools(false);
    let mut expected_readonly = cg_tools.clone();
    expected_readonly.extend(READONLY_CONTEXT_TOOLS.iter().map(|s| s.to_string()));
    assert_eq!(
        readonly,
        expected_readonly,
        "allow_exec=false exposes codegraph plus the 5 readonly ctx tools"
    );
    assert!(
        !reloaded
            .enabled_disabled_codes()
            .contains(&"CONTEXT_MODE_DISABLED".to_string()),
        "enabled plugin must not expose disabled code"
    );

    // Disable again and verify tools disappear and code returns.
    set_plugin_enabled(&data_dir, "context-mode", false).unwrap();
    let mut disabled = PluginRegistry::load(&data_dir);
    assert!(!disabled.is_enabled("context-mode"));
    assert_eq!(disabled.declared_tools(true), cg_tools);
    assert_eq!(disabled.declared_tools(false), cg_tools);
    assert!(disabled
        .enabled_disabled_codes()
        .contains(&"CONTEXT_MODE_DISABLED".to_string()));
    let state_after: Value =
        serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(state_after["enabled"]["context-mode"], json!(false));

    // Unknown plugin ids are errors.
    assert!(disabled.set_enabled("does-not-exist", true).is_err());
    assert!(set_plugin_enabled(&data_dir, "does-not-exist", true).is_err());

    cleanup_dir(&base);
}

#[test]
fn pl_04_manifest_validation_errors_for_duplicates_and_bad_ids() {
    // Invalid ids fail manifest parsing with an error, never panic.
    assert!(
        parse_manifest("id = \"\"\nname = \"Empty\"\n").is_err(),
        "empty plugin id must be rejected"
    );
    assert!(
        parse_manifest("id = \"../escape\"\nname = \"Escape\"\n").is_err(),
        "path-traversal plugin id must be rejected"
    );
    assert!(
        parse_manifest("this is not toml ====").is_err(),
        "malformed TOML must be rejected"
    );

    let alpha = parse_manifest(&minimal_manifest(
        "alpha",
        "[[tools]]\nname = \"dup_tool\"\ndescription = \"a\"\nreadonly = true\n",
    ))
    .expect("valid alpha manifest");
    let beta = parse_manifest(&minimal_manifest(
        "beta",
        "[[tools]]\nname = \"dup_tool\"\ndescription = \"b\"\nreadonly = true\n",
    ))
    .expect("valid beta manifest");
    let duplicate_tools = validate_manifests(&[alpha.clone(), beta]);
    assert!(
        duplicate_tools
            .iter()
            .any(|e| e.contains("dup_tool")),
        "duplicate tool names must be reported: {duplicate_tools:?}"
    );

    let iso_a = parse_manifest(&minimal_manifest(
        "iso-a",
        "[isolation]\nmode = \"dupfs\"\nprotocol = \"custom-cli\"\npriority = 1\n",
    ))
    .expect("valid iso-a manifest");
    let iso_b = parse_manifest(&minimal_manifest(
        "iso-b",
        "[isolation]\nmode = \"dupfs\"\nprotocol = \"custom-cli\"\npriority = 2\n",
    ))
    .expect("valid iso-b manifest");
    let duplicate_modes = validate_manifests(&[iso_a, iso_b]);
    assert!(
        duplicate_modes.iter().any(|e| e.contains("dupfs")),
        "duplicate isolation modes must be reported: {duplicate_modes:?}"
    );

    let same_id_a = parse_manifest(&minimal_manifest("same-id", ""));
    let same_id_b = parse_manifest(&minimal_manifest("same-id", ""));
    if let (Ok(a), Ok(b)) = (same_id_a, same_id_b) {
        let duplicate_ids = validate_manifests(&[a, b]);
        assert!(
            duplicate_ids.iter().any(|e| e.contains("same-id")),
            "duplicate plugin ids must be reported: {duplicate_ids:?}"
        );
    }

    // Distinct manifests validate cleanly.
    let clean_a = parse_manifest(&minimal_manifest("clean-a", "")).unwrap();
    let clean_b = parse_manifest(&minimal_manifest("clean-b", "")).unwrap();
    assert!(
        validate_manifests(&[clean_a, clean_b]).is_empty(),
        "distinct valid manifests must produce no errors"
    );
}

#[test]
fn pl_05_plugin_and_settings_routes_sync_context_mode() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let base = unique_base("pl05");
    let data_dir = base.join("data");
    fs::create_dir_all(&data_dir).unwrap();

    // /plugins with object and Null params returns builtin manifest list.
    let listed = call_ok(&data_dir, "/plugins", json!({}));
    assert!(listed["errors"].is_array(), "{listed}");
    let ctx = find_plugin(&listed, "context-mode");
    assert_eq!(ctx["id"], json!("context-mode"));
    assert_eq!(ctx["name"], json!("Context Mode"));
    assert_eq!(ctx["source"], json!("builtin"));
    assert_eq!(ctx["enabled"], json!(false));
    assert_eq!(ctx["defaultEnabled"], json!(false));
    assert_eq!(ctx["category"], json!("context"));
    assert!(ctx["description"].is_string());
    assert!(ctx["version"].is_string());
    assert!(ctx["tools"].is_array(), "{ctx}");
    assert_eq!(ctx["tools"].as_array().unwrap().len(), 8, "{ctx}");
    let first = &ctx["tools"][0];
    assert_eq!(first["name"], json!("ctx_execute"));
    assert!(first["description"].is_string());
    assert_eq!(first["readonly"], json!(false));
    assert_eq!(first["requiresExec"], json!(true));
    let index = ctx["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ctx_index")
        .expect("ctx_index declared");
    assert_eq!(index["readonly"], json!(true));
    assert_eq!(index["requiresExec"], json!(false));
    assert!(ctx["isolation"].is_null(), "context-mode has no isolation: {ctx}");

    let layerfs = find_plugin(&listed, "layerfs");
    assert_eq!(layerfs["source"], json!("builtin"));
    assert_eq!(layerfs["enabled"], json!(true));
    assert_eq!(layerfs["defaultEnabled"], json!(true));
    assert_eq!(layerfs["isolation"]["mode"], json!("layerfs"));
    assert_eq!(layerfs["isolation"]["protocol"], json!("layerfs-cli"));
    assert_eq!(layerfs["isolation"]["aliases"], json!(["layer-fs"]));
    assert_eq!(layerfs["isolation"]["priority"], json!(10));
    assert_eq!(
        layerfs["isolation"]["available"],
        json!(forge_workspace::find_layerfs().is_some()),
        "layerfs availability reflects installed binary"
    );

    let listed_null = call_ok(&data_dir, "/plugins", Value::Null);
    assert_eq!(
        find_plugin(&listed_null, "context-mode")["enabled"],
        json!(false)
    );

    // /plugins/set toggles and persists.
    let toggled = call_ok(
        &data_dir,
        "/plugins/set",
        json!({"id": "context-mode", "enabled": true}),
    );
    assert_eq!(find_plugin(&toggled, "context-mode")["enabled"], json!(true));
    assert_eq!(find_plugin(&toggled, "layerfs")["enabled"], json!(true));
    assert!(forge_plugins::plugin_state_path(&data_dir).exists());
    assert!(PluginRegistry::load(&data_dir).is_enabled("context-mode"));

    let listed_after = call_ok(&data_dir, "/plugins", json!({}));
    assert_eq!(
        find_plugin(&listed_after, "context-mode")["enabled"],
        json!(true)
    );
    assert!(
        call_err(
            &data_dir,
            "/plugins/set",
            json!({"id": "unknown-plugin", "enabled": true}),
        )
        .to_lowercase()
        .contains("unknown")
    );

    // /settings contextMode updates the plugin state and reports it.
    let saved = call_ok(&data_dir, "/settings", json!({"contextMode": true}));
    assert_eq!(saved["settings"]["contextMode"], json!(true), "{saved}");
    assert!(PluginRegistry::load(&data_dir).is_enabled("context-mode"));

    let boot = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(
        boot["settings"]["contextMode"],
        json!(true),
        "/bootstrap reflects enabled context-mode plugin: {boot}"
    );

    // Ordinary settings saves keep the plugin-derived contextMode.
    let other = call_ok(&data_dir, "/settings", json!({"theme": "dark"}));
    assert_eq!(other["settings"]["theme"], json!("dark"));
    assert_eq!(other["settings"]["contextMode"], json!(true), "{other}");
    assert!(PluginRegistry::load(&data_dir).is_enabled("context-mode"));
    let boot_after = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(boot_after["settings"]["contextMode"], json!(true));

    // Turning contextMode off syncs both directions.
    let off = call_ok(&data_dir, "/settings", json!({"contextMode": false}));
    assert_eq!(off["settings"]["contextMode"], json!(false));
    assert!(!PluginRegistry::load(&data_dir).is_enabled("context-mode"));
    let boot_off = call_ok(&data_dir, "/bootstrap", json!({}));
    assert_eq!(boot_off["settings"]["contextMode"], json!(false));

    cleanup_dir(&base);
}

#[test]
fn ct_01_session_tool_names_and_readonly_filtering() {
    let off_plugins = PluginTools::builtin_default();
    let off_names = forge_tools::session_tool_names(&off_plugins);
    assert!(
        !off_names.iter().any(|name| name.starts_with("ctx_")),
        "disabled context-mode must not advertise ctx tools: {off_names:?}"
    );

    let on_plugins = PluginTools::builtin_with_enabled(&["context-mode"]);
    let declared = on_plugins.advertised_tools(true);
    let mut expected_declared = vec![
        "codegraph_context".to_string(),
        "codegraph_impact".to_string(),
        "engineering_context".to_string(),
    ];
    expected_declared.extend(ALL_CONTEXT_TOOLS.iter().map(|s| s.to_string()));
    assert_eq!(
        declared,
        expected_declared,
        "enabled context-mode declares its 8 tools alongside default-on codegraph"
    );
    let on_names = forge_tools::session_tool_names(&on_plugins);
    for name in ALL_CONTEXT_TOOLS {
        assert!(on_names.iter().any(|n| n == name), "missing {name}");
    }
    assert_eq!(
        on_names.len(),
        forge_tools::TOOL_NAMES.len() + expected_declared.len(),
        "session tools are base tools plus declared plugin tools"
    );
    for base in forge_tools::TOOL_NAMES {
        assert!(
            on_names.iter().any(|n| n == base),
            "base tool {base} must remain available"
        );
    }

    let readonly = on_plugins.advertised_tools(false);
    let mut expected_readonly = vec![
        "codegraph_context".to_string(),
        "codegraph_impact".to_string(),
        "engineering_context".to_string(),
    ];
    expected_readonly.extend(READONLY_CONTEXT_TOOLS.iter().map(|s| s.to_string()));
    assert_eq!(
        readonly,
        expected_readonly,
        "readonly filter skips requires_exec tools while keeping codegraph"
    );
    assert!(!readonly.iter().any(|n| n == "ctx_execute"));
    assert!(!readonly.iter().any(|n| n == "ctx_batch"));
    assert!(!readonly.iter().any(|n| n == "ctx_purge"));
}

#[test]
fn ct_02_plugin_instructions_follow_persisted_state() {
    let base = unique_base("ct02");
    let data_dir = base.join("data");
    fs::create_dir_all(&data_dir).unwrap();

    let off = PluginTools::load(&data_dir);
    assert_eq!(off.instructions(), "", "disabled plugin contributes no instructions");

    set_plugin_enabled(&data_dir, "context-mode", true).unwrap();
    let on = PluginTools::load(&data_dir);
    assert!(
        on.instructions().contains("Context Mode is ON."),
        "enabled plugin must include manifest instructions: {}",
        on.instructions()
    );
    assert_eq!(
        on.registry().enabled_instructions(),
        on.instructions(),
        "PluginTools instructions mirror registry instructions"
    );

    set_plugin_enabled(&data_dir, "context-mode", false).unwrap();
    let off_again = PluginTools::load(&data_dir);
    assert_eq!(
        off_again.instructions(),
        "",
        "disabling context-mode removes its instructions"
    );

    cleanup_dir(&base);
}

#[tokio::test]
async fn ct_03_gateway_plugin_tools_disabled_enabled_and_unimplemented() {
    let base = unique_base("ct03");
    let root = base.join("root");
    let data_dir = base.join("data");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&data_dir).unwrap();

    // Disabled gateway rejects every ctx_* tool with CONTEXT_MODE_DISABLED.
    let disabled_gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(Arc::new(Storage::open_in_memory().unwrap()), None)
        .with_plugins(PluginTools::builtin_default());
    for (name, args) in [
        ("ctx_stats", json!({})),
        ("ctx_index", json!({"text": "disabled index", "label": "off.txt"})),
        ("ctx_search", json!({"query": "disabled"})),
    ] {
        let result = disabled_gateway.execute(tool_params(name, args)).await;
        assert!(!result.success, "{name} must fail while disabled");
        assert_eq!(
            error_code(&result),
            "CONTEXT_MODE_DISABLED",
            "{name} error: {:?}",
            result.error
        );
    }

    // Enabled gateway indexes/searches normally.
    let (gateway, _storage) = plugin_tools_gateway(&root, &["context-mode"]);
    let indexed = gateway
        .execute(tool_params(
            "ctx_index",
            json!({"text": "alpha beta unique-ctx-needle-42", "label": "note.txt"}),
        ))
        .await;
    assert!(indexed.success, "{}", text_of(&indexed));
    let found = gateway
        .execute(tool_params("ctx_search", json!({"query": "unique-ctx-needle-42"})))
        .await;
    assert!(found.success, "{}", text_of(&found));
    assert!(
        text_of(&found).contains("unique-ctx-needle-42"),
        "{}",
        text_of(&found)
    );
    let stats = gateway.execute(tool_params("ctx_stats", json!({}))).await;
    assert!(stats.success, "{}", text_of(&stats));

    // Declared by a manifest but not implemented by any host plugin -> UNKNOWN_TOOL.
    let ghost_dir = data_dir.join("plugins").join("ghost");
    fs::create_dir_all(&ghost_dir).unwrap();
    fs::write(
        ghost_dir.join("plugin.toml"),
        minimal_manifest(
            "ghost",
            "default_enabled = true\n[[tools]]\nname = \"ghost_tool\"\ndescription = \"no host implementation\"\nreadonly = true\n",
        ),
    )
    .unwrap();
    let ghost_plugins = PluginTools::load(&data_dir);
    assert!(ghost_plugins
        .advertised_tools(true)
        .contains(&"ghost_tool".to_string()));
    let ghost_gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(Arc::new(Storage::open_in_memory().unwrap()), None)
        .with_plugins(ghost_plugins);
    let unknown = ghost_gateway
        .execute(tool_params("ghost_tool", json!({})))
        .await;
    assert!(!unknown.success);
    assert_eq!(error_code(&unknown), "UNKNOWN_TOOL", "{:?}", unknown.error);

    cleanup_dir(&base);
}

#[tokio::test]
async fn ct_04_large_full_read_rejected_until_ranged_or_disabled() {
    let base = unique_base("ct04");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let mut body = String::new();
    for line in 1..=900 {
        body.push_str(&format!("row {line:04} padding text for the large file test\n"));
    }
    fs::write(root.join("big.txt"), &body).unwrap();
    assert!(body.len() > 20_000, "fixture should be over 20KB: {}", body.len());

    let (gateway, _storage) = plugin_tools_gateway(&root, &["context-mode"]);
    let rejected = gateway
        .execute(tool_params("read_file", json!({"path": "big.txt"})))
        .await;
    assert!(!rejected.success, "full read over cap must be rejected");
    assert_eq!(error_code(&rejected), "CONTEXT_MODE", "{:?}", rejected.error);
    let message = rejected
        .error
        .as_ref()
        .map(|e| e.message.clone())
        .unwrap_or_default();
    assert!(
        message.contains("ctx_index") || message.contains("offset"),
        "rejection should hint ctx_index or ranged reads: {message}"
    );

    let ranged = gateway
        .execute(tool_params(
            "read_file",
            json!({"path": "big.txt", "offset": 1, "limit": 5}),
        ))
        .await;
    assert!(ranged.success, "ranged read should work: {}", text_of(&ranged));

    let disabled_gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_plugins(PluginTools::builtin_default());
    let full = disabled_gateway
        .execute(tool_params("read_file", json!({"path": "big.txt"})))
        .await;
    assert!(full.success, "disabled context-mode keeps full read working: {}", text_of(&full));

    cleanup_dir(&base);
}

#[tokio::test]
async fn ct_05_command_output_indexed_and_network_dump_rejected() {
    let base = unique_base("ct05");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let script = "i=0; while [ $i -lt 600 ]; do echo \"logline-$i-padding-padding-padding-padding-padding\"; if [ $i -eq 300 ]; then echo middle-needle-300; fi; i=$((i+1)); done";

    let (gateway, _storage) = plugin_tools_gateway(&root, &["context-mode"]);
    let ran = gateway
        .execute(tool_params(
            "run_command",
            json!({"program": "sh", "args": ["-c", script]}),
        ))
        .await;
    assert!(ran.success, "large command should succeed: {}", text_of(&ran));
    assert!(
        ran.metadata["context"].is_object(),
        "large output must return context metadata: {:?}",
        ran.metadata
    );
    assert!(
        ran.metadata["context"]["sourceId"].is_string(),
        "context metadata should include sourceId: {:?}",
        ran.metadata["context"]
    );
    let hit = gateway
        .execute(tool_params("ctx_search", json!({"query": "middle-needle-300"})))
        .await;
    assert!(hit.success, "{}", text_of(&hit));
    assert!(
        text_of(&hit).contains("middle-needle-300"),
        "indexed output searchable via ctx_search: {}",
        text_of(&hit)
    );

    // curl/wget stdout dumps are rejected by the plugin hook.
    for program in ["curl", "wget"] {
        let denied = gateway
            .execute(tool_params(
                "run_command",
                json!({"program": program, "args": ["https://example.com"]}),
            ))
            .await;
        assert!(!denied.success, "{program} stdout dump must be rejected");
        assert_eq!(error_code(&denied), "CONTEXT_MODE", "{:?}", denied.error);
    }

    // Disabled plugin neither indexes large output nor blocks curl/wget.
    let disabled_gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_plugins(PluginTools::builtin_default());
    let plain_ran = disabled_gateway
        .execute(tool_params(
            "run_command",
            json!({"program": "sh", "args": ["-c", script]}),
        ))
        .await;
    assert!(plain_ran.success, "{}", text_of(&plain_ran));
    assert!(
        plain_ran.metadata.get("context").is_none() || plain_ran.metadata["context"].is_null(),
        "disabled plugin must not index command output: {:?}",
        plain_ran.metadata
    );
    let not_blocked = disabled_gateway
        .execute(tool_params(
            "run_command",
            json!({"program": "curl", "args": ["--version"]}),
        ))
        .await;
    assert!(
        !matches!(not_blocked.error.as_ref().map(|e| e.code.as_str()), Some("CONTEXT_MODE")),
        "disabled plugin must not reject curl: {:?}",
        not_blocked.error
    );

    cleanup_dir(&base);
}

#[test]
fn ct_06_extend_tools_readonly_vs_exec_and_no_duplicates() {
    let off = PluginTools::builtin_default();
    let mut untouched = vec!["read_file".to_string()];
    off.extend_tools(&mut untouched, true);
    assert_eq!(
        untouched,
        vec![
            "read_file".to_string(),
            "codegraph_context".to_string(),
            "codegraph_impact".to_string(),
            "engineering_context".to_string()
        ],
        "default-on codegraph adds its tools while context-mode stays off"
    );

    let on = PluginTools::builtin_with_enabled(&["context-mode"]);
    let mut readonly = vec!["read_file".to_string(), "search_code".to_string()];
    on.extend_tools(&mut readonly, false);
    assert_eq!(
        readonly.len(),
        2 + 3 + READONLY_CONTEXT_TOOLS.len(),
        "readonly list gets codegraph plus 5 readonly ctx tools: {readonly:?}"
    );
    for name in READONLY_CONTEXT_TOOLS {
        assert!(readonly.contains(&name.to_string()), "missing {name}");
    }
    for name in ["ctx_execute", "ctx_batch", "ctx_purge"] {
        assert!(!readonly.contains(&name.to_string()), "exec tool {name} must be skipped");
    }

    let mut allowed = vec!["read_file".to_string(), "run_command".to_string()];
    on.extend_tools(&mut allowed, true);
    assert_eq!(
        allowed.len(),
        2 + 3 + ALL_CONTEXT_TOOLS.len(),
        "allow-exec list gets codegraph plus all 8 ctx tools: {allowed:?}"
    );
    for name in ALL_CONTEXT_TOOLS {
        assert!(allowed.contains(&name.to_string()), "missing {name}");
    }

    // Existing tools are not duplicated.
    let mut existing = vec!["ctx_index".to_string(), "read_file".to_string()];
    on.extend_tools(&mut existing, true);
    assert_eq!(
        existing.iter().filter(|n| n.as_str() == "ctx_index").count(),
        1,
        "existing plugin tool must not be appended twice: {existing:?}"
    );
    assert_eq!(existing.len(), 2 + 3 + ALL_CONTEXT_TOOLS.len() - 1);

    let mut complete: Vec<String> = ALL_CONTEXT_TOOLS.iter().map(|s| s.to_string()).collect();
    complete.extend(
        ["codegraph_context", "codegraph_impact", "engineering_context"]
            .iter()
            .map(|s| s.to_string()),
    );
    let before = complete.len();
    on.extend_tools(&mut complete, true);
    assert_eq!(complete.len(), before, "no tools appended when all present");
}

#[test]
fn is_01_isolation_modes_resolve_including_alias() {
    let registry = PluginRegistry::builtin_with_enabled(&[]);
    let isolation = IsolationRegistry::from_plugins(&registry);
    assert!(
        isolation.errors().is_empty(),
        "default isolation registry must be clean: {:?}",
        isolation.errors()
    );
    let modes = isolation.modes();
    for mode in ["shared", "worktree", "layerfs"] {
        assert!(modes.iter().any(|m| m == mode), "mode {mode} missing from {modes:?}");
        let parsed = IsolationMode::parse(mode).unwrap();
        assert_eq!(parsed.as_str(), mode);
        let provider = isolation
            .resolve(&parsed)
            .unwrap_or_else(|e| panic!("resolve({mode}) failed: {e}"));
        assert_eq!(provider.mode(), mode);
    }

    let alias = IsolationMode::parse("layer-fs").unwrap();
    let aliased = isolation
        .resolve(&alias)
        .unwrap_or_else(|e| panic!("layer-fs alias must resolve: {e}"));
    assert_eq!(aliased.mode(), "layerfs", "alias resolves to layerfs provider");

    assert_eq!(IsolationMode::auto().as_str(), "auto");
    assert_eq!(IsolationMode::shared().as_str(), "shared");
    assert_eq!(IsolationMode::worktree().as_str(), "worktree");

    let unknown = IsolationMode::parse("no-such-mode").unwrap();
    assert!(
        isolation.resolve(&unknown).is_err(),
        "unknown isolation mode must be an error"
    );
    assert!(
        IsolationMode::parse("bad mode!").is_err(),
        "invalid isolation characters must be rejected"
    );
}

#[tokio::test]
async fn is_02_disabled_layerfs_plugin_and_auto_fallback() {
    let base = unique_base("is02");
    let data_dir = base.join("data");
    fs::create_dir_all(&data_dir).unwrap();

    // Persisted disabled state for layerfs.
    set_plugin_enabled(&data_dir, "layerfs", false).unwrap();
    let registry = PluginRegistry::load(&data_dir);
    assert!(!registry.is_enabled("layerfs"));
    let isolation = IsolationRegistry::from_plugins(&registry);

    let explicit = IsolationMode::parse("layerfs").unwrap();
    let err = isolation
        .resolve(&explicit)
        .err()
        .expect("explicit layerfs must be rejected when plugin is disabled");
    let lower = err.to_lowercase();
    assert!(
        lower.contains("layerfs") && lower.contains("disabled"),
        "error should name the disabled plugin: {err}"
    );

    let auto = isolation
        .resolve(&IsolationMode::auto())
        .expect("auto must fall back to shared when layerfs is disabled");
    assert_eq!(auto.mode(), "shared", "auto falls back to shared");

    // Enabled layerfs selects layerfs only when the binary is available.
    let enabled_registry = PluginRegistry::builtin_with_enabled(&[]);
    assert!(enabled_registry.is_enabled("layerfs"));
    let enabled_isolation = IsolationRegistry::from_plugins(&enabled_registry);
    let enabled_auto = enabled_isolation
        .resolve(&IsolationMode::auto())
        .expect("auto resolves with enabled layerfs");
    if forge_workspace::find_layerfs().is_some() {
        assert_eq!(enabled_auto.mode(), "layerfs");
    } else {
        assert_eq!(enabled_auto.mode(), "shared");
    }

    cleanup_dir(&base);
}

#[tokio::test]
async fn is_03_user_altfs_provider_priority_and_shared_acquisition() {
    let base = unique_base("is03");
    let data_dir = base.join("data");
    let project_root = base.join("project");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&project_root).unwrap();
    fs::write(project_root.join("hello.txt"), "hi\n").unwrap();

    let alt_dir = data_dir.join("plugins").join("altfs");
    fs::create_dir_all(&alt_dir).unwrap();
    fs::write(
        alt_dir.join("plugin.toml"),
        r#"
id = "altfs"
name = "Alt FS"
version = "1.0.0"
description = "Higher-priority layerfs-cli isolation provider"
category = "isolation"
default_enabled = true

[isolation]
mode = "altfs"
protocol = "layerfs-cli"
aliases = ["alt-fs"]
priority = 20
"#,
    )
    .unwrap();

    let registry = PluginRegistry::load(&data_dir);
    assert!(
        registry.errors().is_empty(),
        "altfs manifest must parse cleanly: {:?}",
        registry.errors()
    );
    let alt_entry = registry.get("altfs").expect("altfs plugin discovered");
    assert_eq!(alt_entry.source, PluginSource::User);
    assert!(registry.is_enabled("altfs"));

    let isolation = IsolationRegistry::from_plugins(&registry);
    let alt_mode = IsolationMode::parse("altfs").unwrap();
    let alt_provider = isolation
        .resolve(&alt_mode)
        .unwrap_or_else(|e| panic!("altfs must resolve: {e}"));
    assert_eq!(alt_provider.mode(), "altfs");
    assert_eq!(alt_provider.priority(), 20);
    assert_eq!(
        isolation
            .resolve(&IsolationMode::parse("alt-fs").unwrap())
            .expect("alt-fs alias resolves")
            .mode(),
        "altfs"
    );

    let canonical_root = project_root.canonicalize().unwrap();
    let auto_provider = isolation
        .resolve(&IsolationMode::auto())
        .expect("auto resolves");
    if forge_workspace::find_layerfs().is_some() {
        assert_eq!(
            auto_provider.mode(),
            "altfs",
            "auto prefers higher-priority altfs over layerfs"
        );
    } else {
        assert_eq!(auto_provider.mode(), "shared");
        let msg = isolation
            .resolve(&alt_mode)
            .err()
            .expect("explicit altfs must be unavailable without layerfs")
            .to_lowercase();
        assert!(
            msg.contains("unavailable") || msg.contains("not available") || msg.contains("layerfs"),
            "unavailable reason should be explicit: {msg}"
        );
    }

    // Non-write attempts short-circuit to the project root without creating isolation mounts.
    let non_write = TaskWorkspace::acquire_async(
        &isolation,
        &IsolationMode::auto(),
        &data_dir,
        &canonical_root,
        false,
    )
    .await
    .expect("non-write acquisition succeeds directly");
    assert!(!non_write.is_isolated(), "non-write attempts are not isolated");
    assert_eq!(non_write.path(), canonical_root);
    drop(non_write);

    // shared always acquires a direct, non-isolated workspace rooted at the project.
    let shared = TaskWorkspace::acquire_async(
        &isolation,
        &IsolationMode::shared(),
        &data_dir,
        &canonical_root,
        true,
    )
    .await
    .expect("shared workspace acquisition");
    assert!(!shared.is_isolated(), "shared must not be isolated");
    assert_eq!(shared.path(), canonical_root, "shared path equals project root");
    drop(shared);

    cleanup_dir(&base);
}

#[test]
fn pl_06_legacy_ui_settings_context_mode_migrates_into_plugin_state() {
    let base = unique_base("pl06");
    let data_dir = base.join("data");
    fs::create_dir_all(&data_dir).unwrap();

    // Legacy ui-settings.json with contextMode=true enables the context-mode plugin
    // even though the manifest default is disabled.
    fs::write(
        data_dir.join("ui-settings.json"),
        json!({"contextMode": true, "theme": "dark"}).to_string(),
    )
    .unwrap();
    let migrated = PluginRegistry::load(&data_dir);
    assert!(
        migrated.is_enabled("context-mode"),
        "legacy contextMode=true must enable the context-mode plugin"
    );
    assert!(migrated
        .declared_tools(true)
        .contains(&"ctx_execute".to_string()));

    // Legacy false/absent keeps the manifest default (disabled).
    let data_false = base.join("data-false");
    fs::create_dir_all(&data_false).unwrap();
    fs::write(
        data_false.join("ui-settings.json"),
        json!({"contextMode": false}).to_string(),
    )
    .unwrap();
    assert!(!PluginRegistry::load(&data_false).is_enabled("context-mode"));
    let data_absent = base.join("data-absent");
    fs::create_dir_all(&data_absent).unwrap();
    assert!(!PluginRegistry::load(&data_absent).is_enabled("context-mode"));

    // Saved plugin state always wins over legacy ui-settings.
    fs::write(
        data_dir.join("plugins.json"),
        json!({"enabled": {"context-mode": false, "layerfs": true}}).to_string(),
    )
    .unwrap();
    assert!(!PluginRegistry::load(&data_dir).is_enabled("context-mode"));

    cleanup_dir(&base);
}
