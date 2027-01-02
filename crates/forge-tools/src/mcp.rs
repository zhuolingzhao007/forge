//! Minimal stdio MCP client: discovers configured servers from the project
//! `.mcp.json` and `<data_dir>/mcp.json`, and exposes list/call/read tools.

use super::*;

mod config;

pub use config::{
    delete_mcp_server, import_mcp_servers, list_servers_with_meta, set_mcp_server_enabled,
    upsert_mcp_server,
};
use config::{McpServerConfig, file_fingerprint_part, load_config_file};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const INIT_TIMEOUT: Duration = Duration::from_secs(20);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_OUTPUT_CHARS: usize = 16_000;

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
}

impl McpClient {
    fn spawn(config: &McpServerConfig, root: &Path) -> Result<Self, String> {
        Self::spawn_with_timeout(config, root, INIT_TIMEOUT)
    }

    fn spawn_with_timeout(
        config: &McpServerConfig,
        root: &Path,
        init_timeout: Duration,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(&config.command);
        cmd.args(&config.args).current_dir(root);
        for (key, value) in &config.env {
            cmd.env(key, value);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动 MCP server {}: {e}", config.name))?;
        let stdin = child.stdin.take().ok_or("MCP stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("MCP stdout unavailable")?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let mut client = Self {
            child,
            stdin,
            lines: rx,
            next_id: 1,
        };
        let _ = client.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "forge", "version": env!("CARGO_PKG_VERSION")}
            }),
            init_timeout,
        )?;
        client.notify("notifications/initialized", json!({}))?;
        Ok(client)
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let line = serde_json::to_string(&message).map_err(|e| e.to_string())?;
        writeln!(self.stdin, "{line}").map_err(|e| format!("MCP write failed: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("MCP flush failed: {e}"))
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let line = serde_json::to_string(&message).map_err(|e| e.to_string())?;
        writeln!(self.stdin, "{line}").map_err(|e| format!("MCP write failed: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("MCP flush failed: {e}"))?;
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("MCP request timed out: {method}"));
            }
            let msg = self
                .lines
                .recv_timeout(deadline - now)
                .map_err(|_| format!("MCP request timed out: {method}"))?;
            let Ok(value) = serde_json::from_str::<Value>(&msg) else {
                continue;
            };
            if value.get("id").and_then(|v| v.as_u64()) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                let code = error.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
                let text = error
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("MCP error");
                return Err(format!("MCP error {code}: {text}"));
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(crate) struct McpRuntime {
    config_fingerprint: Option<String>,
    configs: Vec<McpServerConfig>,
    load_error: Option<String>,
    clients: HashMap<String, McpClient>,
}

impl McpRuntime {
    fn load(&mut self, root: &Path, data_dir: Option<&Path>) {
        let mut fingerprint = String::new();
        if let Some(dir) = data_dir {
            fingerprint.push_str(&file_fingerprint_part(&dir.join("mcp.json")));
        }
        fingerprint.push_str("\n---\n");
        fingerprint.push_str(&file_fingerprint_part(&root.join(".mcp.json")));
        if self.config_fingerprint.as_deref() == Some(fingerprint.as_str()) {
            return;
        }
        // Config changed on disk: drop cached clients (killing child processes) and
        // reload so toggles/edits made in Settings apply to live gateways.
        self.clients.clear();
        self.load_error = None;
        let mut by_name: BTreeMap<String, McpServerConfig> = BTreeMap::new();
        let mut sources: Vec<PathBuf> = Vec::new();
        if let Some(dir) = data_dir {
            sources.push(dir.join("mcp.json"));
        }
        sources.push(root.join(".mcp.json"));
        for path in sources {
            match load_config_file(&path) {
                Ok(configs) => {
                    for config in configs {
                        by_name.insert(config.name.clone(), config);
                    }
                }
                Err(error) => {
                    self.load_error = Some(error);
                    break;
                }
            }
        }
        by_name.retain(|_, c| c.enabled);
        self.configs = by_name.into_values().collect();
        self.config_fingerprint = Some(fingerprint);
    }

    fn ensure_client(
        &mut self,
        name: &str,
        root: &Path,
        data_dir: Option<&Path>,
    ) -> Result<&mut McpClient, String> {
        self.load(root, data_dir);
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        if !self.configs.iter().any(|c| c.name == name) {
            let known: Vec<&str> = self.configs.iter().map(|c| c.name.as_str()).collect();
            return Err(format!(
                "unknown MCP server: {name} (configured: {})",
                if known.is_empty() {
                    "none".to_string()
                } else {
                    known.join(", ")
                }
            ));
        }
        if !self.clients.contains_key(name) {
            let config = self
                .configs
                .iter()
                .find(|c| c.name == name)
                .unwrap()
                .clone();
            let client = McpClient::spawn(&config, root)?;
            self.clients.insert(name.to_string(), client);
        }
        Ok(self.clients.get_mut(name).unwrap())
    }

    fn server_names(
        &mut self,
        root: &Path,
        data_dir: Option<&Path>,
        filter: Option<&str>,
    ) -> Result<Vec<String>, String> {
        self.load(root, data_dir);
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        if let Some(name) = filter {
            if !self.configs.iter().any(|c| c.name == name) {
                return Err(format!("unknown MCP server: {name}"));
            }
            return Ok(vec![name.to_string()]);
        }
        Ok(self.configs.iter().map(|c| c.name.clone()).collect())
    }
}

/// Starts an MCP stdio server briefly to verify connectivity and list tool names.
pub fn probe_mcp_server(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    root: &Path,
) -> Result<Value, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("MCP server command 不能为空".into());
    }
    if !root.is_dir() {
        return Err(format!("MCP 工作目录不存在: {}", root.display()));
    }
    let config = McpServerConfig {
        name: "probe".to_string(),
        command: command.to_string(),
        args: args.to_vec(),
        env: env.clone(),
        enabled: true,
    };
    let timeout = Duration::from_secs(12);
    let mut client = McpClient::spawn_with_timeout(&config, root, timeout)?;
    let result = client.request("tools/list", json!({}), timeout)?;
    let names: Vec<String> = result
        .get("tools")
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|tool| {
                    tool.get("name")
                        .and_then(|n| n.as_str())
                        .map(str::to_string)
                })
                .take(100)
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({"ok": true, "toolCount": names.len(), "tools": names}))
}

