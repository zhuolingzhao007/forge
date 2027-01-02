//! External plugin process runtime: NDJSON JSON-RPC 2.0 over stdio.
//!
//! Each external plugin runs in a child process whose cwd is the plugin
//! directory. The host sends `initialize` then `tools/call` requests, and
//! answers `host.*` requests emitted by the plugin, gated by declared
//! permissions.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use forge_plugins::{
    host_version, plugin_data_path, plugin_log_path, PluginManifest, PROTOCOL_VERSION,
};
use serde_json::{json, Value};

use crate::{ToolExecuteResult, ToolFailure};

#[path = "plugin_runtime_helpers.rs"]
mod helpers;
use helpers::{append_line, read_storage, write_storage_atomic};

/// One plugin's external process slot. The child is spawned lazily on first use
/// and dropped (killed) on timeout/crash so the next call respawns it.
pub(crate) struct ExternalProcess {
    plugin_id: String,
    plugin_dir: PathBuf,
    data_dir: PathBuf,
    manifest: PluginManifest,
    config: BTreeMap<String, Value>,
    client: Option<ProcessClient>,
}

/// Process-wide slot map shared by every call on a [`PluginTools`] instance.
pub(crate) type ExternalProcesses = Mutex<BTreeMap<String, ExternalProcess>>;

impl ExternalProcess {
    pub(crate) fn new(
        plugin_id: String,
        manifest: PluginManifest,
        plugin_dir: PathBuf,
        data_dir: PathBuf,
        config: BTreeMap<String, Value>,
    ) -> Self {
        Self {
            plugin_id,
            plugin_dir,
            data_dir,
            manifest,
            config,
            client: None,
        }
    }

    fn timeout(&self) -> Duration {
        let ms = self
            .manifest
            .runtime
            .as_ref()
            .map(|runtime| runtime.timeout_ms)
            .unwrap_or(30_000);
        Duration::from_millis(ms.max(1))
    }

    fn ensure_client(&mut self) -> Result<(), RuntimeError> {
        if self.client.is_some() {
            return Ok(());
        }
        let client = ProcessClient::spawn(
            &self.manifest,
            &self.plugin_dir,
            &self.data_dir,
            self.config.clone(),
        )?;
        self.client = Some(client);
        Ok(())
    }

    fn drop_client(&mut self) {
        self.client = None;
    }

    pub(crate) fn execute(
        &mut self,
        tool_name: &str,
        arguments: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, RuntimeError> {
        self.ensure_client()?;
        let timeout = self.timeout();
        let params = json!({
            "name": tool_name,
            "arguments": arguments,
            "context": {
                "sessionId": session_id,
                "pluginId": self.plugin_id,
                "config": self.config,
            },
        });
        let result = match self
            .client
            .as_mut()
            .expect("client ensured")
            .request("tools/call", params, timeout)
        {
            Ok(result) => result,
            Err(err) => {
                // Timeout, crash or protocol failure invalidates the child.
                self.drop_client();
                return Err(err);
            }
        };
        parse_tool_result(result)
    }
}

/// Error carrying the tool-level failure code per the plugin contract.
pub(crate) struct RuntimeError {
    code: &'static str,
    message: String,
}

impl RuntimeError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn protocol(message: impl Into<String>) -> Self {
        Self::new("PLUGIN_PROTOCOL_ERROR", message)
    }

    pub(crate) fn into_failure(self) -> ToolFailure {
        ToolFailure::new(self.code, self.message)
    }
}

fn parse_tool_result(value: Value) -> Result<ToolExecuteResult, RuntimeError> {
    let Some(object) = value.as_object() else {
        return Err(RuntimeError::protocol(
            "plugin tools/call result must be an object",
        ));
    };
    let content = object
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let texts: Vec<String> = content
        .iter()
        .filter(|item| {
            item.get("type")
                .and_then(Value::as_str)
                .unwrap_or("text")
                == "text"
        })
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let joined = texts.join("\n");
    if object
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let message = if joined.is_empty() {
            "plugin tool returned an error".to_string()
        } else {
            joined
        };
        return Err(RuntimeError::new("PLUGIN_TOOL_ERROR", message));
    }
    let metadata = match object.get("metadata") {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        _ => json!({}),
    };
    Ok(ToolExecuteResult::text(joined, metadata))
}

struct ProcessClient {
    plugin_id: String,
    data_dir: PathBuf,
    permissions: Vec<String>,
    config: BTreeMap<String, Value>,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
}

