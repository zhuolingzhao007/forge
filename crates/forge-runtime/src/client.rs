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

struct Routes {
    pending: HashMap<String, oneshot::Sender<Result<Value, ClientError>>>,
    sessions: HashMap<String, mpsc::UnboundedSender<RuntimeEvent>>,
    events: broadcast::Sender<RuntimeEvent>,
}

struct Shared {
    // Closing the routes together wakes all waiters and prevents late registrations.
    routes: Mutex<Option<Routes>>,
    next_id: AtomicU64,
    writer: mpsc::UnboundedSender<String>,
    request_timeout: Duration,
}

impl Shared {
    fn disconnect(&self) {
        self.routes.lock().unwrap().take();
    }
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
        self.rx.close();
        let Ok(mut routes) = self.shared.routes.lock() else {
            return;
        };
        let Some(routes) = routes.as_mut() else {
            return;
        };
        // A newer turn may already own the same session ID.
        if routes
            .sessions
            .get(&self.session_id)
            .is_some_and(|tx| tx.is_closed())
        {
            routes.sessions.remove(&self.session_id);
        }
    }
}

#[derive(Clone)]
pub struct RpcClient {
    shared: Arc<Shared>,
}

impl RpcClient {
    fn channels(
        capacity: usize,
    ) -> (
        Self,
        mpsc::UnboundedReceiver<String>,
        broadcast::Receiver<RuntimeEvent>,
    ) {
        let (writer, writer_rx) = mpsc::unbounded_channel();
        let (events, events_rx) = broadcast::channel(capacity);
        let shared = Arc::new(Shared {
            routes: Mutex::new(Some(Routes {
                pending: HashMap::new(),
                sessions: HashMap::new(),
                events,
            })),
            next_id: AtomicU64::new(1),
            writer,
            request_timeout: Duration::from_secs(30),
        });
        (Self { shared }, writer_rx, events_rx)
    }

    pub fn start(
        stdin: ChildStdin,
        stdout: ChildStdout,
        stderr_prefix: String,
        incoming: Option<IncomingHandler>,
    ) -> (Self, tokio::sync::broadcast::Receiver<RuntimeEvent>) {
        let (client, mut writer_rx, events_rx) = Self::channels(1024);

        // The writer must not keep its own sender alive.
        let writer_shared = Arc::downgrade(&client.shared);
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(line) = writer_rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err()
                    || stdin.write_all(b"\n").await.is_err()
                    || stdin.flush().await.is_err()
                {
                    if let Some(shared) = writer_shared.upgrade() {
                        shared.disconnect();
                    }
                    break;
                }
            }
        });

        // reader task
        let reader_shared = client.shared.clone();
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
            reader_shared.disconnect();
        });

        (client, events_rx)
    }

    pub fn new_closed() -> (Self, tokio::sync::broadcast::Receiver<RuntimeEvent>) {
        let (client, _, events_rx) = Self::channels(16);
        client.shared.disconnect();
        (client, events_rx)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RuntimeEvent> {
        match self.shared.routes.lock().unwrap().as_ref() {
            Some(routes) => routes.events.subscribe(),
            None => broadcast::channel(1).1,
        }
    }

    pub fn subscribe_session(&self, session_id: &str) -> SessionEventStream {
        let (tx, rx) = mpsc::unbounded_channel();
        if let Some(routes) = self.shared.routes.lock().unwrap().as_mut() {
            routes.sessions.insert(session_id.to_string(), tx);
        }
        SessionEventStream {
            session_id: session_id.to_string(),
            shared: self.shared.clone(),
            rx,
        }
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.request_with_timeout(method, params, self.shared.request_timeout)
            .await
    }

    pub async fn request_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, ClientError> {
        let id = format!(
            "rust-{}",
            self.shared.next_id.fetch_add(1, Ordering::SeqCst)
        );
        let req = RpcRequest::new(id.clone(), method, params);
        let line = serde_json::to_string(&req).map_err(|e| ClientError::Protocol(e.to_string()))?;
        let (tx, rx) = oneshot::channel();
        {
            let mut routes = self.shared.routes.lock().unwrap();
            let routes = routes.as_mut().ok_or(ClientError::Disconnected)?;
            self.shared
                .writer
                .send(line)
                .map_err(|_| ClientError::Disconnected)?;
            routes.pending.insert(id.clone(), tx);
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(ClientError::Disconnected),
            Err(_) => {
                if let Some(routes) = self.shared.routes.lock().unwrap().as_mut() {
                    routes.pending.remove(&id);
                }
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
            let event = RuntimeEvent {
                method: method.to_string(),
                params,
            };
            let routes = shared.routes.lock().unwrap();
            let Some(routes) = routes.as_ref() else {
                return;
            };
            if routes.events.receiver_count() > 0 {
                let _ = routes.events.send(event.clone());
            }
            if let Some(sid) = event.params.get("sessionId").and_then(Value::as_str) {
                if let Some(tx) = routes.sessions.get(sid) {
                    let _ = tx.send(event);
                }
            }
        }
        return;
    }

    // response
    let Some(id) = obj.get("id").and_then(|v| v.as_str()) else {
        return;
    };
    let pending = shared
        .routes
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|routes| routes.pending.remove(id));
    let Some(tx) = pending else { return };
    let result = if let Some(err) = obj.get("error") {
        let err: RpcError = serde_json::from_value(err.clone()).unwrap_or(RpcError {
            code: -32603,
            message: "malformed error".into(),
            data: None,
        });
        Err(ClientError::Rpc {
            code: err.code,
            message: err.message,
        })
    } else {
        Ok(obj.get("result").cloned().unwrap_or(Value::Null))
    };
    let _ = tx.send(result);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn replacement_session_gets_all_events_even_when_broadcast_lags() {
        let (client, _writer, mut broadcast) = RpcClient::channels(1);
        let old = client.subscribe_session("a");
        let mut current = client.subscribe_session("a");
        let mut other = client.subscribe_session("b");
        drop(old);
        for method in ["agent.textDelta", "agent.completed"] {
            let event = json!({"method": method, "params": {"sessionId": "a"}});
            handle_message(&client.shared, event, None).await;
        }
        client.shared.disconnect();
        assert!(matches!(
            broadcast.recv().await,
            Err(broadcast::error::RecvError::Lagged(1))
        ));
        assert_eq!(current.recv().await.unwrap().method, "agent.textDelta");
        assert_eq!(current.recv().await.unwrap().method, "agent.completed");
        assert!(current.recv().await.is_none());
        assert!(other.recv().await.is_none());
    }

    #[tokio::test]
    async fn disconnect_wakes_pending_rpc_and_rejects_late_subscriptions() {
        let (client, mut writer, mut events) = RpcClient::channels(1);
        let request = client.request("runtime.health", Value::Null);
        let disconnect = async {
            writer.recv().await.unwrap();
            client.shared.disconnect();
        };
        let (result, ()) = tokio::join!(request, disconnect);
        assert!(matches!(result, Err(ClientError::Disconnected)));
        assert!(matches!(
            events.recv().await,
            Err(broadcast::error::RecvError::Closed)
        ));
        assert!(client.subscribe_session("late").recv().await.is_none());
        assert!(matches!(
            client.request("runtime.health", Value::Null).await,
            Err(ClientError::Disconnected)
        ));
    }
}