/// Read-only summary of configured MCP servers for the settings/status UI.
pub fn configured_servers(root: &Path, data_dir: Option<&Path>) -> Result<Vec<Value>, String> {
    let mut runtime = McpRuntime::default();
    runtime.load(root, data_dir);
    if let Some(error) = runtime.load_error {
        return Err(error);
    }
    Ok(runtime
        .configs
        .iter()
        .map(|c| json!({"name": c.name, "command": c.command, "args": c.args}))
        .collect())
}

pub(crate) struct McpOutput {
    pub text: String,
    pub metadata: Value,
    pub is_error: bool,
}

fn cap_text(text: &str) -> (String, bool) {
    if text.chars().count() <= MAX_OUTPUT_CHARS {
        (text.to_string(), false)
    } else {
        (text.chars().take(MAX_OUTPUT_CHARS).collect(), true)
    }
}

fn render_tool_content(content: &[Value]) -> Vec<String> {
    let mut parts = Vec::new();
    for item in content {
        match item.get("type").and_then(|v| v.as_str()) {
            Some("text") => {
                if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                    parts.push(text.to_string());
                }
            }
            Some("image") => {
                let mime = item
                    .get("mimeType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("image");
                let size = item
                    .get("data")
                    .and_then(|v| v.as_str())
                    .map(str::len)
                    .unwrap_or(0);
                parts.push(format!("[image {mime}, {size} base64 chars]"));
            }
            Some("resource") => {
                if let Some(resource) = item.get("resource") {
                    let uri = resource.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(text) = resource.get("text").and_then(|v| v.as_str()) {
                        parts.push(format!("[resource {uri}]\n{text}"));
                    } else {
                        let mime = resource
                            .get("mimeType")
                            .and_then(|v| v.as_str())
                            .unwrap_or("binary");
                        parts.push(format!("[resource {uri} ({mime})]"));
                    }
                }
            }
            other => parts.push(format!("[content type {}]", other.unwrap_or("unknown"))),
        }
    }
    parts
}

