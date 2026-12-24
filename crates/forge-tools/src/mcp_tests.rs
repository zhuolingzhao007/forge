use super::*;

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forge-mcp-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
    forge_protocol::tools::ToolExecuteParams {
        session_id: "s".into(),
        invocation_id: "i".into(),
        tool_call_id: "c".into(),
        name: name.into(),
        arguments: args,
    }
}

const FAKE_SERVER: &str = r#"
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
        send({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{},"resources":{}},"serverInfo":{"name":"fake","version":"1"}}})
    elif method == "tools/list":
        send({"jsonrpc":"2.0","id":mid,"result":{"tools":[{"name":"echo","description":"echo text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}})
    elif method == "tools/call":
        name = req["params"].get("name")
        args = req["params"].get("arguments", {})
        if name == "echo":
            send({"jsonrpc":"2.0","id":mid,"result":{"content":[{"type":"text","text":"echo:" + str(args.get("text", ""))}]}})
        else:
            send({"jsonrpc":"2.0","id":mid,"result":{"isError":True,"content":[{"type":"text","text":"unknown tool"}]}})
    elif method == "resources/list":
        send({"jsonrpc":"2.0","id":mid,"result":{"resources":[{"uri":"mem://note","name":"note","description":"demo","mimeType":"text/plain"}]}})
    elif method == "resources/read":
        send({"jsonrpc":"2.0","id":mid,"result":{"contents":[{"uri":"mem://note","mimeType":"text/plain","text":"resource body"}]}})
    else:
        send({"jsonrpc":"2.0","id":mid,"error":{"code":-32601,"message":"method not found"}})
"#;

#[tokio::test]
async fn mcp_stdio_tools_and_resources_roundtrip() {
    let root = temp_root("stdio");
    std::fs::write(root.join("server.py"), FAKE_SERVER).unwrap();
    std::fs::write(
        root.join(".mcp.json"),
        json!({"mcpServers": {"fake": {"command": "python3", "args": ["server.py"]}}}).to_string(),
    )
    .unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();

    let tools = gateway.execute(params("mcp_list_tools", json!({}))).await;
    assert!(tools.success, "{:?}", tools.error);
    assert!(tools.content[0].text.contains("echo"));
    assert_eq!(tools.metadata["servers"][0]["server"], "fake");
    assert_eq!(tools.metadata["servers"][0]["tools"][0]["name"], "echo");

    let called = gateway
        .execute(params(
            "mcp_call",
            json!({"server": "fake", "tool": "echo", "arguments": {"text": "hi"}}),
        ))
        .await;
    assert!(called.success, "{:?}", called.error);
    assert_eq!(called.content[0].text, "echo:hi");

    let failed = gateway
        .execute(params(
            "mcp_call",
            json!({"server": "fake", "tool": "nope"}),
        ))
        .await;
    assert!(!failed.success);
    assert_eq!(failed.error.unwrap().code, "MCP_TOOL_ERROR");

    let resources = gateway
        .execute(params("mcp_list_resources", json!({})))
        .await;
    assert!(resources.success, "{:?}", resources.error);
    assert!(resources.content[0].text.contains("mem://note"));
    assert_eq!(resources.metadata["resources"][0]["server"], "fake");

    let read = gateway
        .execute(params(
            "mcp_read_resource",
            json!({"server": "fake", "uri": "mem://note"}),
        ))
        .await;
    assert!(read.success, "{:?}", read.error);
    assert_eq!(read.content[0].text, "resource body");
    assert_eq!(read.metadata["contents"], 1);

    let unknown = gateway
        .execute(params(
            "mcp_call",
            json!({"server": "missing", "tool": "echo"}),
        ))
        .await;
    assert!(!unknown.success);
    assert_eq!(unknown.error.unwrap().code, "MCP_ERROR");

    let denied_gateway = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
    let denied = denied_gateway
        .execute(params(
            "mcp_call",
            json!({"server": "fake", "tool": "echo", "arguments": {"text": "x"}}),
        ))
        .await;
    assert!(!denied.success);
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");

    let servers = mcp::configured_servers(&root, None).unwrap();
    assert_eq!(servers[0]["name"], "fake");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mcp_config_validation_rejects_missing_command_and_bad_json() {
    let root = temp_root("config");
    std::fs::write(root.join(".mcp.json"), "{not json").unwrap();
    assert!(mcp::configured_servers(&root, None).is_err());
    std::fs::write(
        root.join(".mcp.json"),
        json!({"mcpServers": {"x": {"args": ["a"]}}}).to_string(),
    )
    .unwrap();
    assert!(mcp::configured_servers(&root, None).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn import_mcp_servers_validates_atomically_and_respects_overwrite() {
    let root = temp_root("import");
    let file = root.join("mcp.json");
    std::fs::write(
        &file,
        r#"{"otherKey":1,"mcpServers":{"a":{"command":"old-cmd","enabled":true}}}"#,
    )
    .unwrap();

    // Wrapped payload: existing "a" skipped by default, "b" imported, unrelated root key kept.
    let res = mcp::import_mcp_servers(
        &file,
        &json!({"mcpServers": {"a": {"command": "new-cmd"}, "b": {"command": " npx ", "args": ["-y", "pkg"], "env": {"K": "V"}}}}),
        false,
    )
    .unwrap();
    assert_eq!(res["imported"], json!(["b"]));
    assert_eq!(res["skipped"], json!(["a"]));
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["otherKey"], json!(1));
    assert_eq!(saved["mcpServers"]["a"]["command"], "old-cmd");
    assert_eq!(saved["mcpServers"]["b"]["command"], "npx");
    assert_eq!(saved["mcpServers"]["b"]["env"]["K"], "V");

    // Bare map + overwrite replaces "a".
    let res = mcp::import_mcp_servers(&file, &json!({"a": {"command": "bare-cmd"}}), true).unwrap();
    assert_eq!(res["imported"], json!(["a"]));
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["mcpServers"]["a"]["command"], "bare-cmd");

    // Remote url-only config fails with a clear stdio-only message and writes nothing.
    let before = std::fs::read_to_string(&file).unwrap();
    let err = mcp::import_mcp_servers(
        &file,
        &json!({"ok1": {"command": "fine"}, "remote": {"url": "https://example.com/mcp"}}),
        true,
    )
    .unwrap_err();
    assert!(err.contains("stdio") && err.contains("remote"), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    assert!(mcp::import_mcp_servers(&file, &json!({}), false).is_err());
    assert!(mcp::import_mcp_servers(&file, &json!({"a/b": {"command": "x"}}), false).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn mcp_gateway_reloads_config_changes_and_retries_failed_spawn() {
    let root = temp_root("reload");
    std::fs::write(root.join("server.py"), FAKE_SERVER).unwrap();
    let global_dir = root.join("global");
    std::fs::create_dir_all(&global_dir).unwrap();
    std::fs::write(
        global_dir.join("mcp.json"),
        json!({"mcpServers": {"gsrv": {"command": "python3", "args": ["later.py"]}}}).to_string(),
    )
    .unwrap();

    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_mcp_dir(global_dir.clone());

    // Script does not exist yet -> spawn fails; error must not be cached permanently.
    let first = gateway
        .mcp_list_tools(json!({"server": "gsrv"}))
        .unwrap_or_else(|_| panic!("first probe call failed"));
    assert!(first.metadata["errors"].as_array().unwrap().len() == 1);

    std::fs::write(root.join("later.py"), FAKE_SERVER).unwrap();
    let second = gateway
        .mcp_list_tools(json!({"server": "gsrv"}))
        .unwrap_or_else(|_| panic!("second probe call failed"));
    assert_eq!(
        second.metadata["errors"],
        json!([]),
        "{:?}",
        second.metadata
    );
    assert!(second.content[0].text.contains("gsrv"));

    // Toggling enabled=false in global mcp.json takes effect on the SAME gateway.
    std::fs::write(
        global_dir.join("mcp.json"),
        json!({"mcpServers": {"gsrv": {"command": "python3", "args": ["later.py"], "enabled": false}}}).to_string(),
    )
    .unwrap();
    let disabled = gateway
        .mcp_list_tools(json!({}))
        .unwrap_or_else(|_| panic!("disabled list failed"));
    assert!(disabled.content[0]
        .text
        .contains("No MCP servers configured"));
    assert!(gateway.mcp_list_tools(json!({"server": "gsrv"})).is_err());

    // Re-enabling spawns cleanly again.
    std::fs::write(
        global_dir.join("mcp.json"),
        json!({"mcpServers": {"gsrv": {"command": "python3", "args": ["later.py"]}}}).to_string(),
    )
    .unwrap();
    let reenabled = gateway
        .mcp_list_tools(json!({"server": "gsrv"}))
        .unwrap_or_else(|_| panic!("reenabled list failed"));
    assert!(reenabled.content[0].text.contains("echo"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mcp_list_with_meta_merges_and_hides_env_values() {
    let base = temp_root("meta");
    let global_dir = base.join("global");
    let proj_dir = base.join("project");
    std::fs::create_dir_all(&global_dir).unwrap();
    std::fs::create_dir_all(&proj_dir).unwrap();
    std::fs::write(
        global_dir.join("mcp.json"),
        json!({
            "mcpServers": {
                "alpha": {"command": "python3", "args": ["a.py"], "env": {"G_TOKEN": "global-secret"}},
                "beta": {"command": "python3", "args": ["b.py"], "env": {"Z_KEY": "z-secret", "A_KEY": "a-secret"}, "enabled": false},
                "only-global": {"command": "python3"}
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        proj_dir.join(".mcp.json"),
        json!({
            "mcpServers": {
                "alpha": {"command": "python3", "args": ["override.py"], "enabled": false}
            }
        })
        .to_string(),
    )
    .unwrap();

    let list = list_servers_with_meta(&proj_dir, Some(&global_dir)).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["name"], "alpha");
    assert_eq!(list[0]["source"], "project");
    assert_eq!(list[0]["enabled"], false);
    assert_eq!(list[0]["args"], json!(["override.py"]));
    assert_eq!(list[0]["envKeys"], json!([]));
    assert!(list[0]["file"].as_str().unwrap().ends_with(".mcp.json"));
    assert!(Path::new(list[0]["file"].as_str().unwrap()).is_absolute());

    assert_eq!(list[1]["name"], "beta");
    assert_eq!(list[1]["source"], "global");
    assert_eq!(list[1]["enabled"], false);
    assert_eq!(list[1]["envKeys"], json!(["A_KEY", "Z_KEY"]));
    assert_eq!(list[2]["name"], "only-global");
    assert_eq!(list[2]["source"], "global");
    assert_eq!(list[2]["enabled"], true);

    let serialized = serde_json::to_string(&list).unwrap();
    for secret in ["global-secret", "z-secret", "a-secret"] {
        assert!(
            !serialized.contains(secret),
            "env value leaked in {serialized}"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn mcp_upsert_delete_toggle_preserve_fields_and_reject_corrupt() {
    let base = temp_root("crud");
    let file = base.join("nested").join("mcp.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        json!({
            "customTop": {"keep": 42},
            "mcpServers": {
                "srv": {
                    "command": "old-cmd",
                    "args": ["old"],
                    "env": {"TOKEN": "top-secret-token"},
                    "enabled": false,
                    "customField": "untouched"
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    // preserveEnv keeps the existing env map even when incoming env is omitted or present.
    upsert_mcp_server(
        &file,
        "srv",
        &json!({"command": "python3", "args": ["srv.py"], "enabled": true, "preserveEnv": true}),
    )
    .unwrap();
    upsert_mcp_server(&file, "srv", &json!({"command": "python3", "args": ["srv.py"], "preserveEnv": true, "env": {"OTHER": "x"}})).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.ends_with('\n'));
    let saved: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(saved["customTop"]["keep"], 42);
    assert_eq!(saved["mcpServers"]["srv"]["customField"], "untouched");
    assert_eq!(
        saved["mcpServers"]["srv"]["env"],
        json!({"TOKEN": "top-secret-token"})
    );
    assert_eq!(saved["mcpServers"]["srv"]["command"], "python3");
    assert_eq!(saved["mcpServers"]["srv"]["args"], json!(["srv.py"]));
    assert_eq!(saved["mcpServers"]["srv"]["enabled"], true);

    // Explicit env replaces old env; empty env omits the key.
    upsert_mcp_server(
        &file,
        "srv",
        &json!({"command": "python3", "env": {"NEW": "value"}}),
    )
    .unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["mcpServers"]["srv"]["env"], json!({"NEW": "value"}));

    upsert_mcp_server(&file, "srv", &json!({"command": "python3", "env": {}})).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert!(saved["mcpServers"]["srv"].get("env").is_none());

    // preserveEnv with no existing env and no incoming env also omits env.
    upsert_mcp_server(
        &file,
        "srv",
        &json!({"command": "python3", "preserveEnv": true}),
    )
    .unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert!(saved["mcpServers"]["srv"].get("env").is_none());

    // New entry created in fresh file without mcpServers parent directory pre-existing.
    let fresh = base.join("brand-new").join("mcp.json");
    upsert_mcp_server(
        &fresh,
        "new-srv",
        &json!({"command": "npx", "args": ["-y", "pkg"]}),
    )
    .unwrap();
    let fresh_val: Value = serde_json::from_str(&std::fs::read_to_string(&fresh).unwrap()).unwrap();
    assert_eq!(fresh_val["mcpServers"]["new-srv"]["enabled"], true);
    assert_eq!(
        fresh_val["mcpServers"]["new-srv"]["args"],
        json!(["-y", "pkg"])
    );

    // Toggle enabled preserves unknown fields and errors on missing entry.
    set_mcp_server_enabled(&file, "srv", false).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["mcpServers"]["srv"]["enabled"], false);
    assert_eq!(saved["mcpServers"]["srv"]["customField"], "untouched");
    let missing_err = set_mcp_server_enabled(&file, "nope", true).unwrap_err();
    assert!(missing_err.contains("不存在于"), "{missing_err}");

    // Name & command validation.
    for bad_name in ["", "has space", "a/b", "a\\b", &"x".repeat(65)] {
        assert!(
            upsert_mcp_server(&file, bad_name, &json!({"command": "ok"})).is_err(),
            "accepted {bad_name:?}"
        );
    }
    assert!(upsert_mcp_server(&file, "ok", &json!({"args": ["a"]})).is_err());
    assert!(upsert_mcp_server(&file, "ok", &json!({"command": "  "})).is_err());
    assert!(
        upsert_mcp_server(&file, "ok", &json!({"command": "ok", "args": "not-array"})).is_err()
    );

    // Delete removes once and is idempotent.
    assert!(delete_mcp_server(&file, "srv").unwrap());
    assert!(!delete_mcp_server(&file, "srv").unwrap());
    assert!(!delete_mcp_server(&base.join("missing.json"), "srv").unwrap());

    // Corrupt or wrong-shape files are rejected and left untouched.
    let corrupt = base.join("corrupt.json");
    std::fs::write(&corrupt, "{not valid json").unwrap();
    assert!(upsert_mcp_server(&corrupt, "x", &json!({"command": "ok"})).is_err());
    assert!(delete_mcp_server(&corrupt, "x").is_err());
    assert!(set_mcp_server_enabled(&corrupt, "x", false).is_err());
    assert_eq!(
        std::fs::read_to_string(&corrupt).unwrap(),
        "{not valid json"
    );

    let wrong_shape = base.join("wrong-shape.json");
    std::fs::write(&wrong_shape, r#"{"mcpServers": []}"#).unwrap();
    assert!(upsert_mcp_server(&wrong_shape, "x", &json!({"command": "ok"})).is_err());
    assert!(set_mcp_server_enabled(&wrong_shape, "x", false).is_err());
    assert_eq!(
        std::fs::read_to_string(&wrong_shape).unwrap(),
        r#"{"mcpServers": []}"#
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn mcp_runtime_skips_disabled_and_project_overrides_global() {
    let base = temp_root("disabled");
    let global_dir = base.join("global");
    let root = base.join("project");
    std::fs::create_dir_all(&global_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("server.py"), FAKE_SERVER).unwrap();
    std::fs::write(
        global_dir.join("mcp.json"),
        json!({
            "mcpServers": {
                "keep": {"command": "python3", "args": ["server.py"]},
                "global-off": {"command": "python3", "args": ["server.py"], "enabled": false},
                "shared": {"command": "python3", "args": ["server.py"]},
                "stubbed": {"command": "python3", "args": ["server.py"]}
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join(".mcp.json"),
        json!({
            "mcpServers": {
                "shared": {"command": "python3", "args": ["server.py"], "enabled": false},
                "stubbed": {"enabled": false}
            }
        })
        .to_string(),
    )
    .unwrap();

    let configured = configured_servers(&root, Some(&global_dir)).unwrap();
    assert_eq!(configured.len(), 1);
    assert_eq!(
        configured[0],
        json!({"name": "keep", "command": "python3", "args": ["server.py"]})
    );

    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_mcp_dir(global_dir.clone());
    let list = gateway
        .mcp_list_tools(json!({}))
        .unwrap_or_else(|_| panic!("mcp_list_tools failed"));
    assert_eq!(list.metadata["servers"].as_array().unwrap().len(), 1);
    assert_eq!(list.metadata["servers"][0]["server"], "keep");

    assert!(gateway.mcp_list_tools(json!({"server": "shared"})).is_err());
    assert!(gateway
        .mcp_list_tools(json!({"server": "stubbed"}))
        .is_err());
    assert!(gateway
        .mcp_call(json!({"server": "shared", "tool": "echo", "arguments": {}}))
        .await
        .is_err());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn mcp_probe_server_lists_tools_and_rejects_bad_command() {
    let root = temp_root("probe");
    std::fs::write(root.join("server.py"), FAKE_SERVER).unwrap();

    let out = probe_mcp_server(
        "python3",
        &["server.py".to_string()],
        &BTreeMap::new(),
        &root,
    )
    .unwrap();
    assert_eq!(out["ok"], true);
    assert_eq!(out["toolCount"], 1);
    assert_eq!(out["tools"], json!(["echo"]));

    let started = Instant::now();
    assert!(probe_mcp_server(
        "/nonexistent/forge-mcp-binary-xyz",
        &[],
        &BTreeMap::new(),
        &root
    )
    .is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(probe_mcp_server("   ", &[], &BTreeMap::new(), &root).is_err());
    assert!(probe_mcp_server(
        "python3",
        &[],
        &BTreeMap::new(),
        &root.join("does-not-exist")
    )
    .is_err());

    let _ = std::fs::remove_dir_all(&root);
}
