//! Minimal stdio MCP client: discovers configured servers from the project
//! `.mcp.json` and `<data_dir>/mcp.json`, and exposes list/call/read tools.

use super::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const INIT_TIMEOUT: Duration = Duration::from_secs(20);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_OUTPUT_CHARS: usize = 16_000;

#[derive(Clone)]
struct McpServerConfig {
    name: String,
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    enabled: bool,
}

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

fn file_fingerprint_part(path: &Path) -> String {
    match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => format!("ERR:{e}"),
    }
}

fn load_config_file(path: &Path) -> Result<Vec<McpServerConfig>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("无法读取 {}: {e}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是有效 JSON: {e}", path.display()))?;
    let servers = value
        .get("mcpServers")
        .and_then(|v| v.as_object())
        .ok_or_else(|| format!("{}: 缺少 mcpServers 对象", path.display()))?;
    let mut configs = Vec::new();
    for (name, raw) in servers {
        if name.trim().is_empty() || name.len() > 64 {
            return Err(format!("{}: MCP server 名称无效", path.display()));
        }
        let command = raw
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let enabled = raw.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        let command = match command {
            Some(cmd) => cmd,
            None if !enabled => String::new(),
            None => {
                return Err(format!(
                    "{}: MCP server {name} 缺少 command（目前仅支持 stdio）",
                    path.display()
                ));
            }
        };
        let args = raw
            .get("args")
            .and_then(|v| v.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut env = BTreeMap::new();
        if let Some(map) = raw.get("env").and_then(|v| v.as_object()) {
            for (key, value) in map {
                if let Some(text) = value.as_str() {
                    env.insert(key.clone(), text.to_string());
                }
            }
        }
        configs.push(McpServerConfig {
            name: name.clone(),
            command,
            args,
            env,
            enabled,
        });
    }
    Ok(configs)
}

fn validate_server_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.chars().count() > 64
        || name
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '\\')
    {
        return Err(format!("无效的 MCP server 名称: {name}"));
    }
    Ok(())
}

fn read_mcp_root(file: &Path) -> Result<Option<serde_json::Map<String, Value>>, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("无法读取 {}: {e}", file.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是有效 JSON: {e}", file.display()))?;
    value
        .as_object()
        .cloned()
        .map(Some)
        .ok_or_else(|| format!("{} 根节点必须是 JSON 对象", file.display()))
}

fn mcp_servers_map<'a>(
    root: &'a Value,
    file: &Path,
) -> Result<Option<&'a serde_json::Map<String, Value>>, String> {
    match root.get("mcpServers") {
        None => Ok(None),
        Some(v) if v.is_object() => Ok(v.as_object()),
        Some(_) => Err(format!("{}: mcpServers 必须是对象", file.display())),
    }
}

fn write_mcp_root_atomic(file: &Path, root: &Value) -> Result<(), String> {
    if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建目录 {}: {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(root).map_err(|e| e.to_string())? + "\n";
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("写入 {} 失败: {e}", tmp.display()))?;
    std::fs::rename(&tmp, file).map_err(|e| format!("替换 {} 失败: {e}", file.display()))
}

fn json_args(value: Option<&Value>) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(v) => {
            let list = v.as_array().ok_or("args 必须是字符串数组")?;
            if list.iter().any(|item| !item.is_string()) {
                return Err("args 必须是字符串数组".into());
            }
            Ok(list
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect())
        }
    }
}

fn json_env_map(value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    match value {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(v) => {
            let map = v.as_object().ok_or("env 必须是对象")?;
            let mut out = BTreeMap::new();
            for (k, val) in map {
                if let Some(s) = val.as_str() {
                    out.insert(k.clone(), s.to_string());
                }
            }
            Ok(out)
        }
    }
}

/// Lists merged global + project MCP servers (including disabled ones) with
/// provenance and env key names only (never env values).
pub fn list_servers_with_meta(root: &Path, data_dir: Option<&Path>) -> Result<Vec<Value>, String> {
    let mut by_name: BTreeMap<String, Value> = BTreeMap::new();
    let mut sources: Vec<(&str, PathBuf)> = Vec::new();
    if let Some(dir) = data_dir {
        sources.push(("global", dir.join("mcp.json")));
    }
    sources.push(("project", root.join(".mcp.json")));
    for (source, path) in sources {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("无法读取 {}: {e}", path.display())),
        };
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| format!("{} 不是有效 JSON: {e}", path.display()))?;
        if value.get("mcpServers").is_none() {
            return Err(format!("{}: 缺少 mcpServers 对象", path.display()));
        }
        let Some(servers) = mcp_servers_map(&value, &path)? else {
            continue;
        };
        let abs_file = std::fs::canonicalize(&path)
            .unwrap_or_else(|_| path.clone())
            .to_string_lossy()
            .into_owned();
        for (name, raw) in servers {
            let command = raw
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let args = json_args(raw.get("args")).unwrap_or_default();
            let env_keys: Vec<String> = raw
                .get("env")
                .and_then(|v| v.as_object())
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            let enabled = raw.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            by_name.insert(
                name.clone(),
                json!({
                    "name": name,
                    "command": command,
                    "args": args,
                    "envKeys": env_keys,
                    "enabled": enabled,
                    "source": source,
                    "file": abs_file,
                }),
            );
        }
    }
    Ok(by_name.into_values().collect())
}