impl ToolGateway {
    fn mcp_data_dir(&self) -> Option<&Path> {
        self.mcp_dir.as_deref()
    }

    pub(crate) fn mcp_list_tools(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let filter = args
            .get("server")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut runtime = self
            .mcp
            .lock()
            .map_err(|_| ToolFailure::new("MCP_ERROR", "MCP state lock poisoned"))?;
        let names = runtime
            .server_names(&self.root, self.mcp_data_dir(), filter)
            .map_err(|e| ToolFailure::new("MCP_ERROR", e))?;
        if names.is_empty() {
            return Ok(ToolExecuteResult::text(
                "No MCP servers configured. Add mcpServers to .mcp.json in the project root or mcp.json in the Forge data directory.",
                json!({"servers": [], "errors": []}),
            ));
        }
        let mut text_lines: Vec<String> = Vec::new();
        let mut servers: Vec<Value> = Vec::new();
        let mut errors: Vec<Value> = Vec::new();
        for name in names {
            let client = match runtime.ensure_client(&name, &self.root, self.mcp_data_dir()) {
                Ok(client) => client,
                Err(error) => {
                    errors.push(json!({"server": name, "error": error.clone()}));
                    text_lines.push(format!("Server {name}: error: {error}"));
                    continue;
                }
            };
            match client.request("tools/list", json!({}), REQUEST_TIMEOUT) {
                Ok(result) => {
                    let tools = result
                        .get("tools")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    text_lines.push(format!("Server {name}: {} tools", tools.len()));
                    let mut tool_values = Vec::new();
                    for tool in tools {
                        let tool_name = tool.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let description = tool
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let schema = tool.get("inputSchema").cloned().unwrap_or(Value::Null);
                        let mut short = description.chars().take(240).collect::<String>();
                        if description.chars().count() > 240 {
                            short.push('…');
                        }
                        text_lines.push(format!("- {tool_name}: {short}"));
                        if !schema.is_null() {
                            text_lines.push(format!("  input: {schema}"));
                        }
                        tool_values.push(json!({
                            "name": tool_name,
                            "description": description,
                            "inputSchema": schema,
                        }));
                    }
                    servers.push(json!({"server": name, "tools": tool_values}));
                }
                Err(error) => {
                    errors.push(json!({"server": name, "error": error.clone()}));
                    text_lines.push(format!("Server {name}: error: {error}"));
                }
            }
        }
        let (text, truncated) = cap_text(&text_lines.join("\n"));
        Ok(ToolExecuteResult::text(
            text,
            json!({"servers": servers, "errors": errors, "truncated": truncated}),
        ))
    }

