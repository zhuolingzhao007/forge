use std::sync::Arc;
use std::time::Duration;

use forge_protocol::runtime::ModelRef;
use forge_runtime::{PiRuntime, RuntimeOptions};

use crate::runtime::{run_prompt_turn_with_failover, LoopControl, SessionSpec};

#[tokio::test]
async fn failover_switches_model_after_429_and_completes_on_fallback() {
    let base = std::env::temp_dir().join(format!(
        "forge-mr-failover-{}-{}",
        std::process::id(),
        forge_domain::now_millis()
    ));
    let rt_dir = base.join("rt");
    std::fs::create_dir_all(rt_dir.join("dist")).unwrap();
    let log_file = base.join("sessions.log");
    std::env::set_var("FORGE_FAILOVER_LOG", &log_file);

    // Fake Pi runtime: remembers model per sessionId. If model == primary -> agent.failed 429.
    // The backup emits a stale delta followed by usage and the actual reply.
    let js = r#"
const fs = require('fs');
const readline = require('readline');
const logFile = process.env.FORGE_FAILOVER_LOG;
const models = new Map();
let nextId = 1;
function send(o) { process.stdout.write(JSON.stringify(o) + '\n'); }
const rl = readline.createInterface({ input: process.stdin });
rl.on('line', async (line) => {
  if (!line.trim()) return;
  const m = JSON.parse(line);
  if (m.method && m.id != null) {
    if (m.method === 'runtime.initialize') {
      send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: '1.0', runtime: 'fake-pi', sdkVersion: '0.0.0', capabilities: [] } });
    } else if (m.method === 'session.create') {
      const p = m.params;
      models.set(p.sessionId, p.model || null);
      fs.appendFileSync(logFile, 'create:' + p.sessionId + ':' + (p.model ? p.model.id : 'none') + '\n');
      send({ jsonrpc: '2.0', id: m.id, result: { sessionId: p.sessionId } });
    } else if (m.method === 'session.prompt') {
      const p = m.params;
      const model = models.get(p.sessionId) || {};
      send({ jsonrpc: '2.0', id: m.id, result: { accepted: true, invocationId: p.invocationId } });
      setTimeout(() => {
        if (model.id === 'primary-429') {
          send({ jsonrpc: '2.0', method: 'agent.failed', params: { sessionId: p.sessionId, invocationId: p.invocationId, error: '429 WorkBuddy AI: usage exceeds frequency limit' } });
        } else {
          const ids = { sessionId: p.sessionId, invocationId: p.invocationId };
          send({ jsonrpc: '2.0', method: 'agent.textDelta', params: { ...ids, invocationId: 'stale', text: 'ignore' } });
          send({ jsonrpc: '2.0', method: 'agent.usage', params: { ...ids, usage: { input: 5, output: 2.5, cacheRead: 1, cost: { total: 0.25 } } } });
          send({ jsonrpc: '2.0', method: 'agent.textDelta', params: { ...ids, text: 'ok from ' + model.id } });
          send({ jsonrpc: '2.0', method: 'agent.completed', params: { sessionId: p.sessionId, invocationId: p.invocationId } });
        }
      }, 20);
    } else if (m.method === 'session.close' || m.method === 'session.abort') {
      if (m.method === 'session.close') models.delete(m.params.sessionId);
      fs.appendFileSync(logFile, m.method + ':' + m.params.sessionId + '\n');
      send({ jsonrpc: '2.0', id: m.id, result: {} });
    } else {
      send({ jsonrpc: '2.0', id: m.id, result: {} });
    }
  }
});
"#;
    std::fs::write(rt_dir.join("dist/main.js"), js).unwrap();

    let agent_dir = base.join("agent");
    std::fs::create_dir_all(&agent_dir).unwrap();

    // Spawn PiRuntime directly (uses the real JSON-RPC client & per-session event stream).
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir: rt_dir.clone(),
            agent_dir: agent_dir.clone(),
            tool_handler: Arc::new(NoopHandler),
            stderr_prefix: "failover-test".into(),
        })
        .unwrap(),
    );
    runtime.initialize("0.1.0").await.unwrap();

    // Run primary against session A (no fallback list -> must fail with 429).
    let spec_a = SessionSpec {
        session_id: "s-a".into(),
        workspace_id: "ws".into(),
        cwd: base.to_string_lossy().into_owned(),
        system_prompt: "test".into(),
        model: Some(ModelRef {
            provider: "fake".into(),
            id: "primary-429".into(),
        }),
        thinking_level: None,
        skills: vec![],
        tools: vec![],
        custom_tools: vec![],
        persistence: None,
    };
    let rt_a = runtime.clone();
    let err_a = run_prompt_turn_with_failover(
        rt_a,
        "s-a",
        Some(spec_a),
        &[],
        "inv-a",
        "go",
        vec![],
        Duration::from_secs(10),
        false,
        |_, _, _| crate::runtime::LoopControl::Continue,
        |_| None,
        |_| Vec::new(),
        |_, _| {},
    )
    .await
    .unwrap_err();
    assert!(err_a.contains("429"), "expected 429 error, got: {err_a}");

    // Run primary against session B WITH fallback_models -> must automatically retry on backup-ok and succeed!
    let failovers = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let fo_clone = failovers.clone();
    let mut spec_b = spec_b_builder("s-b");
    spec_b.cwd = base.to_string_lossy().into_owned();
    let ok = run_prompt_turn_with_failover(
        runtime.clone(),
        "s-b",
        Some(spec_b),
        &[ModelRef {
            provider: "fake".into(),
            id: "backup-ok".into(),
        }],
        "inv-b",
        "go",
        vec![],
        Duration::from_secs(10),
        true,
        |method, _, state| {
            if method == "agent.usage" {
                assert_eq!(state.usage.total, 0);
            }
            if method == "agent.textDelta" {
                assert!(state.text.is_empty());
                assert_eq!(state.usage.total_tokens(), 8);
            }
            LoopControl::Continue
        },
        |_| None,
        |_| Vec::new(),
        move |m, err| {
            fo_clone
                .lock()
                .unwrap()
                .push(format!("{}:{}", m.id, &err[..3]));
        },
    )
    .await
    .expect("fallback model should succeed after primary 429");

    assert_eq!(ok.text, "ok from backup-ok");
    assert_eq!(ok.usage.cost_usd, 0.25);
    assert_eq!(failovers.lock().unwrap().as_slice(), ["backup-ok:429"]);

    // Reuse the successful fallback. A desktop callback can stop before default handling.
    let warm = forge_runtime::session::run_prompt_turn(
        &runtime,
        "s-b",
        None,
        "inv-warm",
        "go",
        vec![],
        Duration::from_secs(10),
        None,
        false,
        |method, params, _| {
            if method == "agent.textDelta" {
                assert_eq!(params["text"], "ok from backup-ok");
                return LoopControl::Break;
            }
            LoopControl::Continue
        },
        |_| None,
        |_| Vec::new(),
    )
    .await
    .unwrap();
    assert!(warm.text.is_empty());
    assert_eq!(warm.usage.total_tokens(), 8);
    let log = std::fs::read_to_string(&log_file).unwrap();
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "create:s-a:primary-429",
            "session.abort:s-a",
            "session.close:s-a",
            "create:s-b:primary-429",
            "session.abort:s-b",
            "session.close:s-b",
            "create:s-b:backup-ok",
            "session.close:s-b",
        ]
    );

    runtime.stop().await;
    let _ = std::fs::remove_dir_all(&base);
}

fn spec_b_builder(session_id: &str) -> SessionSpec {
    SessionSpec {
        session_id: session_id.to_string(),
        workspace_id: "ws".into(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        system_prompt: "test".into(),
        model: Some(ModelRef {
            provider: "fake".into(),
            id: "primary-429".into(),
        }),
        thinking_level: None,
        skills: vec![],
        tools: vec![],
        custom_tools: vec![],
        persistence: None,
    }
}

struct NoopHandler;

#[async_trait::async_trait]
impl forge_runtime::ToolHandler for NoopHandler {
    async fn execute(
        &self,
        _params: forge_protocol::tools::ToolExecuteParams,
    ) -> forge_protocol::tools::ToolExecuteResult {
        forge_protocol::tools::ToolExecuteResult::failure("DISABLED", "noop")
    }
}