/// Inserts or updates one server entry in `file` without touching unrelated keys.
pub fn upsert_mcp_server(file: &Path, name: &str, spec: &Value) -> Result<(), String> {
    validate_server_name(name)?;
    let command = spec
        .get("command")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("MCP server command 不能为空")?
        .to_string();
    let args = json_args(spec.get("args"))?;
    let enabled = spec
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let preserve_env = spec
        .get("preserveEnv")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let incoming_env = match spec.get("env") {
        Some(Value::Null) | None => None,
        Some(v) => Some(json_env_map(Some(v))?),
    };

    let mut root = match read_mcp_root(file)? {
        Some(obj) => Value::Object(obj),
        None => json!({"mcpServers": {}}),
    };
    let obj = root.as_object_mut().ok_or("配置根节点必须是对象")?;
    if let Some(existing) = obj.get("mcpServers") {
        if !existing.is_object() {
            return Err(format!("{}: mcpServers 必须是对象", file.display()));
        }
    }
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("mcpServers 必须是对象")?;

    let mut entry = servers
        .get(name)
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let existing_env = entry.get("env").cloned();
    entry.insert("command".into(), Value::String(command));
    entry.insert(
        "args".into(),
        Value::Array(args.into_iter().map(Value::String).collect()),
    );
    entry.insert("enabled".into(), Value::Bool(enabled));
    if !(preserve_env && existing_env.is_some()) {
        let env = incoming_env.unwrap_or_default();
        if env.is_empty() {
            entry.remove("env");
        } else {
            let map: serde_json::Map<String, Value> = env
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect();
            entry.insert("env".into(), Value::Object(map));
        }
    }
    servers.insert(name.to_string(), Value::Object(entry));
    write_mcp_root_atomic(file, &root)
}

pub fn delete_mcp_server(file: &Path, name: &str) -> Result<bool, String> {
    let Some(root) = read_mcp_root(file)?.map(Value::Object) else {
        return Ok(false);
    };
    let Some(servers) = mcp_servers_map(&root, file)? else {
        return Ok(false);
    };
    if !servers.contains_key(name) {
        return Ok(false);
    }
    let mut root = root;
    if let Some(map) = root.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
        map.remove(name);
    }
    write_mcp_root_atomic(file, &root)?;
    Ok(true)
}

pub fn set_mcp_server_enabled(file: &Path, name: &str, enabled: bool) -> Result<(), String> {
    let root = read_mcp_root(file)?.map(Value::Object);
    let mut root = match root {
        Some(v) => v,
        None => return Err(format!("MCP server {name} 不存在于 {}", file.display())),
    };
    let found = mcp_servers_map(&root, file)?
        .and_then(|m| m.get(name))
        .map(|v| v.is_object())
        .unwrap_or(false);
    if !found {
        return Err(format!("MCP server {name} 不存在于 {}", file.display()));
    }
    if let Some(entry) = root
        .get_mut("mcpServers")
        .and_then(|v| v.as_object_mut())
        .and_then(|m| m.get_mut(name))
        .and_then(|v| v.as_object_mut())
    {
        entry.insert("enabled".into(), Value::Bool(enabled));
    }
    write_mcp_root_atomic(file, &root)
}

/// Imports multiple MCP servers from a standard `{"mcpServers": {...}}` payload or
/// a bare `{name: spec}` map. Validates every entry before touching disk so a bad
/// entry never leaves a half-imported config file.
pub fn import_mcp_servers(file: &Path, config: &Value, overwrite: bool) -> Result<Value, String> {
    let root_in = config.as_object().ok_or("MCP 配置 JSON 必须是对象")?;
    let map = match root_in.get("mcpServers") {
        Some(v) => v.as_object().ok_or("mcpServers 必须是对象")?,
        None => root_in,
    };
    if map.is_empty() {
        return Err("JSON 中没有可导入的 MCP 服务器".into());
    }

    let mut prepared: Vec<(String, Value)> = Vec::new();
    for (name, raw) in map {
        validate_server_name(name)?;
        let obj = raw
            .as_object()
            .ok_or_else(|| format!("MCP 服务器 {name} 的配置必须是对象"))?;
        let command = obj
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                if obj.get("url").is_some() {
                    format!("MCP 服务器 {name} 使用 url（HTTP/SSE），当前仅支持 stdio（command/args/env）")
                } else {
                    format!("MCP 服务器 {name} 缺少 command（当前仅支持 stdio）")
                }
            })?;
        let args = json_args(obj.get("args")).map_err(|e| format!("MCP 服务器 {name}: {e}"))?;
        let env = json_env_map(obj.get("env")).map_err(|e| format!("MCP 服务器 {name}: {e}"))?;
        let enabled = obj.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        let mut entry = serde_json::Map::new();
        entry.insert("command".into(), Value::String(command.to_string()));
        entry.insert(
            "args".into(),
            Value::Array(args.into_iter().map(Value::String).collect()),
        );
        entry.insert("enabled".into(), Value::Bool(enabled));
        if !env.is_empty() {
            entry.insert(
                "env".into(),
                Value::Object(
                    env.into_iter()
                        .map(|(k, v)| (k, Value::String(v)))
                        .collect(),
                ),
            );
        }
        prepared.push((name.clone(), Value::Object(entry)));
    }

    let mut root = match read_mcp_root(file)? {
        Some(obj) => Value::Object(obj),
        None => json!({}),
    };
    let obj = root.as_object_mut().ok_or("配置根节点必须是对象")?;
    if let Some(existing_servers) = obj.get("mcpServers") {
        if !existing_servers.is_object() {
            return Err(format!("{}: mcpServers 必须是对象", file.display()));
        }
    }
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("mcpServers 必须是对象")?;

    let mut imported = Vec::new();
    let mut skipped = Vec::new();
    for (name, entry) in prepared {
        if servers.contains_key(&name) && !overwrite {
            skipped.push(name);
            continue;
        }
        servers.insert(name.clone(), entry);
        imported.push(name);
    }
    if !imported.is_empty() {
        write_mcp_root_atomic(file, &root)?;
    }
    Ok(json!({"ok": true, "imported": imported, "skipped": skipped}))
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