    pub(crate) async fn mcp_call(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let server = args
            .get("server")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolFailure::new("INVALID_ARGS", "mcp_call requires server"))?;
        let tool = args
            .get("tool")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolFailure::new("INVALID_ARGS", "mcp_call requires tool"))?;
        let arguments = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
        if !arguments.is_object() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "mcp_call arguments must be an object",
            ));
        }
        let summary = format!(
            "MCP {server}/{tool} {}",
            truncate_chars(&arguments.to_string(), 200)
        );
        self.approve_write(
            "mcp_call",
            &format!("{server}/{tool}"),
            &summary,
            Some(
                serde_json::to_string_pretty(&arguments).unwrap_or_else(|_| arguments.to_string()),
            ),
        )
        .await?;

        let output = {
            let mut runtime = self
                .mcp
                .lock()
                .map_err(|_| ToolFailure::new("MCP_ERROR", "MCP state lock poisoned"))?;
            let client = runtime
                .ensure_client(server, &self.root, self.mcp_data_dir())
                .map_err(|e| ToolFailure::new("MCP_ERROR", e))?;
            let result = client
                .request(
                    "tools/call",
                    json!({"name": tool, "arguments": arguments}),
                    REQUEST_TIMEOUT,
                )
                .map_err(|e| ToolFailure::new("MCP_ERROR", e))?;
            let is_error = result
                .get("isError")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let content = result
                .get("content")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let parts = render_tool_content(&content);
            let raw = if parts.is_empty() {
                "(no content)".to_string()
            } else {
                parts.join("\n")
            };
            let (text, truncated) = cap_text(&raw);
            McpOutput {
                text,
                metadata: json!({
                    "server": server,
                    "tool": tool,
                    "isError": is_error,
                    "truncated": truncated,
                    "structuredContent": result.get("structuredContent").cloned().unwrap_or(Value::Null),
                }),
                is_error,
            }
        };
        if output.is_error {
            return Err(ToolFailure::new("MCP_TOOL_ERROR", output.text));
        }
        Ok(ToolExecuteResult::text(output.text, output.metadata))
    }

    pub(crate) fn mcp_list_resources(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let filter = args
            .get("server")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut runtime = self
            .mcp
            .lock()
            .map_err(|_| ToolFailure::new("MCP_ERROR", "MCP state lock poisoned"))?;
        let names = runtime
            .server_names(&self.root, self.mcp_data_dir(), filter)
            .map_err(|e| ToolFailure::new("MCP_ERROR", e))?;
        let mut text_lines = Vec::new();
        let mut resources_out = Vec::new();
        let mut errors = Vec::new();
        for name in names {
            let client = match runtime.ensure_client(&name, &self.root, self.mcp_data_dir()) {
                Ok(client) => client,
                Err(error) => {
                    errors.push(json!({"server": name, "error": error.clone()}));
                    continue;
                }
            };
            match client.request("resources/list", json!({}), REQUEST_TIMEOUT) {
                Ok(result) => {
                    let resources = result
                        .get("resources")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for resource in resources {
                        let uri = resource.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                        let res_name = resource.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let description = resource
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let mime = resource
                            .get("mimeType")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        text_lines.push(
                            format!("- {name} {uri} {res_name} {description} {mime}")
                                .trim()
                                .to_string(),
                        );
                        resources_out.push(json!({
                            "server": name, "uri": uri, "name": res_name,
                            "description": description, "mimeType": mime,
                        }));
                    }
                }
                Err(error) => {
                    // Servers without resource support return JSON-RPC method-not-found.
                    if !error.contains("-32601")
                        && !error.to_lowercase().contains("method not found")
                    {
                        errors.push(json!({"server": name, "error": error.clone()}));
                    }
                }
            }
        }
        if text_lines.is_empty() && errors.is_empty() {
            text_lines.push("No MCP resources available.".into());
        }
        if !errors.is_empty() {
            for err in &errors {
                text_lines.push(format!("Error {}: {}", err["server"], err["error"]));
            }
        }
        let (text, truncated) = cap_text(&text_lines.join("\n"));
        Ok(ToolExecuteResult::text(
            text,
            json!({"resources": resources_out, "errors": errors, "truncated": truncated}),
        ))
    }

    pub(crate) fn mcp_read_resource(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let server = args
            .get("server")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolFailure::new("INVALID_ARGS", "mcp_read_resource requires server"))?;
        let uri = args
            .get("uri")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolFailure::new("INVALID_ARGS", "mcp_read_resource requires uri"))?;
        let mut runtime = self
            .mcp
            .lock()
            .map_err(|_| ToolFailure::new("MCP_ERROR", "MCP state lock poisoned"))?;
        let client = runtime
            .ensure_client(server, &self.root, self.mcp_data_dir())
            .map_err(|e| ToolFailure::new("MCP_ERROR", e))?;
        let result = client
            .request("resources/read", json!({"uri": uri}), REQUEST_TIMEOUT)
            .map_err(|e| ToolFailure::new("MCP_ERROR", e))?;
        let contents = result
            .get("contents")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut parts = Vec::new();
        for item in &contents {
            if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                parts.push(text.to_string());
            } else if let Some(blob) = item.get("blob").and_then(|v| v.as_str()) {
                let mime = item
                    .get("mimeType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("binary");
                parts.push(format!(
                    "[binary resource {mime}, {} base64 chars]",
                    blob.len()
                ));
            }
        }
        let raw = if parts.is_empty() {
            "(empty resource)".to_string()
        } else {
            parts.join("\n")
        };
        let (text, truncated) = cap_text(&raw);
        Ok(ToolExecuteResult::text(
            text,
            json!({"server": server, "uri": uri, "contents": contents.len(), "truncated": truncated}),
        ))
    }
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
