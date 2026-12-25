use forge_protocol::rpc::{RpcError, RpcNotification, RpcRequest, RpcResponse};
use forge_protocol::runtime::RuntimeEvent;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::{broadcast, mpsc, oneshot};

pub type IncomingHandler = Arc<
    dyn Fn(String, Value) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>
        + Send
        + Sync,
>;

#[derive(Debug)]
pub enum ClientError {
    Rpc { code: i32, message: String },
    Timeout,
    Disconnected,
    Protocol(String),
}

struct Pending {
    tx: oneshot::Sender<Result<Value, ClientError>>,
}

struct Shared {
    pending: Mutex<HashMap<String, Pending>>,
    next_id: AtomicU64,
    writer: mpsc::UnboundedSender<String>,
    events: broadcast::Sender<RuntimeEvent>,
    /// Per-session direct event channels (O(1) routing, zero cross-session cloning, impossible
    /// to drop `agent.completed` / `agent.toolFinished` due to broadcast lag).
    session_events: Mutex<HashMap<String, mpsc::UnboundedSender<RuntimeEvent>>>,
    request_timeout: Duration,
}

/// Direct per-session event stream that automatically unregisters on drop.
pub struct SessionEventStream {
    session_id: String,
    shared: Arc<Shared>,
    rx: mpsc::UnboundedReceiver<RuntimeEvent>,
}

impl SessionEventStream {
    pub async fn recv(&mut self) -> Option<RuntimeEvent> {
        self.rx.recv().await
    }
}

impl Drop for SessionEventStream {
    fn drop(&mut self) {
        if let Ok(mut map) = self.shared.session_events.lock() {
            map.remove(&self.session_id);
        }
    }
}

#[derive(Clone)]
pub struct RpcClient {
    shared: Arc<Shared>,
}

impl RpcClient {
    pub fn start(
        stdin: ChildStdin,
        stdout: ChildStdout,
        stderr_prefix: String,
        incoming: Option<IncomingHandler>,
    ) -> (Self, tokio::sync::broadcast::Receiver<RuntimeEvent>) {
        let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<String>();
        let (events_tx, events_rx) = broadcast::channel::<RuntimeEvent>(1024);

        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            writer: writer_tx,
            events: events_tx,
            session_events: Mutex::new(HashMap::new()),
            request_timeout: Duration::from_secs(30),
        });

        // writer task
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(line) = writer_rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if stdin.write_all(b"\n").await.is_err() {
                    break;
                }
                if stdin.flush().await.is_err() {
                    break;
                }
            }
        });

        // reader task
        let reader_shared = shared.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        let value: Value = match serde_json::from_str(&line) {
                            Ok(v) => v,
                            Err(err) => {
                                eprintln!("[{stderr_prefix}] invalid json from runtime: {err}");
                                continue;
                            }
                        };
                        handle_message(&reader_shared, value, incoming.clone()).await;
                    }
                    Ok(None) => break,
                    Err(err) => {
                        eprintln!("[{stderr_prefix}] stdout read error: {err}");
                        break;
                    }
                }
            }
            fail_all(&reader_shared);
        });

        (Self { shared }, events_rx)
    }

    pub fn new_closed() -> (Self, tokio::sync::broadcast::Receiver<RuntimeEvent>) {
        let (writer_tx, _writer_rx) = mpsc::unbounded_channel::<String>();
        let (events_tx, events_rx) = broadcast::channel::<RuntimeEvent>(16);
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            writer: writer_tx,
            events: events_tx,
            session_events: Mutex::new(HashMap::new()),
            request_timeout: Duration::from_secs(30),
        });
        (Self { shared }, events_rx)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RuntimeEvent> {
        self.shared.events.subscribe()
    }

    pub fn subscribe_session(&self, session_id: &str) -> SessionEventStream {
        let (tx, rx) = mpsc::unbounded_channel();
        self.shared
            .session_events
            .lock()
            .unwrap()
            .insert(session_id.to_string(), tx);
        SessionEventStream {
            session_id: session_id.to_string(),
            shared: self.shared.clone(),
            rx,
        }
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.request_with_timeout(method, params, self.shared.request_timeout).await
    }

    pub async fn request_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, ClientError> {
        let id = format!("rust-{}", self.shared.next_id.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = oneshot::channel();
        self.shared.pending.lock().unwrap().insert(id.clone(), Pending { tx });

        let req = RpcRequest::new(id.clone(), method, params);
        let line = serde_json::to_string(&req).map_err(|e| ClientError::Protocol(e.to_string()))?;
        if self.shared.writer.send(line).is_err() {
            self.shared.pending.lock().unwrap().remove(&id);
            return Err(ClientError::Disconnected);
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(ClientError::Disconnected),
            Err(_) => {
                self.shared.pending.lock().unwrap().remove(&id);
                Err(ClientError::Timeout)
            }
        }
    }

    pub fn notify(&self, method: &str, params: Value) {
        let note = RpcNotification::new(method, params);
        if let Ok(line) = serde_json::to_string(&note) {
            let _ = self.shared.writer.send(line);
        }
    }

}

async fn handle_message(shared: &Arc<Shared>, value: Value, incoming: Option<IncomingHandler>) {
    let Some(obj) = value.as_object() else { return };

    if let Some(method) = obj.get("method").and_then(|m| m.as_str()) {
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        if let Some(id_value) = obj.get("id") {
            let id = match id_value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let method = method.to_string();
            let shared = shared.clone();
            tokio::spawn(async move {
                let result = match incoming {
                    Some(handler) => handler(method, params).await,
                    None => Err("no incoming request handler".into()),
                };
                let response = match result {
                    Ok(value) => RpcResponse::ok(id, value),
                    Err(message) => RpcResponse::err(id, -32603, message),
                };
                if let Ok(line) = serde_json::to_string(&response) {
                    let _ = shared.writer.send(line);
                }
            });
        } else {
            let event = RuntimeEvent { method: method.to_string(), params };
            if let Some(sid) = event.params.get("sessionId").and_then(|v| v.as_str()) {
                let tx = shared
                    .session_events
                    .lock()
                    .ok()
                    .and_then(|map| map.get(sid).cloned());
                if let Some(tx) = tx {
                    let _ = tx.send(event.clone());
                }
            }
            let _ = shared.events.send(event);
        }
        return;
    }

    // response
    let Some(id) = obj.get("id").and_then(|v| v.as_str()) else { return };
    let pending = shared.pending.lock().unwrap().remove(id);
    let Some(pending) = pending else { return };
    let result = if let Some(err) = obj.get("error") {
        let err: RpcError = serde_json::from_value(err.clone()).unwrap_or(RpcError {
            code: -32603,
            message: "malformed error".into(),
            data: None,
        });
        Err(ClientError::Rpc { code: err.code, message: err.message })
    } else {
        Ok(obj.get("result").cloned().unwrap_or(Value::Null))
    };
    let _ = pending.tx.send(result);
}

fn fail_all(shared: &Arc<Shared>) {
    let mut pending = shared.pending.lock().unwrap();
    for (_, p) in pending.drain() {
        let _ = p.tx.send(Err(ClientError::Disconnected));
    }
}

