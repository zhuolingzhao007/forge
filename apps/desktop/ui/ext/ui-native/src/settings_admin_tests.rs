use crate::ui_settings::save_ui_settings;
use super::*;

fn temp_base(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-settings-admin-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|e| panic!("invalid json ({e}): {raw}"))
}

const FAKE_PROBE_SERVER: &str = r#"
import sys, json
def send(obj):
    print(json.dumps(obj), flush=True)
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    if "id" not in req:
        continue
    mid = req["id"]
    method = req["method"]
    if method == "initialize":
        send({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"probe-fake","version":"1"}}})
    elif method == "tools/list":
        send({"jsonrpc":"2.0","id":mid,"result":{"tools":[{"name":"ping_tool","inputSchema":{"type":"object"}}]}})
    else:
        send({"jsonrpc":"2.0","id":mid,"result":{}})
"#;

#[test]
fn mcp_routes_enforce_scope_and_manage_servers() {
    let base = temp_base("mcp-routes");
    let root = base.join("project");
    let other = base.join("unopened");
    let data_dir = base.join("data");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&other).unwrap();

    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let mut settings = load_ui_settings(&data_dir);
    settings.project_id = Some(project.id.to_string());
    save_ui_settings(&data_dir, &settings).unwrap();

    let empty: Value = parse(&mcp_servers_route(&data_dir, &json!({})).unwrap());
    assert_eq!(empty["servers"], json!([]));

    // Global save works without workspace.
    let saved: Value = parse(
        &mcp_save_route(
            &data_dir,
            &json!({
                "name": "gsrv", "scope": "global", "command": "python3", "args": ["srv.py"],
                "env": {"TOKEN": "secret-should-not-leak"}, "enabled": true
            }),
        )
        .unwrap(),
    );
    assert_eq!(saved["ok"], true);
    assert!(data_dir.join("mcp.json").exists());

    let list: Value = parse(&mcp_servers_route(&data_dir, &json!({})).unwrap());
    assert_eq!(list["servers"].as_array().unwrap().len(), 1);
    assert_eq!(list["servers"][0]["name"], "gsrv");
    assert_eq!(list["servers"][0]["source"], "global");
    assert_eq!(list["servers"][0]["envKeys"], json!(["TOKEN"]));
    assert!(!list.to_string().contains("secret-should-not-leak"));

    // Invalid scope and unopened project workspace are refused.
    assert!(mcp_save_route(
        &data_dir,
        &json!({"name": "x", "scope": "bogus", "command": "x"})
    )
    .is_err());
    assert!(mcp_save_route(
        &data_dir,
        &json!({"name": "x", "scope": "project", "command": "x"})
    )
    .is_err());
    assert!(mcp_save_route(
        &data_dir,
        &json!({"name": "x", "scope": "project", "workspace": other.to_string_lossy(), "command": "python3"}),
    )
    .is_err());
    assert!(!other.join(".mcp.json").exists());
    assert!(mcp_save_route(
        &data_dir,
        &json!({"name": "x", "scope": "project", "workspace": root.to_string_lossy(), "command": ""}),
    )
    .is_err());

    // JSON import: project scope refuses unopened workspace; valid import preserves secrets server-side only.
    assert!(mcp_import_route(
        &data_dir,
        &json!({"scope": "project", "workspace": other.to_string_lossy(), "config": {"mcpServers": {"bad": {"command": "x"}}}}),
    )
    .is_err());
    assert!(
        mcp_import_route(&data_dir, &json!({"scope": "global", "config": "not-json"})).is_err()
    );
    let imp: Value = parse(
        &mcp_import_route(
            &data_dir,
            &json!({
                "scope": "global",
                "config": "{\"mcpServers\":{\"impsrv\":{\"command\":\"python3\",\"env\":{\"IMP_TOKEN\":\"imp-secret\"}}}}"
            }),
        )
        .unwrap(),
    );
    assert_eq!(imp["imported"], json!(["impsrv"]));
    let imp2: Value = parse(
        &mcp_import_route(
            &data_dir,
            &json!({
                "scope": "global",
                "config": {"mcpServers": {"impsrv": {"command": "changed"}, "impsrv2": {"command": "python3"}}}
            }),
        )
        .unwrap(),
    );
    assert_eq!(imp2["imported"], json!(["impsrv2"]));
    assert_eq!(imp2["skipped"], json!(["impsrv"]));
    let listed = mcp_servers_route(&data_dir, &json!({})).unwrap();
    assert!(!listed.contains("imp-secret"));
    mcp_delete_route(&data_dir, &json!({"name": "impsrv", "scope": "global"})).unwrap();
    mcp_delete_route(&data_dir, &json!({"name": "impsrv2", "scope": "global"})).unwrap();

    // Project scope with opened workspace writes <root>/.mcp.json.
    mcp_save_route(
        &data_dir,
        &json!({
            "name": "gsrv", "scope": "project", "workspace": root.to_string_lossy(),
            "command": "python3", "args": ["override.py"], "enabled": false
        }),
    )
    .unwrap();
    mcp_save_route(
        &data_dir,
        &json!({
            "name": "psrv", "scope": "project", "workspace": root.to_string_lossy(),
            "command": "python3", "args": ["p.py"]
        }),
    )
    .unwrap();
    assert!(root.join(".mcp.json").exists());

    let list: Value = parse(&mcp_servers_route(&data_dir, &json!({})).unwrap());
    let arr = list["servers"].as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["name"], "gsrv");
    assert_eq!(arr[0]["source"], "project");
    assert_eq!(arr[0]["enabled"], false);
    assert_eq!(arr[1]["name"], "psrv");

    // Toggling global gsrv doesn't beat project's enabled:false override.
    mcp_toggle_route(
        &data_dir,
        &json!({"name": "gsrv", "scope": "global", "enabled": false}),
    )
    .unwrap();
    assert!(mcp_toggle_route(
        &data_dir,
        &json!({"name": "gsrv", "scope": "global", "enabled": true})
    )
    .is_ok());
    let list: Value = parse(&mcp_servers_route(&data_dir, &json!({})).unwrap());
    assert_eq!(list["servers"][0]["enabled"], false);
    assert!(mcp_toggle_route(
        &data_dir,
        &json!({"name": "missing", "scope": "global", "enabled": true})
    )
    .is_err());

    // Probe ad-hoc command and saved server entry.
    let fake_script = root.join("fake_probe.py");
    fs::write(&fake_script, FAKE_PROBE_SERVER).unwrap();
    let script_str = fake_script.to_string_lossy().to_string();

    let probed: Value = parse(
        &mcp_test_route(
            &data_dir,
            &json!({"command": "python3", "args": [script_str], "workspace": root.to_string_lossy()}),
        )
        .unwrap(),
    );
    assert_eq!(probed["ok"], true);
    assert_eq!(probed["toolCount"], 1);
    assert_eq!(probed["tools"], json!(["ping_tool"]));

    // Save real probe spec globally and probe by name without workspace (root falls back to current project).
    mcp_save_route(
        &data_dir,
        &json!({
            "name": "probesrv", "scope": "global", "command": "python3", "args": [script_str],
            "env": {"PROBE_ENV": "1"}
        }),
    )
    .unwrap();
    let probed_saved: Value =
        parse(&mcp_test_route(&data_dir, &json!({"name": "probesrv", "scope": "global"})).unwrap());
    assert_eq!(probed_saved["ok"], true);
    assert_eq!(probed_saved["tools"], json!(["ping_tool"]));

    assert!(mcp_test_route(&data_dir, &json!({"name": "missing", "scope": "global"})).is_err());
    assert!(mcp_test_route(
        &data_dir,
        &json!({"command": "/nonexistent/mcp-binary-abc", "workspace": root.to_string_lossy()})
    )
    .is_err());

    // Delete from project scope then global.
    let del: Value = parse(
        &mcp_delete_route(
            &data_dir,
            &json!({"name": "gsrv", "scope": "project", "workspace": root.to_string_lossy()}),
        )
        .unwrap(),
    );
    assert_eq!(del["deleted"], true);
    let del: Value =
        parse(&mcp_delete_route(&data_dir, &json!({"name": "gsrv", "scope": "global"})).unwrap());
    assert_eq!(del["deleted"], true);
    let del: Value =
        parse(&mcp_delete_route(&data_dir, &json!({"name": "gsrv", "scope": "global"})).unwrap());
    assert_eq!(del["deleted"], false);

    let list: Value = parse(&mcp_servers_route(&data_dir, &json!({})).unwrap());
    assert!(list["servers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["name"] != "gsrv"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn context_index_stats_canonical_scope_and_purge() {
    let base = temp_base("ctx-stats");
    let root = base.join("project");
    let data_dir = base.join("data");
    fs::create_dir_all(&root).unwrap();

    // Empty project list → hasProject false without errors.
    let empty_data = base.join("data-empty");
    forge_for(&empty_data).unwrap();
    let empty: Value = parse(&context_index_stats_route(&empty_data, &json!({})).unwrap());
    assert_eq!(empty["ok"], true);
    assert_eq!(empty["hasProject"], false);
    assert_eq!(empty["projectName"], Value::Null);
    assert_eq!(empty["root"], Value::Null);
    assert_eq!(empty["sourceCount"], 0);
    assert_eq!(empty["purgedSources"], 0);

    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let mut settings = load_ui_settings(&data_dir);
    settings.project_id = Some(project.id.to_string());
    save_ui_settings(&data_dir, &settings).unwrap();

    let canonical_root = fs::canonicalize(&project.root).unwrap();
    let scope = canonical_root.to_string_lossy().into_owned();

    // Two sources in this project's canonical scope, one in an unrelated scope.
    forge
        .storage
        .insert_context_source(
            &scope,
            "cmd-1",
            "command",
            1200,
            300,
            &[(1, "hello world".to_string()), (4, "chunk two".to_string())],
        )
        .unwrap();
    forge
        .storage
        .insert_context_source(
            &scope,
            "cmd-2",
            "command",
            600,
            150,
            &[(1, "third chunk".to_string())],
        )
        .unwrap();
    forge
        .storage
        .insert_context_source(
            "/unrelated/scope",
            "other",
            "command",
            999,
            10,
            &[(1, "other".to_string())],
        )
        .unwrap();

    // Default project comes from ui-settings project_id (no projectId param).
    let stats: Value = parse(&context_index_stats_route(&data_dir, &json!({})).unwrap());
    assert_eq!(stats["hasProject"], true);
    assert_eq!(stats["projectName"], project.name);
    assert_eq!(stats["root"], project.root);
    assert_eq!(stats["sourceCount"], 2);
    assert_eq!(stats["chunkCount"], 3);
    assert_eq!(stats["indexedBytes"], 1800);
    assert_eq!(stats["returnedBytes"], 450);
    assert_eq!(stats["purgedSources"], 0);

    // Purge only clears this project's canonical scope.
    let purged: Value = parse(
        &context_index_stats_route(
            &data_dir,
            &json!({"projectId": project.id.to_string(), "purge": true}),
        )
        .unwrap(),
    );
    assert_eq!(purged["purgedSources"], 2);
    assert_eq!(purged["sourceCount"], 0);
    assert_eq!(purged["chunkCount"], 0);
    assert_eq!(purged["indexedBytes"], 0);
    assert_eq!(
        forge
            .storage
            .context_stats("/unrelated/scope")
            .unwrap()
            .source_count,
        1
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn system_info_reports_sizes_and_runtime_fields() {
    let base = temp_base("sysinfo");
    let data_dir = base.join("data");
    fs::create_dir_all(data_dir.join("sessions").join("nested")).unwrap();
    fs::create_dir_all(data_dir.join("attachments")).unwrap();
    fs::write(data_dir.join("sessions").join("a.json"), vec![b'a'; 100]).unwrap();
    fs::write(
        data_dir.join("sessions").join("nested").join("b.json"),
        vec![b'b'; 50],
    )
    .unwrap();
    fs::write(data_dir.join("attachments").join("c.bin"), vec![b'c'; 25]).unwrap();
    fs::write(base.join("outside-secret-big.bin"), vec![b'd'; 5000]).unwrap();
    // Symlink to outside file must not be followed.
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        base.join("outside-secret-big.bin"),
        data_dir.join("sessions").join("link.json"),
    )
    .unwrap();

    let _forge = forge_for(&data_dir).unwrap();

    let info: Value = parse(&system_info_route(&data_dir, &json!({})).unwrap());
    assert_eq!(info["dataDir"], data_dir.to_string_lossy().as_ref());
    assert_eq!(
        info["piDir"],
        forge_pi_dir(&data_dir).to_string_lossy().as_ref()
    );
    assert_eq!(
        info["uiSettingsPath"],
        data_dir.join("ui-settings.json").to_string_lossy().as_ref()
    );
    assert_eq!(
        info["mcpGlobalPath"],
        data_dir.join("mcp.json").to_string_lossy().as_ref()
    );
    assert_eq!(info["dirSizes"]["sessions"], 150);
    assert_eq!(info["dirSizes"]["attachments"], 25);
    assert_eq!(info["dirSizes"]["checkpoints"], 0);
    assert_eq!(info["dirSizes"]["objects"], 0);
    assert_eq!(info["dirSizes"]["exports"], 0);
    assert!(info["dbBytes"].as_u64().unwrap() > 0);
    assert!(info["runtimeDir"].is_string());
    assert!(info["piRuntimePath"]
        .as_str()
        .unwrap()
        .ends_with("runtime/pi/dist/main.js"));
    assert!(info["piRuntimeOk"].is_boolean());
    assert!(info["nodeOk"].is_boolean());
    assert!(info["nodeDetail"].is_string());
    if info["nodeOk"] == true {
        assert!(info["nodeDetail"].as_str().unwrap().starts_with('v'));
    }
    assert!(info["layerfsOk"].is_boolean());
    assert!(info["layerfsDetail"].is_string());
    assert!(info["modelCount"].is_u64());
    assert!(info["providerCount"].is_u64());
    assert!(info["configuredProviderCount"].is_u64());
    assert!(info.get("modelConfigError").is_some());

    let _ = fs::remove_dir_all(&base);
}
