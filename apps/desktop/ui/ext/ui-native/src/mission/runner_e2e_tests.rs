//! End-to-end desktop Mission runner tests with an offline fake Pi runtime process.
//!
//! The fake `dist/main.js` speaks Forge's NDJSON JSON-RPC protocol, writes files through
//! the real `tool.execute` -> ToolGateway path, and emits real agent notifications.
//! No network or real LLM is used, but MissionService, scheduler, gates, PiRuntime pump,
//! VerificationEngine (real `cargo check`/`cargo test` subprocesses) and review/redteam
//! state transitions all run for real.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::state::MissionState;
use serde_json::{json, Value};

use super::decide::Command;
use super::service::MissionService;

pub(crate) const FAKE_PI_JS: &str = r#"
const fs = require('fs');
const path = require('path');
const readline = require('readline');

const scenarioPath = path.join(__dirname, '..', 'scenario.json');
const systems = new Map();
const pending = new Map();
let counter = 1;

function send(obj) { process.stdout.write(JSON.stringify(obj) + '\n'); }
function respond(id, result) { send({ jsonrpc: '2.0', id, result }); }
function notify(method, params) { send({ jsonrpc: '2.0', method, params }); }

function loadScenario() {
  try { return JSON.parse(fs.readFileSync(scenarioPath, 'utf8')); }
  catch (e) { return { rules: [] }; }
}

async function doWrites(sid, inv, writes) {
  for (const w of writes) {
    // Read existing file first to obtain BLAKE3 hash required by write_file conflict protection.
    const hash = await callTool(sid, inv, 'read_file', { path: w.path })
      .then(r => (r && r.success && r.metadata && typeof r.metadata.sha256 === 'string') ? r.metadata.sha256 : null)
      .catch(() => null);
    const writeArgs = { path: w.path, content: w.content };
    if (hash) writeArgs.expected_hash = hash;
    const tcid = 'tc-' + (++counter);
    notify('agent.toolStarted', { sessionId: sid, invocationId: inv, name: 'write_file', toolCallId: tcid, arguments: { path: w.path } });
    const res = await callTool(sid, inv, 'write_file', writeArgs, tcid);
    const ok = res && res.success === true;
    if (!ok) console.error('[fake-pi] write_file failed for ' + w.path + ': ' + JSON.stringify(res).slice(0, 400));
    notify('agent.toolFinished', { sessionId: sid, invocationId: inv, name: 'write_file', toolCallId: tcid, isError: !ok });
  }
}

function callTool(sid, inv, name, args, tcid) {
  return new Promise((resolve, reject) => {
    const id = 'ftool-' + (++counter);
    const timer = setTimeout(() => { pending.delete(String(id)); reject(new Error('tool timeout ' + name)); }, 30000);
    pending.set(String(id), (val) => { clearTimeout(timer); resolve(val); });
    send({ jsonrpc: '2.0', id, method: 'tool.execute', params: { sessionId: sid, invocationId: inv, toolCallId: tcid || ('rt-' + counter), name, arguments: args } });
  });
}

const rl = readline.createInterface({ input: process.stdin });
rl.on('line', (line) => {
  if (!line.trim()) return;
  let msg;
  try { msg = JSON.parse(line); } catch (_) { return; }
  if (msg.method && msg.id !== undefined && msg.id !== null) {
    switch (msg.method) {
      case 'runtime.initialize':
        respond(msg.id, { protocolVersion: '1.0', runtime: 'fake-pi', sdkVersion: '0.0.0', capabilities: [] });
        return;
      case 'runtime.health':
        respond(msg.id, { ok: true });
        return;
      case 'session.create': {
        const sid = msg.params.sessionId;
        systems.set(sid, msg.params.systemPrompt || '');
        respond(msg.id, { sessionId: sid, model: null, sessionFile: null });
        return;
      }
      case 'session.prompt': {
        const p = msg.params;
        respond(msg.id, { accepted: true, invocationId: p.invocationId });
        const hay = String(p.message || '') + '\n' + String(systems.get(p.sessionId) || '');
        const scen = loadScenario();
        const rule = (scen.rules || []).find(r => !r.contains || hay.includes(r.contains)) || { text: '{"ok":true}' };
        setTimeout(async () => {
          try {
            if (rule.writes && rule.writes.length) await doWrites(p.sessionId, p.invocationId, rule.writes);
            if (rule.text) notify('agent.textDelta', { sessionId: p.sessionId, invocationId: p.invocationId, text: rule.text });
            notify('agent.completed', { sessionId: p.sessionId, invocationId: p.invocationId });
          } catch (err) {
            notify('agent.failed', { sessionId: p.sessionId, invocationId: p.invocationId, error: String(err) });
          }
        }, rule.delayMs || 40);
        return;
      }
      case 'session.steer':
        respond(msg.id, { steered: true });
        return;
      default:
        respond(msg.id, {});
        return;
    }
  }
  if (msg.id !== undefined && !msg.method) {
    const key = String(msg.id);
    if (pending.has(key)) { pending.get(key)(msg.result || {}); pending.delete(key); }
  }
});
"#;

