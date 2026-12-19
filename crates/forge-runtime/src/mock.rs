use forge_protocol::runtime::RuntimeEvent;
use forge_protocol::tools::ToolExecuteParams;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MockStep {
    Text { content: String },
    Delay { ms: u64 },
    Tool { name: String, arguments: Value },
    Failure { message: String },
    Complete,
}

/// Scripted runtime for scheduler/UI tests: emits the same RuntimeEvent shape as
/// the Pi adapter and routes mock tool calls through the Rust ToolHandler.
pub struct MockRuntime {
    events: broadcast::Sender<RuntimeEvent>,
    steps: Vec<MockStep>,
    handler: Option<Arc<dyn crate::ToolHandler>>,
    cancelled: Arc<AtomicBool>,
}

impl MockRuntime {
    pub fn new(steps: Vec<MockStep>, handler: Option<Arc<dyn crate::ToolHandler>>) -> Self {
        let (events, _) = broadcast::channel(256);
        Self { events, steps, handler, cancelled: Arc::new(AtomicBool::new(false)) }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RuntimeEvent> {
        self.events.subscribe()
    }

    pub fn abort(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }


    pub async fn prompt(&self, session_id: &str, invocation_id: &str) -> forge_protocol::runtime::PromptAccepted {
        let base = json!({"sessionId": session_id, "invocationId": invocation_id});
        let events = self.events.clone();
        let steps = self.steps.clone();
        let handler = self.handler.clone();
        let cancelled = self.cancelled.clone();
        let session = session_id.to_string();
        let invocation = invocation_id.to_string();
        let emit_base = base.clone();
        tokio::spawn(async move {
            let emit = |method: &str, mut params: Value| {
                if let (Some(obj), Some(base_obj)) = (params.as_object_mut(), emit_base.as_object()) {
                    for (k, v) in base_obj {
                        obj.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
                let _ = events.send(RuntimeEvent { method: method.to_string(), params });
            };
            emit("agent.started", json!({}));
            let mut sequence = 0u64;
            for step in steps {
                if cancelled.load(Ordering::SeqCst) {
                    emit("agent.aborted", json!({}));
                    return;
                }
                match step {
                    MockStep::Text { content } => {
                        sequence += 1;
                        emit("agent.textDelta", json!({"sequence": sequence, "text": content}));
                    }
                    MockStep::Delay { ms } => tokio::time::sleep(Duration::from_millis(ms)).await,
                    MockStep::Tool { name, arguments } => {
                        let call_id = format!("mock-call-{sequence}");
                        emit("agent.toolStarted", json!({"toolCallId": call_id, "name": name, "arguments": arguments}));
                        let result = match handler.as_ref() {
                            Some(handler) => handler
                                .execute(ToolExecuteParams {
                                    session_id: session.clone(),
                                    invocation_id: invocation.clone(),
                                    tool_call_id: call_id.clone(),
                                    name: name.clone(),
                                    arguments,
                                })
                                .await,
                            None => forge_protocol::tools::ToolExecuteResult::failure("NO_HANDLER", "mock runtime has no tool handler"),
                        };
                        emit(
                            "agent.toolFinished",
                            json!({"toolCallId": call_id, "name": name, "isError": !result.success}),
                        );
                    }
                    MockStep::Failure { message } => {
                        emit("agent.failed", json!({"error": message}));
                        return;
                    }
                    MockStep::Complete => break,
                }
            }
            if cancelled.load(Ordering::SeqCst) {
                emit("agent.aborted", json!({}));
            } else {
                emit("agent.completed", json!({}));
            }
        });
        forge_protocol::runtime::PromptAccepted { accepted: true, invocation_id: invocation_id.to_string() }
    }
}

#[derive(Debug, Clone)]
pub struct ReplayEvent {
    pub offset_ms: u64,
    pub event: RuntimeEvent,
}

/// Parse recorded runtime events (JSONL `{offsetMs, event:{type, ...}}`).
pub fn parse_replay(jsonl: &str) -> Result<Vec<ReplayEvent>, String> {
    let mut out = Vec::new();
    for line in jsonl.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let offset_ms = value.get("offsetMs").and_then(|v| v.as_u64()).unwrap_or(0);
        let event = value.get("event").cloned().ok_or("missing event field")?;
        let kind = event.get("type").and_then(|v| v.as_str()).ok_or("missing event.type")?;
        let method = match kind {
            "started" => "agent.started",
            "text" => "agent.textDelta",
            "tool_started" => "agent.toolStarted",
            "tool_finished" => "agent.toolFinished",
            "completed" => "agent.completed",
            "failed" => "agent.failed",
            "aborted" => "agent.aborted",
            _ => "agent.unknown",
        };
        out.push(ReplayEvent {
            offset_ms,
            event: RuntimeEvent { method: method.to_string(), params: event },
        });
    }
    Ok(out)
}

/// Replay recorded events onto a channel without performing any real writes or commands.
pub async fn replay(
    events: Vec<ReplayEvent>,
    speed: f64,
) -> broadcast::Receiver<RuntimeEvent> {
    let (tx, rx) = broadcast::channel(256);
    tokio::spawn(async move {
        for replay_event in events {
            let delay = (replay_event.offset_ms as f64 / speed.max(0.01)) as u64;
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            let _ = tx.send(replay_event.event);
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_runtime_emits_stream_and_cancel() {
        let runtime = MockRuntime::new(
            vec![
                MockStep::Text { content: "hello".into() },
                MockStep::Delay { ms: 50 },
                MockStep::Complete,
            ],
            None,
        );
        let mut rx = runtime.subscribe();
        runtime.prompt("s", "i").await;
        let mut methods = Vec::new();
        while let Ok(event) = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await.unwrap() {
            methods.push(event.method);
            if methods.last().map(|m| m == "agent.completed").unwrap_or(false) {
                break;
            }
        }
        assert_eq!(methods, vec!["agent.started", "agent.textDelta", "agent.completed"]);

        let runtime = MockRuntime::new(vec![MockStep::Delay { ms: 500 }], None);
        let mut rx = runtime.subscribe();
        runtime.prompt("s", "i").await;
        runtime.abort();
        let mut aborted = false;
        for _ in 0..3 {
            let event = tokio::time::timeout(Duration::from_millis(400), rx.recv()).await.unwrap().unwrap();
            if event.method == "agent.aborted" {
                aborted = true;
                break;
            }
        }
        assert!(aborted);
    }

    #[test]
    fn replay_parses_recorded_jsonl() {
        let jsonl = r#"{"offsetMs":0,"event":{"type":"started"}}
{"offsetMs":20,"event":{"type":"text","text":"hi"}}
{"offsetMs":120,"event":{"type":"completed"}}"#;
        let events = parse_replay(jsonl).unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].event.method, "agent.textDelta");
        assert_eq!(events[1].offset_ms, 20);
    }
}
