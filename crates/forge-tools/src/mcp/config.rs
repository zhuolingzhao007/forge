use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct McpServerConfig {
    pub(super) name: String,
    pub(super) command: String,
    pub(super) args: Vec<String>,
    pub(super) env: BTreeMap<String, String>,
    pub(super) enabled: bool,
}

pub(super) fn file_fingerprint_part(path: &Path) -> String {
    match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => format!("ERR:{e}"),
    }
}

pub(super) fn load_config_file(path: &Path) -> Result<Vec<McpServerConfig>, String> {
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