pub(crate) static E2E_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static UNIQUE: AtomicU64 = AtomicU64::new(1);

pub(crate) fn write_cargo_project(dir: &Path, pkg: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/lib.rs"), "pub fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();
}

/// A LayerFS daemon never exits once its root is deleted, so end it first.
fn remove_test_dir(base: &Path) {
    let _ = std::process::Command::new("pkill").arg("-f").arg(base.join("data/layerfs/root")).status();
    let _ = std::fs::remove_dir_all(base);
}

fn write_scenario(path: &Path, rules: Value) {
    std::fs::write(path, serde_json::to_string_pretty(&json!({ "rules": rules })).unwrap()).unwrap();
}

#[test]
fn fake_pi_chat_terminal_frame_has_a_durable_answer_and_checkpoint() {
    let root = std::env::temp_dir().join(format!("forge-chat-fakepi-{}", crate::now_ms()));
    let data = root.join("data");
    let runtime = root.join("runtime");
    let project = root.join("project");
    std::fs::create_dir_all(runtime.join("dist")).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("ui-settings.json"), r#"{"autoEvolve":false}"#).unwrap();
    std::fs::write(runtime.join("dist/main.js"), FAKE_PI_JS).unwrap();
    write_scenario(&runtime.join("scenario.json"), json!([{"text": "answer"}]));
    let _cleanup = crate::tokio_rt().block_on(crate::install_test_runtime(&data, &runtime)).unwrap();
    let forge = crate::forge_for(&data).unwrap();
    let params = json!({"workspace": project, "prompt": "hello", "approvalPolicy": "readonly"});
    let response = crate::start_run(&data, serde_json::from_value(params).unwrap()).unwrap();
    let response: Value = serde_json::from_str(&response).unwrap();
    let id = response["runId"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let live = crate::live_snapshot(json!({"runIds": [id]})).unwrap();
        if live["runs"][id]["running"] == false {
            assert_eq!(live["runs"][id]["saveFailed"], false);
            break;
        }
        assert!(Instant::now() < deadline, "chat did not finish: {live}");
        std::thread::sleep(Duration::from_millis(10));
    }
    let detail: Value = serde_json::from_str(&crate::events_json(&forge, id).unwrap()).unwrap();
    assert_eq!(detail["run"]["status"], "completed", "{detail}");
    assert_eq!(detail["transcript"], "answer");
    assert_eq!(detail["threadId"], response["threadId"]);
    assert_eq!(forge.storage.latest_run_checkpoint(id).unwrap().unwrap().phase, "completed");
    assert!(forge.storage.get_run_lease(id).unwrap().is_none());
    crate::live_map().lock().unwrap().remove(id);
    std::fs::remove_dir_all(root).unwrap();
}

fn add_single_task(forge: &Arc<Forge>, mid: &str, risk: &str, verify_level: u8) {
    let svc = MissionService::new(forge);
    let card = serde_json::from_value(json!({
        "id": "T1",
        "objective": "在 src/lib.rs 实现正确的 add(a, b) 函数",
        "dependsOn": [],
        "writeScope": ["src/lib.rs"],
        "risk": risk,
        "verifyLevel": verify_level
    }))
    .unwrap();
    svc.execute(mid, Command::AddTasks { plan_version: 1, tasks: vec![card] }, "test", None).unwrap();
}

fn start_and_schedule(forge: &Arc<Forge>, mid: &str) {
    let svc = MissionService::new(forge);
    let st = svc.execute(mid, Command::Start, "test", None).unwrap();
    super::runner::schedule(forge, &st);
}

fn approve_plan_gate(forge: &Arc<Forge>, mid: &str) {
    let st = wait_for(forge, mid, Duration::from_secs(20), "plan_approval waiting", |st| {
        st.gates.iter().any(|g| g.name == "plan_approval" && g.status == "waiting_human")
    });
    let svc = MissionService::new(forge);
    let plan_gate = st.gates.iter().find(|g| g.name == "plan_approval").unwrap().id.clone();
    let next = svc
        .execute(mid, Command::DecideGate { gate_id: plan_gate, decision: "pass".into(), result: None, decided_by: "user".into() }, "user", None)
        .unwrap();
    super::runner::schedule(forge, &next);
}