impl ProcessClient {
    fn spawn(
        manifest: &PluginManifest,
        plugin_dir: &Path,
        data_dir: &Path,
        config: BTreeMap<String, Value>,
    ) -> Result<Self, RuntimeError> {
        let runtime = manifest.runtime.as_ref().ok_or_else(|| {
            RuntimeError::protocol(format!(
                "plugin {} has no process runtime",
                manifest.id
            ))
        })?;
        let dir_text = plugin_dir.to_string_lossy().to_string();
        let substitute = |text: &str| text.replace("${PLUGIN_DIR}", &dir_text);
        let mut cmd = Command::new(substitute(&runtime.command));
        cmd.args(runtime.args.iter().map(|arg| substitute(arg)))
            .current_dir(plugin_dir)
            .env("FORGE_PLUGIN_ID", &manifest.id)
            .env("FORGE_PLUGIN_DIR", plugin_dir)
            .env("FORGE_DATA_DIR", data_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|err| {
            RuntimeError::new(
                "PLUGIN_SPAWN_FAILED",
                format!("failed to spawn plugin {}: {err}", manifest.id),
            )
        })?;
        if child.stdin.is_none() || child.stdout.is_none() || child.stderr.is_none() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RuntimeError::new(
                "PLUGIN_SPAWN_FAILED",
                format!("plugin {} stdio unavailable", manifest.id),
            ));
        }
        let stdin = child.stdin.take().expect("stdin checked");
        let stdout = child.stdout.take().expect("stdout checked");
        let stderr = child.stderr.take().expect("stderr checked");
        let log_path = plugin_log_path(data_dir, &manifest.id);
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let stderr_log = log_path.clone();
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                match line {
                    Ok(line) => append_line(&stderr_log, &line),
                    Err(_) => break,
                }
            }
        });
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
            plugin_id: manifest.id.clone(),
            data_dir: data_dir.to_path_buf(),
            permissions: manifest.permissions.clone(),
            config,
            child,
            stdin,
            lines: rx,
            next_id: 1,
        };
        let timeout = Duration::from_millis(runtime.timeout_ms.max(1));
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "host": {"name": "forge", "version": host_version()},
            "plugin": {"id": manifest.id, "version": manifest.version},
            "permissions": manifest.permissions,
            "config": client.config.clone(),
        });
        let result = client.request("initialize", init, timeout)?;
        let version = result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        if version != PROTOCOL_VERSION {
            client.drop_child();
            return Err(RuntimeError::protocol(format!(
                "unsupported plugin protocol version: {version:?} (expected {PROTOCOL_VERSION})"
            )));
        }
        Ok(client)
    }

    fn drop_child(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn write_message(&mut self, message: &Value) -> Result<(), RuntimeError> {
        let line = serde_json::to_string(message)
            .map_err(|err| RuntimeError::protocol(format!("serialize failed: {err}")))?;
        if let Err(err) = writeln!(self.stdin, "{line}").and_then(|_| self.stdin.flush()) {
            return Err(RuntimeError::new(
                "PLUGIN_EXIT",
                format!("plugin {} write failed: {err}", self.plugin_id),
            ));
        }
        Ok(())
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RuntimeError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write_message(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(RuntimeError::new(
                    "PLUGIN_TIMEOUT",
                    format!("plugin {} timed out on {method}", self.plugin_id),
                ));
            }
            let line = match self.lines.recv_timeout(deadline - now) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(RuntimeError::new(
                        "PLUGIN_TIMEOUT",
                        format!("plugin {} timed out on {method}", self.plugin_id),
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(RuntimeError::new(
                        "PLUGIN_EXIT",
                        format!("plugin {} exited before responding to {method}", self.plugin_id),
                    ))
                }
            };
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let has_method = value.get("method").is_some();
            if has_method {
                self.handle_incoming(&value)?;
                continue;
            }
            let Some(response_id) = value.get("id") else {
                continue;
            };
            if response_id.as_u64() != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("plugin error");
                return Err(RuntimeError::new(
                    "PLUGIN_ERROR",
                    format!("plugin error {code}: {message}"),
                ));
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn handle_incoming(&mut self, message: &Value) -> Result<(), RuntimeError> {
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return Ok(());
        };
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let id = message.get("id").cloned();
        let outcome = self.dispatch_host_request(method, &params);
        if let Some(id) = id {
            let response = match outcome {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err((code, message)) => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
                }
            };
            self.write_message(&response)?;
        }
        Ok(())
    }

    fn dispatch_host_request(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<Value, (i64, String)> {
        let required = match method {
            "host/config/get" => "host.config",
            "host/storage/get" | "host/storage/set" => "host.storage",
            "host/log" => "host.log",
            other => {
                return Err((-32601, format!("method not found: {other}")));
            }
        };
        if !self.permissions.iter().any(|perm| perm == required) {
            return Err((-32003, format!("permission denied: {required}")));
        }
        match method {
            "host/config/get" => Ok(json!({"config": self.config})),
            "host/storage/get" => {
                let key = params
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| (-32602, "invalid params: key".to_string()))?;
                let path = plugin_data_path(&self.data_dir, &self.plugin_id);
                let map = read_storage(&path);
                Ok(json!({"value": map.get(key).cloned().unwrap_or(Value::Null)}))
            }
            "host/storage/set" => {
                let key = params
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| (-32602, "invalid params: key".to_string()))?
                    .to_string();
                let value = params
                    .get("value")
                    .cloned()
                    .ok_or_else(|| (-32602, "invalid params: value".to_string()))?;
                let path = plugin_data_path(&self.data_dir, &self.plugin_id);
                let mut map = read_storage(&path);
                map.insert(key, value);
                write_storage_atomic(&path, &map).map_err(|err| (-32603, err))?;
                Ok(json!({"ok": true}))
            }
            "host/log" => {
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                let message = params
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let path = plugin_log_path(&self.data_dir, &self.plugin_id);
                append_line(&path, &format!("[{level}] {message}"));
                Ok(json!({"ok": true}))
            }
            _ => unreachable!(),
        }
    }
}

impl Drop for ProcessClient {
    fn drop(&mut self) {
        self.drop_child();
    }
}
