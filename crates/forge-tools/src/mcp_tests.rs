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
        .execute(params("mcp_call", json!({"server": "fake", "tool": "echo", "arguments": {"text": "hi"}})))
        .await;
    assert!(called.success, "{:?}", called.error);
    assert_eq!(called.content[0].text, "echo:hi");

    let failed = gateway
        .execute(params("mcp_call", json!({"server": "fake", "tool": "nope"})))
        .await;
    assert!(!failed.success);
    assert_eq!(failed.error.unwrap().code, "MCP_TOOL_ERROR");

    let resources = gateway.execute(params("mcp_list_resources", json!({}))).await;
    assert!(resources.success, "{:?}", resources.error);
    assert!(resources.content[0].text.contains("mem://note"));
    assert_eq!(resources.metadata["resources"][0]["server"], "fake");

    let read = gateway
        .execute(params("mcp_read_resource", json!({"server": "fake", "uri": "mem://note"})))
        .await;
    assert!(read.success, "{:?}", read.error);
    assert_eq!(read.content[0].text, "resource body");
    assert_eq!(read.metadata["contents"], 1);

    let unknown = gateway
        .execute(params("mcp_call", json!({"server": "missing", "tool": "echo"})))
        .await;
    assert!(!unknown.success);
    assert_eq!(unknown.error.unwrap().code, "MCP_ERROR");

    let denied_gateway = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
    let denied = denied_gateway
        .execute(params("mcp_call", json!({"server": "fake", "tool": "echo", "arguments": {"text": "x"}})))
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
    std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"x": {"args": ["a"]}}}).to_string()).unwrap();
    assert!(mcp::configured_servers(&root, None).is_err());
    let _ = std::fs::remove_dir_all(&root);
}