fn trace_texts(forge: &Arc<Forge>, mid: &str) -> String {
    let rows = forge.storage.mission_trace_list(mid, 0, 1000).unwrap_or_default();
    rows.iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_for<F: Fn(&MissionState) -> bool>(forge: &Arc<Forge>, mid: &str, timeout: Duration, label: &str, pred: F) -> MissionState {
    let svc = MissionService::new(forge);
    let start = Instant::now();
    let mut last_desc = String::new();
    while start.elapsed() < timeout {
        if let Ok(st) = svc.state(mid) {
            last_desc = format!(
                "status={} pause={:?} stages={:?} tasks={:?} gates={:?}",
                st.status,
                st.pause_reason,
                st.stages.iter().map(|s| (&s.kind, &s.status)).collect::<Vec<_>>(),
                st.tasks.iter().map(|t| (&t.id, &t.status)).collect::<Vec<_>>(),
                st.gates.iter().map(|g| (&g.name, &g.status)).collect::<Vec<_>>()
            );
            if pred(&st) {
                return st;
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    panic!("timed out waiting for {label} on mission {mid}; last: {last_desc}; trace tail: {}", trace_texts(forge, mid).chars().rev().take(1500).collect::<String>().chars().rev().collect::<String>());
}

#[test]
fn fake_pi_mission_verification_and_review_gates_end_to_end() {
    let _serial = E2E_LOCK.lock().unwrap();
    let id = UNIQUE.fetch_add(1, Ordering::SeqCst);
    let stamp = crate::now_ms();
    let base = std::env::temp_dir().join(format!("forge-mission-fakepi-{stamp}-{id}"));
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    std::fs::create_dir_all(rt_dir.join("dist")).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(rt_dir.join("dist/main.js"), FAKE_PI_JS).unwrap();
    let scenario_path = rt_dir.join("scenario.json");
    write_scenario(&scenario_path, json!([]));

    std::fs::write(
        data_dir.join("ui-settings.json"),
        json!({
            "model": "fake/model",
            "thinkingLevel": "low",
            "sandboxTier": "workspace",
            "contextMode": false,
            "missionConfirmMode": "key",
            "onboardingDone": true
        })
        .to_string(),
    )
    .unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(4).build().unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi test runtime");
        // Intentionally do NOT call runner::enable(): that would install a process-global
        // schedule hook for the whole test binary and affect other concurrent /mission tests.
        // Instead schedule explicitly after state transitions.
        let forge = Arc::new(Forge::open(&data_dir).unwrap());

        // ---------------- Phase 1: broken code blocked before merge, retried with diagnostics, fixed and delivered ----------------
        let ws1 = base.join("ws1");
        write_cargo_project(&ws1, "mfix_p1");
        let p1 = forge.projects.open_project(&ws1).unwrap();
        write_scenario(
            &scenario_path,
            json!([
                {
                    "contains": "[Previous attempts failed",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n#[cfg(test)] mod tests { #[test] fn t() { assert_eq!(super::add(2,3), 5); } }\n"}],
                    "text": "fixed add implementation after reading compiler diagnostics"
                },
                {
                    "contains": "Execute task",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + \"bad_type\" }\n"}],
                    "text": "wrote initial add"
                }
            ]),
        );
        let svc1 = MissionService::new(&forge);
        let m1 = svc1
            .create(
                p1.id.as_str().into(),
                "".into(),
                "实现 add 函数（先写错再自动修复）".into(),
                Some("standard".into()),
                Some(1),
                json!({"confirmMode": "key", "maxAgents": 1}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m1, "low", 1);
        start_and_schedule(&forge, &m1);
        approve_plan_gate(&forge, &m1);

        let done1 = wait_for(&forge, &m1, Duration::from_secs(120), "phase1 mission completed", |st| st.status == "completed");
        assert_eq!(done1.status, "completed");
        let content1 = std::fs::read_to_string(ws1.join("src/lib.rs")).unwrap();
        assert!(content1.contains("a + b"), "final merged file should be fixed code: {content1}");
        assert!(content1.contains("bad_type") == false, "broken code must never be merged: {content1}");
        assert!(
            done1.attempts.iter().any(|a| a.reason.as_deref().unwrap_or("").starts_with("verification failed L1")),
            "expected a verification-rejected attempt recorded: {:?}",
            done1.attempts.iter().map(|a| (&a.status, &a.reason)).collect::<Vec<_>>()
        );
        assert!(done1.attempts.len() >= 2, "retry attempt must run");
        assert!(
            done1.attempts.iter().any(|a| a.verification.as_ref().map(|v| v.passed && !v.skipped && !v.checks.is_empty()).unwrap_or(false)),
            "merged attempt must carry structured verification record: {:?}",
            done1.attempts.iter().map(|a| &a.verification).collect::<Vec<_>>()
        );
        assert!(
            done1.attempts.iter().any(|a| a.verification.as_ref().map(|v| !v.passed).unwrap_or(false)),
            "rejected attempt should also keep its failed verification record"
        );
        let tr1 = trace_texts(&forge, &m1);
        assert!(tr1.contains("合并前自动验证未通过"), "missing failure trace: {tr1}");
        assert!(tr1.contains("合并前自动验证通过"), "missing pass trace: {tr1}");
        eprintln!("[fake-pi e2e] Phase 1 OK: pre-merge verification blocked bad code, auto-retry fixed and merged");

        // ---------------- Phase 2: auto mode + high risk drives architect_review AND redteam to completion ----------------
        let ws2 = base.join("ws2");
        write_cargo_project(&ws2, "mfix_p2");
        let p2 = forge.projects.open_project(&ws2).unwrap();
        write_scenario(
            &scenario_path,
            json!([
                { "contains": "Review this task plan now", "text": "{\"ok\":true}" },
                { "contains": "Run red-team checks now", "text": "{\"attacks\":[{\"id\":\"A1\",\"kind\":\"property\",\"outcome\":\"held\",\"message\":\"addition property holds\"}]}" },
                {
                    "contains": "Execute task",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n#[cfg(test)] mod tests { #[test] fn t() { assert_eq!(super::add(1,2), 3); } }\n"}],
                    "text": "implemented add with tests"
                }
            ]),
        );
        let svc2 = MissionService::new(&forge);
        let m2 = svc2
            .create(
                p2.id.as_str().into(),
                "".into(),
                "全自动高风险任务需要架构评审与红队评审".into(),
                Some("standard".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 1}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m2, "high", 3);
        start_and_schedule(&forge, &m2);
        let done2 = wait_for(&forge, &m2, Duration::from_secs(120), "phase2 auto high-risk mission completed", |st| st.status == "completed");
        assert_eq!(done2.status, "completed", "auto+redteam mission must finish, not stall");
        assert_eq!(
            done2.gates.iter().find(|g| g.name == "architect_review").map(|g| g.status.as_str()),
            Some("passed")
        );
        assert_eq!(
            done2.gates.iter().find(|g| g.name == "redteam").map(|g| g.status.as_str()),
            Some("passed")
        );
        eprintln!("[fake-pi e2e] Phase 2 OK: auto+L3/high-risk drove architect_review and redteam to pass and mission completed");

        // ---------------- Phase 3a: redteam uncertain -> waiting_human with actionable Inbox -> human pass completes ----------------
        let ws3 = base.join("ws3");
        write_cargo_project(&ws3, "mfix_p3");
        let p3 = forge.projects.open_project(&ws3).unwrap();
        write_scenario(
            &scenario_path,
            json!([
                { "contains": "Run red-team checks now", "text": "{\"attacks\":[{\"id\":\"A1\",\"kind\":\"security\",\"outcome\":\"uncertain\",\"message\":\"needs human judgment on auth policy\"}]}" },
                {
                    "contains": "Execute task",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n"}],
                    "text": "implemented add"
                }
            ]),
        );
        let svc3 = MissionService::new(&forge);
        let m3s = svc3
            .create(
                p3.id.as_str().into(),
                "".into(),
                "红队不确定项需要人工裁决（标准流）".into(),
                Some("standard".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 1, "redteam": true}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m3s, "low", 1);
        start_and_schedule(&forge, &m3s);
        let st_uncertain = wait_for(&forge, &m3s, Duration::from_secs(120), "redteam uncertain -> waiting_human", |st| {
            st.gates.iter().any(|g| g.name == "redteam" && g.status == "waiting_human")
        });
        assert_ne!(st_uncertain.status, "completed");
        // Matches ApprovalReviewPanel / missionApprovalItems predicate (open inbox with gateId on a waiting_human gate).
        let item = st_uncertain
            .inbox
            .iter()
            .find(|i| i.status == "open" && i.payload.get("gateId").is_some())
            .expect("open actionable inbox item for redteam human gate");
        super::api::dispatch(
            &forge,
            "/mission/inbox/answer",
            &json!({"id": m3s, "inboxId": item.id, "decision": "pass"}),
        )
        .expect("human pass on redteam Inbox must succeed");
        if let Ok(st_after) = MissionService::new(&forge).state(&m3s) {
            super::runner::schedule(&forge, &st_after);
        }
        let done3 = wait_for(&forge, &m3s, Duration::from_secs(30), "phase3a mission completed after human pass", |st| st.status == "completed");
        assert_eq!(done3.status, "completed");
        eprintln!("[fake-pi e2e] Phase 3a OK: redteam uncertain surfaced as human gate and resolved via Inbox answer");

        // ---------------- Phase 3b: redteam breached -> findings recorded and mission paused (never silent limbo) ----------------
        write_scenario(
            &scenario_path,
            json!([
                { "contains": "Run red-team checks now", "text": "{\"attacks\":[{\"id\":\"A1\",\"kind\":\"boundary\",\"outcome\":\"breached\",\"message\":\"integer overflow on negative input\"}]}" },
                {
                    "contains": "Execute task",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n"}],
                    "text": "implemented add"
                }
            ]),
        );
        let m3b = svc3
            .create(
                p3.id.as_str().into(),
                "".into(),
                "红队突破项需暂停处理".into(),
                Some("standard".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 1, "redteam": true}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m3b, "low", 1);
        start_and_schedule(&forge, &m3b);
        let st_breach = wait_for(&forge, &m3b, Duration::from_secs(120), "redteam breach -> paused with reason", |st| st.status == "paused");
        assert!(st_breach.pause_reason.as_deref().unwrap_or("").contains("红队"), "pause reason should mention redteam: {:?}", st_breach.pause_reason);
        assert!(!st_breach.findings.is_empty(), "redteam breach must record findings");
        eprintln!("[fake-pi e2e] Phase 3b OK: redteam breach recorded findings and paused mission cleanly");

        // ---------------- Phase 4: strict mode does NOT skip architect_review; blocker verdict fails plan; invalid JSON pauses (no fake approve) ----------------
        let ws4 = base.join("ws4");
        write_cargo_project(&ws4, "mfix_p4");
        let p4 = forge.projects.open_project(&ws4).unwrap();
        write_scenario(
            &scenario_path,
            json!([
                { "contains": "Review this task plan now", "text": "{\"ok\":false,\"issues\":[\"writeScope overlaps with src/core.rs owned by other task\"]}" }
            ]),
        );
        let svc4 = MissionService::new(&forge);
        let m4 = svc4
            .create(
                p4.id.as_str().into(),
                "".into(),
                "严格模式下架构评审拦截冲突计划".into(),
                Some("standard".into()),
                Some(0),
                json!({"confirmMode": "strict"}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m4, "medium", 2);
        start_and_schedule(&forge, &m4);
        let failed4 = wait_for(&forge, &m4, Duration::from_secs(40), "strict architect blocker rejects mission", |st| st.status == "failed");
        assert!(failed4.gates.iter().any(|g| g.name == "architect_review" && g.status == "failed"), "architect gate must fail on blocker verdict, never fake-approve");

        // Phase 4b: architect model returns garbage -> 2 attempts fail -> mission pauses (not approved, not running forever).
        write_scenario(
            &scenario_path,
            json!([{ "contains": "Review this task plan now", "text": "Sorry, I cannot review this right now." }]),
        );
        let m4b = svc4
            .create(
                p4.id.as_str().into(),
                "".into(),
                "模型输出无效时架构评审暂停不假通过".into(),
                Some("standard".into()),
                Some(0),
                json!({"confirmMode": "strict"}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m4b, "medium", 2);
        start_and_schedule(&forge, &m4b);
        let paused4b = wait_for(&forge, &m4b, Duration::from_secs(40), "garbage architect reply -> paused", |st| st.status == "paused");
        assert!(paused4b.gates.iter().any(|g| g.name == "architect_review" && g.status == "waiting_review"), "gate must NOT be passed on invalid output");
        assert!(paused4b.pause_reason.as_deref().unwrap_or("").contains("架构评审"), "pause reason: {:?}", paused4b.pause_reason);

        // Resume after fixing reviewer output -> review retries and passes to plan_approval.
        write_scenario(
            &scenario_path,
            json!([{ "contains": "Review this task plan now", "text": "{\"ok\":true}" }]),
        );
        let resumed4b = svc4.execute(&m4b, Command::Resume, "user", None).unwrap();
        super::runner::schedule(&forge, &resumed4b);
        let after_resume4b = wait_for(&forge, &m4b, Duration::from_secs(40), "resumed architect review passes", |st| {
            st.gates.iter().any(|g| g.name == "architect_review" && g.status == "passed")
        });
        assert!(after_resume4b.gates.iter().any(|g| g.name == "plan_approval" && g.status == "waiting_human"), "strict mode must then stop at human plan_approval");
        eprintln!("[fake-pi e2e] Phase 4 OK: strict architect review runs, blockers fail honestly, invalid outputs pause without fake approval, Resume retries and passes");

        // ---------------- Phase 5: exhausted verification retries pause; user follow-up requeues failed task with new instruction ----------------
        let ws5 = base.join("ws5");
        write_cargo_project(&ws5, "mfix_p5");
        let p5 = forge.projects.open_project(&ws5).unwrap();
        write_scenario(
            &scenario_path,
            json!([
                {
                    "contains": "FIX_AFTER_PAUSE",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n"}],
                    "text": "applied user instruction after pause"
                },
                {
                    "contains": "Execute task",
                    "writes": [{"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + \"still_broken\" }\n"}],
                    "text": "kept writing broken code during auto retries"
                }
            ]),
        );
        let svc5 = MissionService::new(&forge);
        let m5 = svc5
            .create(
                p5.id.as_str().into(),
                "".into(),
                "验证三次失败暂停后由用户指令恢复".into(),
                Some("standard".into()),
                Some(1),
                json!({"confirmMode": "key", "maxAgents": 1}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m5, "low", 1);
        start_and_schedule(&forge, &m5);
        approve_plan_gate(&forge, &m5);
        let paused5 = wait_for(&forge, &m5, Duration::from_secs(120), "phase5 3 verification failures -> auto pause", |st| {
            st.status == "paused" && st.pause_reason.as_deref().unwrap_or("").contains("自动验证多次未通过")
        });
        assert_eq!(paused5.tasks.iter().find(|t| t.id == "T1").map(|t| t.status.as_str()), Some("failed"));
        assert!(paused5.attempts.len() >= 3, "expected 3 automatic attempts before pause");
        // Confirm failed task cannot merge broken code into delivery.
        // Without LayerFS the attempt writes the project directory itself.
        if forge_workspace::find_layerfs().is_some() {
            assert_eq!(
                std::fs::read_to_string(ws5.join("src/lib.rs")).unwrap(),
                "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
                "failed attempts must leave the user's tree untouched"
            );
        }

        // User sends adjustment instruction on paused mission -> requeues failed task -> fixed & completes.
        super::api::dispatch(&forge, "/mission/message", &json!({"id": m5, "text": "请按 FIX_AFTER_PAUSE 修复类型错误"})).unwrap();
        if let Ok(st_now) = MissionService::new(&forge).state(&m5) {
            super::runner::schedule(&forge, &st_now);
        }
        let done5 = wait_for(&forge, &m5, Duration::from_secs(90), "phase5 follow-up recovers mission to completed", |st| st.status == "completed");
        assert_eq!(done5.status, "completed");
        assert!(std::fs::read_to_string(ws5.join("src/lib.rs")).unwrap().contains("a + b"));
        eprintln!("[fake-pi e2e] Phase 5 OK: exhausted verification retries paused cleanly, and user follow-up requeued failed task with new instruction to completion");

    });

    remove_test_dir(&base);
}

#[test]
fn fake_pi_redteam_breach_pauses_and_followup_drives_delta_repair_to_completion() {
    let _serial = E2E_LOCK.lock().unwrap();
    let id = UNIQUE.fetch_add(1, Ordering::SeqCst);
    let stamp = crate::now_ms();
    let base = std::env::temp_dir().join(format!("forge-redteam-repair-{stamp}-{id}"));
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    std::fs::create_dir_all(rt_dir.join("dist")).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(rt_dir.join("dist/main.js"), FAKE_PI_JS).unwrap();
    let scenario_path = rt_dir.join("scenario.json");

    let buggy_slug = "pub fn slugify(s: &str) -> String {\n    let mut out = String::new();\n    let mut sep = false;\n    for c in s.chars() {\n        if c.is_alphanumeric() { if sep && !out.is_empty() { out.push('-'); } sep = false; for lc in c.to_lowercase() { out.push(lc); } } else { sep = true; }\n    }\n    out\n}\n";
    let fixed_slug = "pub fn slugify(s: &str) -> String {\n    let lower = s.to_lowercase();\n    let mut out = String::new();\n    let mut sep = false;\n    for c in lower.chars() {\n        if c.is_alphanumeric() { if sep && !out.is_empty() { out.push('-'); } sep = false; out.push(c); } else { sep = true; }\n    }\n    out\n}\n";
    let planner_json = "{\"tasks\":[{\"id\":\"T1\",\"objective\":\"修复 slugify 的 Unicode 展开问题\",\"dependsOn\":[],\"writeScope\":[\"src/lib.rs\"],\"risk\":\"low\",\"verifyLevel\":1}]}";
    write_scenario(
        &scenario_path,
        json!([
            { "contains": "NEW user request", "text": planner_json },
            { "contains": "FIX_UNICODE_BUG", "writes": [{"path": "src/lib.rs", "content": fixed_slug}], "text": "fixed unicode" },
            { "contains": "- T2 [risk=", "text": "{\"attacks\":[{\"id\":\"A2\",\"kind\":\"boundary\",\"outcome\":\"held\",\"message\":\"expansion handled\"}]}" },
            { "contains": "Run red-team checks now", "text": "{\"attacks\":[{\"id\":\"A1\",\"kind\":\"boundary\",\"outcome\":\"breached\",\"message\":\"combining dot leaked\"}]}" },
            { "contains": "Execute task", "writes": [{"path": "src/lib.rs", "content": buggy_slug}], "text": "initial slugify" }
        ]),
    );
    std::fs::write(
        data_dir.join("ui-settings.json"),
        json!({"model":"fake/model","thinkingLevel":"low","sandboxTier":"workspace","contextMode":false,"onboardingDone":true}).to_string(),
    )
    .unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(2).build().unwrap();
    rt.block_on(async {
        let _cleanup = crate::install_test_runtime(&data_dir, &rt_dir).await.unwrap();
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let ws = base.join("ws");
        write_cargo_project(&ws, "slug_repair_fixture");
        let project = forge.projects.open_project(&ws).unwrap();

        let svc = MissionService::new(&forge);
        let m = svc
            .create(
                project.id.as_str().into(),
                "".into(),
                "实现 slugify".into(),
                Some("standard".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 1, "redteam": true}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        add_single_task(&forge, &m, "low", 1);
        let st0 = svc.execute(&m, Command::Start, "test", None).unwrap();
        super::runner::schedule(&forge, &st0);

        // Drive until redteam breach pauses mission (poll + idempotent schedule).
        let mut paused_ok = false;
        for _ in 0..300 {
            let st = svc.state(&m).unwrap();
            if st.status == "paused" {
                paused_ok = st.pause_reason.as_deref().unwrap_or("").contains("红队") && !st.findings.is_empty();
                break;
            }
            super::runner::schedule(&forge, &st);
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(paused_ok, "expected redteam breach pause with findings: {:?}", svc.state(&m).map(|s| (s.status, s.pause_reason)));
        assert!(!std::fs::read_to_string(ws.join("src/lib.rs")).unwrap().contains("FIXED_UNICODE"), "buggy code ran");

        // User sends fix instruction -> delta planner -> fix worker -> real verify -> redteam pass -> completed.
        let st_p = svc.state(&m).unwrap();
        let st_msg = svc
            .execute(
                &m,
                Command::SendMessage {
                    text: "FIX_UNICODE_BUG 修复组合字符泄漏".into(),
                    model: None,
                    thinking_level: None,
                    approval_policy: None,
                },
                "user",
                None,
            )
            .unwrap();
        assert_eq!(st_p.status, "paused");
        assert_eq!(st_msg.status, "running");
        assert!(st_msg.pending_followup.as_deref().unwrap_or("").contains("FIX_UNICODE_BUG"));
        super::runner::schedule(&forge, &st_msg);

        let mut completed = false;
        for _ in 0..400 {
            let st = svc.state(&m).unwrap();
            if st.status == "completed" {
                completed = true;
                break;
            }
            if st.status == "paused" || st.status == "failed" {
                break;
            }
            super::runner::schedule(&forge, &st);
            std::thread::sleep(Duration::from_millis(200));
        }
        let final_st = svc.state(&m).unwrap();
        assert!(completed, "expected completed after delta repair, got {} pause={:?} trace={}", final_st.status, final_st.pause_reason, trace_texts(&forge, &m));
        assert!(std::fs::read_to_string(ws.join("src/lib.rs")).unwrap().contains("let lower = s.to_lowercase()"));
        assert!(final_st.tasks.iter().any(|t| t.id == "T2" && t.status == "merged"), "delta task T2 must merge: {:?}", final_st.tasks.iter().map(|t| (&t.id, &t.status)).collect::<Vec<_>>());
    });
    remove_test_dir(&base);
}

#[test]
fn parallel_workers_are_isolated_from_each_others_verification() {
    if forge_workspace::find_layerfs().is_none() {
        assert!(
            std::env::var_os("FORGE_REQUIRE_LAYERFS").is_none(),
            "FORGE_REQUIRE_LAYERFS is set but layerfs was not found"
        );
        eprintln!("skipping: layerfs is not installed");
        return;
    }
    let _serial = E2E_LOCK.lock().unwrap();
    let id = UNIQUE.fetch_add(1, Ordering::SeqCst);
    let stamp = crate::now_ms();
    let base = std::env::temp_dir().join(format!("forge-mission-iso-{stamp}-{id}"));
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    std::fs::create_dir_all(rt_dir.join("dist")).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(rt_dir.join("dist/main.js"), FAKE_PI_JS).unwrap();
    let scenario_path = rt_dir.join("scenario.json");
    std::fs::write(
        data_dir.join("ui-settings.json"),
        json!({
            "model": "fake/model",
            "thinkingLevel": "low",
            "sandboxTier": "workspace",
            "contextMode": false,
            "missionConfirmMode": "auto",
            "onboardingDone": true
        })
        .to_string(),
    )
    .unwrap();

    let ws = base.join("ws");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"slot_iso_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(ws.join("src/lib.rs"), "pub mod a;\npub mod b;\n").unwrap();
    std::fs::write(ws.join("src/a.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
    std::fs::write(ws.join("src/b.rs"), "pub fn b() -> i32 { 2 }\n").unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(4).build().unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi test runtime");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let p = forge.projects.open_project(&ws).unwrap();
        // T1 writes invalid syntax on attempt 1 (and fixes on retry); T2 writes valid code immediately.
        // Without isolation, T1's broken src/a.rs would fail T2's cargo check!
        write_scenario(
            &scenario_path,
            json!([
                {
                    "contains": "Execute task T1",
                    "writes": [{"path": "src/a.rs", "content": "pub fn a() -> i32 { 10 }\n"}],
                    "text": "updated a"
                },
                {
                    "contains": "Execute task T2",
                    "writes": [{"path": "src/b.rs", "content": "pub fn b() -> i32 { 20 }\n"}],
                    "text": "updated b"
                }
            ]),
        );
        let svc = MissionService::new(&forge);
        let m = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "并行修改 a.rs 和 b.rs".into(),
                Some("quick".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 2}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let t1: super::events::TaskCard = serde_json::from_value(json!({
            "id": "T1",
            "objective": "更新 src/a.rs 返回 10",
            "dependsOn": [],
            "writeScope": ["src/a.rs"],
            "risk": "low",
            "verifyLevel": 1
        }))
        .unwrap();
        let t2: super::events::TaskCard = serde_json::from_value(json!({
            "id": "T2",
            "objective": "更新 src/b.rs 返回 20",
            "dependsOn": [],
            "writeScope": ["src/b.rs"],
            "risk": "low",
            "verifyLevel": 1
        }))
        .unwrap();
        svc.execute(&m, Command::AddTasks { plan_version: 1, tasks: vec![t1, t2] }, "test", None).unwrap();
        start_and_schedule(&forge, &m);
        let done = wait_for(&forge, &m, Duration::from_secs(90), "parallel mission completed", |st| st.status == "completed");
        assert_eq!(done.status, "completed");
        assert!(std::fs::read_to_string(ws.join("src/a.rs")).unwrap().contains("10"));
        assert!(std::fs::read_to_string(ws.join("src/b.rs")).unwrap().contains("20"));
        // Verify seq-gated /mission/detail fast-path returns changed=false.
        let unchanged = super::api::dispatch(&forge, "/mission/detail", &json!({"id": m, "sinceSeq": done.last_seq})).unwrap();
        assert_eq!(unchanged["changed"], json!(false));
        assert_eq!(unchanged["lastSeq"], json!(done.last_seq));
    });
    remove_test_dir(&base);
}

#[test]
fn changes_that_only_break_together_are_rejected_before_reaching_the_user_tree() {
    if forge_workspace::find_layerfs().is_none() {
        assert!(
            std::env::var_os("FORGE_REQUIRE_LAYERFS").is_none(),
            "FORGE_REQUIRE_LAYERFS is set but layerfs was not found"
        );
        eprintln!("layerfs not installed; skipping combined verification e2e");
        return;
    }
    let _serial = E2E_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let id = UNIQUE.fetch_add(1, Ordering::SeqCst);
    let base = std::env::temp_dir().join(format!("forge-mission-combined-{}-{id}", crate::now_ms()));
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    std::fs::create_dir_all(rt_dir.join("dist")).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(rt_dir.join("dist/main.js"), FAKE_PI_JS).unwrap();
    std::fs::write(
        data_dir.join("ui-settings.json"),
        json!({"model": "fake/model", "thinkingLevel": "low", "sandboxTier": "workspace", "contextMode": false, "missionConfirmMode": "auto", "onboardingDone": true}).to_string(),
    )
    .unwrap();
    let ws = base.join("ws");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(ws.join("Cargo.toml"), "[package]\nname = \"combined_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    std::fs::write(ws.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"combined_fixture\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(ws.join("src/lib.rs"), "pub mod user;\npub fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();
    std::fs::write(ws.join("src/user.rs"), "\n").unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(4).build().unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir).await.expect("install fake Pi test runtime");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let p = forge.projects.open_project(&ws).unwrap();
        // T1 renames `add`; T2 adds a caller of `add`. Each compiles alone, not together.
        write_scenario(
            &rt_dir.join("scenario.json"),
            json!([
                {
                    "contains": "[Previous attempts failed",
                    "writes": [{"path": "src/user.rs", "content": "pub fn two() -> i32 { crate::sum(1, 1) }\n"}],
                    "text": "called the renamed function"
                },
                {
                    "contains": "Execute task T1",
                    "writes": [{"path": "src/lib.rs", "content": "pub mod user;\npub fn sum(a: i32, b: i32) -> i32 { a + b }\n"}],
                    "text": "renamed add to sum"
                },
                {
                    "contains": "Execute task T2",
                    "delayMs": 8000,
                    "writes": [{"path": "src/user.rs", "content": "pub fn two() -> i32 { crate::add(1, 1) }\n"}],
                    "text": "added a caller"
                }
            ]),
        );
        let svc = MissionService::new(&forge);
        let m = svc
            .create(p.id.as_str().into(), "".into(), "重命名与新增调用并行".into(), Some("quick".into()), Some(3), json!({"confirmMode": "auto", "maxAgents": 2}), json!({}), "test", None)
            .unwrap()
            .id;
        let card = |id: &str, objective: &str, file: &str| -> super::events::TaskCard {
            serde_json::from_value(json!({"id": id, "objective": objective, "dependsOn": [], "writeScope": [file], "risk": "low", "verifyLevel": 1})).unwrap()
        };
        let tasks = vec![card("T1", "将 add 重命名为 sum", "src/lib.rs"), card("T2", "在 user.rs 调用加法", "src/user.rs")];
        svc.execute(&m, Command::AddTasks { plan_version: 1, tasks }, "test", None).unwrap();
        start_and_schedule(&forge, &m);
        let done = wait_for(&forge, &m, Duration::from_secs(90), "combined verification mission completed", |st| st.status == "completed");
        let trace = trace_texts(&forge, &m);
        assert!(trace.contains("正在验证合并后的结果"), "second result must be verified on the combined tree: {trace}");
        assert!(done.attempts.iter().filter(|a| a.task_id.as_deref() == Some("T2")).count() >= 2, "the combined failure must send T2 back");
        assert_eq!(std::fs::read_to_string(ws.join("src/user.rs")).unwrap(), "pub fn two() -> i32 { crate::sum(1, 1) }\n");
        assert!(std::fs::read_to_string(ws.join("src/lib.rs")).unwrap().contains("fn sum"));
    });
    remove_test_dir(&base);
}
