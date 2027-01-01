//! M3 acceptance tests: Lander serialized exclusive landing, human land gate,
//! commitBranch/local bare push, CAS protection, targeted messages & bounded peer
//! exchange, Backlog claim gate, and `policy.org` landing/claim/communication snapshot.
//!
//! Written BEFORE production implementation against the public M3 contract only.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::decide::{decide, Command};
use forge_mission::events::{MissionEvent, TaskCard};
use forge_mission::service::MissionService;
use forge_mission::state::{reduce, MissionState};
use serde_json::{json, Value};

use crate::mission::runner_e2e_tests::E2E_LOCK;

static SEQ_M3: AtomicU64 = AtomicU64::new(1);

fn unique_base_m3(tag: &str) -> PathBuf {
    let n = SEQ_M3.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "forge-m3-{tag}-{}-{}-{n}",
        std::process::id(),
        crate::now_ms()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup_dir_m3(base: &Path) {
    let _ = fs::remove_dir_all(base);
}

fn call_ok_m3(data: &Path, route: &str, params: Value) -> Value {
    match crate::dispatch(route, params, data.to_path_buf()) {
        Ok(s) => serde_json::from_str(&s)
            .unwrap_or_else(|e| panic!("{route} returned non-JSON ok payload ({e}): {s}")),
        Err(e) => panic!("{route} expected Ok, got Err: {e}"),
    }
}

fn call_err_m3(data: &Path, route: &str, params: Value) -> String {
    match crate::dispatch(route, params, data.to_path_buf()) {
        Ok(s) => panic!("{route} expected Err, got Ok({s})"),
        Err(e) => e,
    }
}

fn write_ui_settings_m3(data_dir: &Path) {
    fs::create_dir_all(data_dir).unwrap();
    fs::write(
        data_dir.join("ui-settings.json"),
        json!({
            "model": "fake/model",
            "thinkingLevel": "low",
            "sandboxTier": "workspace",
            "contextMode": false,
            "missionConfirmMode": "auto",
            "onboardingDone": true,
            "autoEvolve": false
        })
        .to_string(),
    )
    .unwrap();
}

fn team_detail_m3(data: &Path, id: &str) -> Value {
    let v = call_ok_m3(data, "/teams/detail", json!({"id": id}));
    assert!(v["team"].is_object(), "/teams/detail returns team: {v}");
    v["team"].clone()
}

fn save_team_m3(data: &Path, params: Value) -> Value {
    let v = call_ok_m3(data, "/teams/save", params);
    assert!(v["team"].is_object(), "/teams/save returns team: {v}");
    v["team"].clone()
}

fn org_team_payload_m3(name: &str, extra: Value) -> Value {
    let mut base = json!({
        "name": name,
        "description": "M3 org landing/claim test team",
        "approverTitle": "M3 Approver",
        "coordination": "lead_worker",
        "maxActiveAgents": 4,
        "allowTemporaryAgents": true,
        "slots": [
            {"slotId": "lead", "agentId": "builtin:engineering-manager", "parentSlot": null, "responsibility": "lead", "required": true, "maxSwarm": 1},
            {"slotId": "executor", "agentId": "builtin:executor", "parentSlot": "lead", "responsibility": "execute", "required": true, "maxSwarm": 3},
            {"slotId": "perf-demon", "agentId": "builtin:perf-demon", "parentSlot": "lead", "responsibility": "perf execute", "required": true, "maxSwarm": 2},
            {"slotId": "lander", "agentId": "builtin:lander", "parentSlot": "lead", "responsibility": "land", "required": false, "maxSwarm": 1}
        ],
        "edges": []
    });
    for (k, v) in extra.as_object().expect("team extra object") {
        base[k] = v.clone();
    }
    base
}

fn slots_only_team_m3(name: &str, slots: Value, landing: Value) -> Value {
    json!({
        "name": name,
        "description": "M3 custom slots team",
        "maxActiveAgents": 4,
        "allowTemporaryAgents": true,
        "slots": slots,
        "edges": [],
        "landing": landing
    })
}

fn git_output_m3(dir: &Path, args: &[&str]) -> std::process::Output {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} in {} failed: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn run_git_m3(dir: &Path, args: &[&str]) {
    git_output_m3(dir, args);
}

fn git_stdout_m3(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git_output_m3(dir, args).stdout)
        .unwrap()
        .trim()
        .to_string()
}

fn git_bare_rev_parse_m3(bare: &Path, rev: &str) -> String {
    let out = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(bare)
        .args(["rev-parse", rev])
        .output()
        .expect("spawn git bare rev-parse");
    assert!(
        out.status.success(),
        "git --git-dir rev-parse {rev} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Initializes git repo on branch `main` with optional committed `src/a.txt`.
fn init_git_repo_m3(ws: &Path, create_a_txt: bool) {
    fs::create_dir_all(ws.join("src")).unwrap();
    if create_a_txt {
        fs::write(ws.join("src/a.txt"), "base-content\n").unwrap();
    }
    run_git_m3(ws, &["init", "-q"]);
    run_git_m3(ws, &["checkout", "-B", "main"]);
    run_git_m3(ws, &["config", "user.email", "m3@t"]);
    run_git_m3(ws, &["config", "user.name", "m3"]);
    run_git_m3(ws, &["config", "commit.gpgsign", "false"]);
    run_git_m3(ws, &["add", "."]);
    run_git_m3(ws, &["commit", "-q", "--allow-empty", "-m", "baseline"]);
}

fn canonicalize_loose_m3(p: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(p) {
        return c;
    }
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p;
    loop {
        match cur.parent() {
            Some(parent) => {
                if let Some(name) = cur.file_name() {
                    suffix.push(name.to_os_string());
                }
                if let Ok(mut c) = fs::canonicalize(parent) {
                    for part in suffix.iter().rev() {
                        c.push(part);
                    }
                    return c;
                }
                cur = parent;
            }
            None => return p.to_path_buf(),
        }
    }
}

fn fake_pi_js_m3(log_file: &Path) -> String {
    let log_literal = serde_json::to_string(&log_file.to_string_lossy().to_string()).unwrap();
    let template = r#"
const fs = require('fs');
const path = require('path');
const readline = require('readline');

const scenarioPath = path.join(__dirname, '..', 'scenario.json');
const LOG_FILE = __LOG_FILE_JS__;
const systems = new Map();
const cwds = new Map();
const pending = new Map();
let counter = 1;

function send(obj) { process.stdout.write(JSON.stringify(obj) + '\n'); }
function respond(id, result) { send({ jsonrpc: '2.0', id, result }); }
function notify(method, params) { send({ jsonrpc: '2.0', method, params }); }
function logEvent(obj) {
  try { fs.appendFileSync(LOG_FILE, JSON.stringify(obj) + '\n'); } catch (e) {}
}

function loadScenario() {
  try { return JSON.parse(fs.readFileSync(scenarioPath, 'utf8')); }
  catch (e) { return { rules: [] }; }
}

function callTool(sid, inv, name, args, tcid) {
  return new Promise((resolve) => {
    const id = 'ftool-' + (++counter);
    const timer = setTimeout(() => { pending.delete(String(id)); resolve({ success: false, error: 'tool timeout ' + name }); }, 30000);
    logEvent({ method: 'tool.execute', params: { sessionId: sid, invocationId: inv, toolName: name, arguments: args } });
    pending.set(String(id), (val, rawMsg) => {
      clearTimeout(timer);
      logEvent({ method: 'tool.result', params: { name, result: val || {} } });
      resolve(val || {});
    });
    send({ jsonrpc: '2.0', id, method: 'tool.execute', params: { sessionId: sid, invocationId: inv, toolCallId: tcid || ('rt-' + counter), name, arguments: args } });
  });
}

async function writeOnce(sid, inv, w, resultPath) {
  const hash = await callTool(sid, inv, 'read_file', { path: w.path })
    .then(r => (r && r.success && r.metadata && typeof r.metadata.sha256 === 'string') ? r.metadata.sha256 : null);
  const writeArgs = { path: w.path, content: w.content };
  if (hash) writeArgs.expected_hash = hash;
  const tcid = 'tc-' + (++counter);
  notify('agent.toolStarted', { sessionId: sid, invocationId: inv, name: 'write_file', toolCallId: tcid, arguments: { path: w.path } });
  const res = await callTool(sid, inv, 'write_file', writeArgs, tcid);
  const ok = !!(res && res.success === true);
  notify('agent.toolFinished', { sessionId: sid, invocationId: inv, name: 'write_file', toolCallId: tcid, isError: !ok });
  if (resultPath) {
    const cwdDir = cwds.has(sid) ? cwds.get(sid) : null;
    const inWsContent = (cwdDir && fs.existsSync(path.join(cwdDir, w.path)))
      ? fs.readFileSync(path.join(cwdDir, w.path), 'utf8') : null;
    const mainContent = (w.mainRootAbsPath && fs.existsSync(w.mainRootAbsPath))
      ? fs.readFileSync(w.mainRootAbsPath, 'utf8') : null;
    fs.writeFileSync(resultPath, JSON.stringify({
      success: ok,
      result: res || null,
      cwd: cwdDir,
      inCwdContent: inWsContent,
      mainRootContentDuringRun: mainContent
    }));
  }
  return res;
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
        cwds.set(sid, msg.params.cwd || '');
        const pdir = msg.params.persistence && msg.params.persistence.directory;
        if (pdir) {
          fs.mkdirSync(pdir, { recursive: true });
          if (fs.readdirSync(pdir).length === 0) {
            fs.writeFileSync(path.join(pdir, 'session-' + sid + '.jsonl'), JSON.stringify({ type: 'session', id: sid }) + '\n');
          }
        }
        logEvent({ method: 'session.create', params: msg.params });
        respond(msg.id, { sessionId: sid, model: null, sessionFile: null });
        return;
      }
      case 'session.prompt': {
        const p = msg.params;
        logEvent({ method: 'session.prompt', params: p });
        respond(msg.id, { accepted: true, invocationId: p.invocationId });
        const hay = String(p.message || '') + '\n' + String(systems.get(p.sessionId) || '');
        const scen = loadScenario();
        const rule = (scen.rules || []).find(r => !r.contains || hay.includes(r.contains)) || { text: '{"ok":true}' };
        setTimeout(async () => {
          try {
            if (rule.writeProbe) {
              await writeOnce(p.sessionId, p.invocationId, rule.writeProbe, rule.writeProbe.resultPath);
            }
            if (rule.writes && rule.writes.length) {
              for (const w of rule.writes) {
                await writeOnce(p.sessionId, p.invocationId, w, w.resultPath || null);
              }
            }
            if (rule.text) notify('agent.textDelta', { sessionId: p.sessionId, invocationId: p.invocationId, text: rule.text });
            notify('agent.completed', { sessionId: p.sessionId, invocationId: p.invocationId });
          } catch (err) {
            notify('agent.failed', { sessionId: p.sessionId, invocationId: p.invocationId, error: String(err) });
          }
        }, rule.delayMs || 40);
        return;
      }
      case 'session.steer':
        logEvent({ method: 'session.steer', params: msg.params });
        respond(msg.id, { steered: true });
        return;
      default:
        respond(msg.id, {});
        return;
    }
  }
  if (msg.id !== undefined && !msg.method) {
    const key = String(msg.id);
    if (pending.has(key)) {
      const cb = pending.get(key);
      pending.delete(key);
      const res = msg.result !== undefined ? msg.result : (msg.error ? { success: false, error: msg.error } : {});
      cb(res, msg);
    }
  }
});
"#;
    template.replace("__LOG_FILE_JS__", &log_literal)
}

fn set_fake_rules_m3(rt_dir: &Path, rules: Value) {
    fs::write(
        rt_dir.join("scenario.json"),
        json!({ "rules": rules }).to_string(),
    )
    .unwrap();
}

fn setup_fake_pi_files_m3(base: &Path, data_dir: &Path) -> (PathBuf, PathBuf) {
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m3-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings_m3(data_dir);
    fs::write(rt_dir.join("dist/main.js"), fake_pi_js_m3(&log_file)).unwrap();
    (rt_dir, log_file)
}

fn read_log_lines_m3(log_file: &Path) -> Vec<Value> {
    fs::read_to_string(log_file)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn read_probe_m3(path: &Path) -> Value {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("expected probe file {} to exist: {e}", path.display()));
    serde_json::from_str(&raw).expect("probe JSON valid")
}

fn wait_state_m3<F: Fn(&MissionState) -> bool>(
    forge: &Arc<Forge>,
    mid: &str,
    timeout: Duration,
    label: &str,
    pred: F,
) -> MissionState {
    let svc = MissionService::new(forge);
    let start = Instant::now();
    let mut last = String::new();
    while start.elapsed() < timeout {
        if let Ok(st) = svc.state(mid) {
            last = format!(
                "status={} pause={:?} tasks={:?} attempts={:?} inbox={:?}",
                st.status,
                st.pause_reason,
                st.tasks
                    .iter()
                    .map(|t| (&t.id, &t.status))
                    .collect::<Vec<_>>(),
                st.attempts
                    .iter()
                    .map(|a| (&a.id, &a.status, &a.reason))
                    .collect::<Vec<_>>(),
                st.inbox
                    .iter()
                    .map(|i| (&i.kind, &i.status))
                    .collect::<Vec<_>>()
            );
            if pred(&st) {
                return st;
            }
            crate::mission::runner::schedule(forge, &st);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    panic!("timed out waiting for {label} on {mid}; last: {last}");
}

fn pure_task_json_m3(id: &str, slot: &str, scope: &str, status: &str, output_kind: &str) -> Value {
    json!({
        "id": id,
        "planVersion": 1,
        "card": {
            "id": id,
            "objective": format!("objective {id}"),
            "kind": "feature",
            "dependsOn": [],
            "readScope": [],
            "writeScope": if scope.is_empty() { json!([]) } else { json!([scope]) },
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "slotId": slot,
            "outputKind": output_kind
        },
        "status": status,
        "risk": "low",
        "verifyLevel": 1,
        "attempts": 0,
        "branch": Value::Null,
        "est": {}
    })
}

fn running_attempt_json_m3(id: &str, task_id: &str) -> Value {
    json!({
        "id": id,
        "taskId": task_id,
        "stageId": "stage-implement",
        "role": "worker",
        "profile": "worker",
        "model": Value::Null,
        "variant": Value::Null,
        "status": "running",
        "runId": Value::Null,
        "snapStart": Value::Null,
        "snapEnd": Value::Null,
        "tokens": 0,
        "cost": 0.0,
        "startedAt": 1000,
        "endedAt": Value::Null
    })
}

fn base_pure_state_value_m3() -> Value {
    json!({
        "id": "m3-pure-state",
        "projectId": "proj-m3-pure",
        "title": "m3 pure state",
        "objective": "m3 pure objective",
        "pipeline": "quick",
        "autonomy": 3,
        "status": "running",
        "priority": 0,
        "policy": {
            "maxAgents": 4,
            "org": {
                "maxActiveAgents": 4,
                "claimGate": false,
                "slots": [
                    {"slotId": "alpha", "agentId": "builtin:executor", "maxSwarm": 2},
                    {"slotId": "beta", "agentId": "builtin:executor", "maxSwarm": 2}
                ]
            }
        },
        "budget": {},
        "planVersion": 1,
        "stages": [{"id": "stage-implement", "kind": "implement", "seq": 1, "status": "running", "iteration": 1, "checkpoint": Value::Null}],
        "tasks": [],
        "attempts": [],
        "gates": [],
        "inbox": [],
        "createdAt": 1,
        "updatedAt": 1,
        "lastSeq": 1
    })
}

fn fold_events_m3(st: &mut MissionState, events: &[MissionEvent]) {
    let mut seq = st.last_seq + 1;
    let ts = 1_700_000_000_000i64;
    for ev in events {
        reduce(st, ev, seq, ts);
        seq += 1;
    }
}

fn steered_events_for_m3<'a>(events: &'a [MissionEvent], attempt_id: &str) -> Vec<&'a str> {
    events
        .iter()
        .filter_map(|e| match e {
            MissionEvent::AttemptSteered {
                attempt_id: id,
                message,
            } if id == attempt_id => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

fn count_queued_task_m3(events: &[MissionEvent], task_id: &str) -> usize {
    events
        .iter()
        .filter_map(|e| match e {
            MissionEvent::AttemptQueued { attempt } => Some(attempt.task_id.as_str()),
            _ => None,
        })
        .filter(|tid| *tid == task_id)
        .count()
}

fn create_org_draft_m3(
    forge: &Arc<Forge>,
    ws: &Path,
    team_id: &str,
    cards: Vec<Value>,
) -> (String, MissionState) {
    fs::create_dir_all(ws).unwrap();
    let proj = forge.projects.open_project(ws).unwrap();
    let svc = MissionService::new(forge);
    let mid = svc
        .create(
            proj.id.as_str().to_string(),
            "".into(),
            "M3 targeted notes objective".into(),
            Some("quick".into()),
            Some(3),
            json!({
                "teamTemplateId": team_id,
                "confirmMode": "auto",
                "autoVerify": false,
                "approvalPolicy": "allow",
                "maxAgents": 4
            }),
            json!({}),
            "test",
            None,
        )
        .unwrap()
        .id;
    if !cards.is_empty() {
        let tasks: Vec<TaskCard> = cards
            .into_iter()
            .map(|c| serde_json::from_value(c).expect("TaskCard deserializes"))
            .collect();
        svc.execute(
            &mid,
            Command::AddTasks {
                plan_version: 1,
                tasks,
            },
            "test",
            None,
        )
        .expect("AddTasks on draft org mission succeeds");
    }
    let st = svc.state(&mid).unwrap();
    (mid, st)
}

fn card_m3(id: &str, slot: &str, scope: &str, objective: &str, output_kind: &str) -> Value {
    json!({
        "id": id,
        "objective": objective,
        "kind": "feature",
        "dependsOn": [],
        "readScope": [],
        "writeScope": if scope.is_empty() { json!([]) } else { json!([scope]) },
        "risk": "low",
        "verifyLevel": 1,
        "profile": "worker",
        "slotId": slot,
        "outputKind": output_kind
    })
}

fn cancel_mission_best_effort_m3(data: &Path, mid: &str) {
    let _ = crate::dispatch("/mission/cancel", json!({"id": mid}), data.to_path_buf());
}

// ===========================================================================
// M3-01: landing & claimGate roundtrip, defaults, policy.org snapshot
// ===========================================================================

#[test]
fn m3_01_landing_claim_gate_roundtrip_defaults_and_policy_org_snapshot() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-01");
    let data = base.join("data");
    write_ui_settings_m3(&data);
    let forge = crate::forge_for(&data).unwrap();

    let team_a = save_team_m3(
        &data,
        org_team_payload_m3(
            "M3-01 Explicit Team A",
            json!({
                "landing": {
                    "mode": "commitBranch",
                    "approval": "human",
                    "targetBranch": "main",
                    "allowPush": false
                },
                "claimGate": true
            }),
        ),
    );
    let id_a = team_a["id"].as_str().unwrap().to_string();
    let detail_a = team_detail_m3(&data, &id_a);
    assert_eq!(detail_a["landing"]["mode"], json!("commitBranch"));
    assert_eq!(detail_a["landing"]["approval"], json!("human"));
    assert_eq!(detail_a["landing"]["targetBranch"], json!("main"));
    assert_eq!(detail_a["landing"]["allowPush"], json!(false));
    assert_eq!(detail_a["claimGate"], json!(true));

    let team_b = save_team_m3(
        &data,
        org_team_payload_m3("M3-01 Default Team B", json!({})),
    );
    let id_b = team_b["id"].as_str().unwrap().to_string();
    let detail_b = team_detail_m3(&data, &id_b);
    assert!(
        detail_b["landing"].is_object(),
        "default landing non-null object: {detail_b}"
    );
    assert_eq!(detail_b["landing"]["mode"], json!("workspaceFiles"));
    assert_eq!(detail_b["landing"]["approval"], json!("auto"));
    assert_eq!(detail_b["landing"]["allowPush"], json!(false));
    assert_eq!(detail_b["claimGate"], json!(false));

    let ws = base.join("ws");
    fs::create_dir_all(&ws).unwrap();
    let proj = forge.projects.open_project(&ws).unwrap();
    let res_bridge = call_ok_m3(
        &data,
        "/mission/create",
        json!({
            "projectId": proj.id.as_str(),
            "objective": "M3-01 bridge policy.org snapshot check",
            "pipeline": "quick",
            "policy": {"teamTemplateId": id_a, "confirmMode": "auto"}
        }),
    );
    let mid_bridge = res_bridge["mission"]["id"]
        .as_str()
        .or_else(|| res_bridge["id"].as_str())
        .expect("/mission/create returns mission id")
        .to_string();
    let svc = MissionService::new(&forge);
    let st_bridge = svc.state(&mid_bridge).unwrap();
    assert_eq!(
        st_bridge.policy["org"]["landing"]["mode"],
        json!("commitBranch")
    );
    assert_eq!(
        st_bridge.policy["org"]["landing"]["approval"],
        json!("human")
    );
    assert_eq!(st_bridge.policy["org"]["claimGate"], json!(true));
    assert!(
        st_bridge.policy["org"]["communication"]["maxFollowupsPerQuestion"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "policy.org.communication.maxFollowupsPerQuestion positive integer: {}",
        st_bridge.policy["org"]
    );
    assert!(
        st_bridge.policy["org"]["communication"]["maxQuestionDepth"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "policy.org.communication.maxQuestionDepth positive integer: {}",
        st_bridge.policy["org"]
    );

    let mid_svc = svc
        .create(
            proj.id.as_str().into(),
            "".into(),
            "M3-01 svc.create policy.org snapshot".into(),
            Some("quick".into()),
            Some(3),
            json!({"teamTemplateId": id_a, "confirmMode": "auto"}),
            json!({}),
            "test",
            None,
        )
        .unwrap()
        .id;
    let st_svc = svc.state(&mid_svc).unwrap();
    assert_eq!(
        st_svc.policy["org"]["landing"]["mode"],
        json!("commitBranch")
    );
    assert_eq!(st_svc.policy["org"]["landing"]["approval"], json!("human"));
    assert_eq!(st_svc.policy["org"]["claimGate"], json!(true));

    drop(svc);
    drop(forge);
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-02: push / landing validation guards
// ===========================================================================

#[test]
fn m3_02_landing_validation_guards_allow_push_mode_approval_target_branch() {
    let base = unique_base_m3("m3-02");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();

    let base_payload = org_team_payload_m3(
        "M3-02 Guard Team",
        json!({
            "landing": {"mode": "workspaceFiles", "approval": "auto", "allowPush": false}
        }),
    );
    let t1 = save_team_m3(&data, base_payload.clone());
    let tid = t1["id"].as_str().unwrap().to_string();
    assert_eq!(t1["revision"], json!(1));

    let invalid_landings = [
        json!({"mode": "workspaceFiles", "approval": "auto", "allowPush": true}),
        json!({"mode": "workspaceFiles", "approval": "human", "allowPush": true}),
        json!({"mode": "bogus", "approval": "auto", "allowPush": false}),
        json!({"mode": "workspaceFiles", "approval": "bogus", "allowPush": false}),
        json!({"mode": "workspaceFiles", "approval": "auto", "targetBranch": "   ", "allowPush": false}),
    ];
    for (idx, bad_landing) in invalid_landings.into_iter().enumerate() {
        let mut upd = base_payload.clone();
        upd["id"] = json!(tid);
        upd["baseRevision"] = json!(1);
        upd["landing"] = bad_landing.clone();
        let _err = call_err_m3(&data, "/teams/save", upd);
        let d = team_detail_m3(&data, &tid);
        assert_eq!(
            d["revision"],
            json!(1),
            "invalid case {idx} must not bump revision"
        );
        assert_eq!(
            d["landing"]["allowPush"],
            json!(false),
            "invalid case {idx} must leave allowPush false"
        );
    }

    let mut ok_upd = base_payload.clone();
    ok_upd["id"] = json!(tid);
    ok_upd["baseRevision"] = json!(1);
    ok_upd["landing"] = json!({
        "mode": "commitBranch",
        "approval": "human",
        "targetBranch": "main",
        "allowPush": true
    });
    let saved_ok = save_team_m3(&data, ok_upd);
    assert_eq!(saved_ok["revision"], json!(2));
    let detail_ok = team_detail_m3(&data, &tid);
    assert_eq!(detail_ok["revision"], json!(2));
    assert_eq!(detail_ok["landing"]["allowPush"], json!(true));

    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-03: Lander exclusive serialized landing for 2 parallel write tasks
// ===========================================================================

#[test]
fn m3_03_lander_serializes_parallel_org_write_landings_and_audits() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-03");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);

    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);
    assert!(!ws.join("src/e.txt").exists() && !ws.join("src/p.txt").exists());

    let e_content = "exec-content-new-unique-111\n";
    let p_content = "perf-content-new-unique-222\n";
    let probe_e = base.join("probe-e.json");
    let probe_p = base.join("probe-p.json");

    let planner_payload = json!({
        "tasks": [
            {
                "id": "E1",
                "objective": "M3_03_EXEC_TASK_OBJ write e",
                "slotId": "executor",
                "agentId": "builtin:executor",
                "dependsOn": [],
                "writeScope": ["src/e.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            },
            {
                "id": "P1",
                "objective": "M3_03_PERF_TASK_OBJ write p",
                "slotId": "perf-demon",
                "agentId": "builtin:perf-demon",
                "dependsOn": [],
                "writeScope": ["src/p.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }
        ]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M3_03_PERF_TASK_OBJ",
                "delayMs": 150,
                "writeProbe": {
                    "path": "src/p.txt",
                    "content": p_content,
                    "mainRootAbsPath": ws.join("src/p.txt").to_string_lossy().to_string(),
                    "resultPath": probe_p.to_string_lossy().to_string()
                },
                "text": "p done"
            },
            {
                "contains": "M3_03_EXEC_TASK_OBJ",
                "delayMs": 150,
                "writeProbe": {
                    "path": "src/e.txt",
                    "content": e_content,
                    "mainRootAbsPath": ws.join("src/e.txt").to_string_lossy().to_string(),
                    "resultPath": probe_e.to_string_lossy().to_string()
                },
                "text": "e done"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-03");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(
            &data_dir,
            org_team_payload_m3(
                "M3-03 Explicit Default Landing Org",
                json!({
                    "landing": {"mode": "workspaceFiles", "approval": "auto", "allowPush": false}
                }),
            ),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-03 parallel org writes".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "approvalPolicy": "allow",
                    "autoVerify": false,
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        let done = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(45),
            "M3-03 completed with E1/P1 merged",
            |st| {
                st.status == "completed"
                    && st.tasks.iter().any(|t| t.id == "E1" && t.status == "merged")
                    && st.tasks.iter().any(|t| t.id == "P1" && t.status == "merged")
            },
        );
        for tid_t in ["E1", "P1"] {
            assert_eq!(
                done.tasks.iter().find(|t| t.id == tid_t).unwrap().status,
                "merged"
            );
        }

        let pe = read_probe_m3(&probe_e);
        let pp = read_probe_m3(&probe_p);
        for (label, probe, new_c) in [("E1", &pe, e_content), ("P1", &pp, p_content)] {
            assert_eq!(probe["success"], json!(true), "{label} writeProbe succeeded: {probe}");
            assert_eq!(probe["inCwdContent"], json!(new_c), "{label} wrote in own worktree");
            let during = probe["mainRootContentDuringRun"]
                .as_str()
                .unwrap_or("");
            assert!(
                !during.contains(new_c.trim()),
                "{label} new content must NOT be on main root during worker run: {during}"
            );
            let cwd_s = probe["cwd"].as_str().expect("probe cwd string");
            assert_ne!(
                canonicalize_loose_m3(Path::new(cwd_s)),
                fs::canonicalize(&ws).unwrap(),
                "{label} worker cwd isolated from main root"
            );
        }

        assert_eq!(
            fs::read_to_string(ws.join("src/e.txt")).unwrap(),
            e_content,
            "E1 landed on main root"
        );
        assert_eq!(
            fs::read_to_string(ws.join("src/p.txt")).unwrap(),
            p_content,
            "P1 landed on main root"
        );

        let lander_entries: Vec<&forge_mission::state::BlackboardEntry> = done
            .blackboard
            .iter()
            .filter(|b| {
                b.author == "lander" && b.kind == "fact" && b.key.starts_with("lander/")
            })
            .collect();
        assert!(lander_entries.len() >= 2, "at least 2 lander fact audit entries: {:?}", lander_entries.iter().map(|b| &b.key).collect::<Vec<_>>());
        let entry_for = |task_id: &str| -> &forge_mission::state::BlackboardEntry {
            let matches: Vec<_> = lander_entries
                .iter()
                .copied()
                .filter(|b| b.value["taskId"] == json!(task_id))
                .collect();
            assert!(
                !matches.is_empty(),
                "expected lander audit entry for {task_id} (all lander entries: {:?})",
                lander_entries.iter().map(|b| &b.value).collect::<Vec<_>>()
            );
            *matches.last().unwrap()
        };
        let eb = entry_for("E1");
        let pb = entry_for("P1");
        let e_start = eb.value["startedAtMicros"].as_u64().expect("E1 startedAtMicros u64");
        let e_fin = eb.value["finishedAtMicros"].as_u64().expect("E1 finishedAtMicros u64");
        let p_start = pb.value["startedAtMicros"].as_u64().expect("P1 startedAtMicros u64");
        let p_fin = pb.value["finishedAtMicros"].as_u64().expect("P1 finishedAtMicros u64");
        assert!(e_start <= e_fin, "E1 startedAtMicros <= finishedAtMicros");
        assert!(p_start <= p_fin, "P1 startedAtMicros <= finishedAtMicros");
        assert!(
            e_fin <= p_start || p_fin <= e_start,
            "Lander intervals must be non-overlapping (serialized): E1 [{e_start},{e_fin}] P1 [{p_start},{p_fin}]"
        );

        let wt_text = git_stdout_m3(&ws, &["worktree", "list", "--porcelain"]);
        let wt_count = wt_text.lines().filter(|l| l.starts_with("worktree ")).count();
        assert_eq!(wt_count, 1, "only main worktree remains:\n{wt_text}");

        cancel_mission_best_effort_m3(&data_dir, &mid);
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-04: Lander human gate approve vs reject via /mission/answer
// ===========================================================================

fn setup_human_gate_mission_m3(
    forge: &Arc<Forge>,
    ws: &Path,
    team_id: &str,
    task_id: &str,
) -> String {
    let proj = forge.projects.open_project(ws).unwrap();
    let svc = MissionService::new(forge);
    let mid = svc
        .create(
            proj.id.as_str().into(),
            "".into(),
            format!("M3 human gate mission {task_id}"),
            Some("quick".into()),
            Some(3),
            json!({
                "teamTemplateId": team_id,
                "confirmMode": "auto",
                "approvalPolicy": "allow",
                "autoVerify": false,
                "isolation": "worktree",
                "alwaysPlan": true,
                "maxAgents": 2
            }),
            json!({}),
            "test",
            None,
        )
        .unwrap()
        .id;
    let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
    crate::mission::runner::schedule(forge, &st0);
    mid
}

fn human_team_payload_m3(name: &str) -> Value {
    slots_only_team_m3(
        name,
        json!([
            {"slotId": "executor", "agentId": "builtin:executor", "responsibility": "execute", "maxSwarm": 2},
            {"slotId": "lander", "agentId": "builtin:lander", "responsibility": "land", "maxSwarm": 1}
        ]),
        json!({"mode": "workspaceFiles", "approval": "human", "allowPush": false}),
    )
}

#[test]
fn m3_04_lander_human_gate_approve_lands_main() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-04-approve");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let probe_out = base.join("approve-probe.json");
    let planner_payload = json!({
        "tasks": [{
            "id": "W_APPROVE",
            "objective": "M3_04_APPROVE_OBJ write approved",
            "slotId": "executor",
            "agentId": "builtin:executor",
            "dependsOn": [],
            "writeScope": ["src/approved.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "outputKind": "patch"
        }]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M3_04_APPROVE_OBJ",
                "writeProbe": {
                    "path": "src/approved.txt",
                    "content": "approved-content-ok\n",
                    "mainRootAbsPath": ws.join("src/approved.txt").to_string_lossy().to_string(),
                    "resultPath": probe_out.to_string_lossy().to_string()
                },
                "text": "worker finished approved write"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-04 approve");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(&data_dir, human_team_payload_m3("M3-04 Human Approve Team"));
        let tid = team["id"].as_str().unwrap().to_string();
        assert_eq!(
            team_detail_m3(&data_dir, &tid)["landing"]["approval"],
            json!("human")
        );

        let mid = setup_human_gate_mission_m3(&forge, &ws, &tid, "W_APPROVE");
        let st_open = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(25),
            "open lander_approval inbox item",
            |st| {
                st.inbox
                    .iter()
                    .any(|i| i.kind == "lander_approval" && i.status == "open")
            },
        );
        let item = st_open
            .inbox
            .iter()
            .find(|i| i.kind == "lander_approval" && i.status == "open")
            .expect("open lander_approval item present");
        assert_eq!(item.blocking, false, "lander_approval blocking=false");
        assert!(!item.payload["taskId"].is_null(), "payload taskId present");
        assert!(
            !item.payload["attemptId"].is_null(),
            "payload attemptId present"
        );
        assert!(
            !ws.join("src/approved.txt").exists(),
            "main file must NOT exist before human approval"
        );
        assert_ne!(
            st_open
                .tasks
                .iter()
                .find(|t| t.id == "W_APPROVE")
                .unwrap()
                .status,
            "merged",
            "task not merged before approval"
        );
        let item_id = item.id.clone();

        let ans = crate::dispatch(
            "/mission/answer",
            json!({"id": mid, "itemId": item_id, "answer": "approve"}),
            data_dir.clone(),
        );
        assert!(ans.is_ok(), "/mission/answer approve must succeed: {ans:?}");

        let done = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(20),
            "W_APPROVE merged after approve",
            |st| {
                st.tasks
                    .iter()
                    .any(|t| t.id == "W_APPROVE" && t.status == "merged")
            },
        );
        assert_eq!(
            done.tasks
                .iter()
                .find(|t| t.id == "W_APPROVE")
                .unwrap()
                .status,
            "merged"
        );
        assert_eq!(
            fs::read_to_string(ws.join("src/approved.txt")).unwrap(),
            "approved-content-ok\n"
        );
        cancel_mission_best_effort_m3(&data_dir, &mid);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

#[test]
fn m3_04_lander_human_gate_reject_fails_without_landing() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-04-reject");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let planner_payload = json!({
        "tasks": [{
            "id": "W_REJECT",
            "objective": "M3_04_REJECT_OBJ write rejected",
            "slotId": "executor",
            "agentId": "builtin:executor",
            "dependsOn": [],
            "writeScope": ["src/rejected.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "outputKind": "patch"
        }]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M3_04_REJECT_OBJ",
                "writeProbe": {
                    "path": "src/rejected.txt",
                    "content": "rejected-content-must-not-land\n",
                    "mainRootAbsPath": ws.join("src/rejected.txt").to_string_lossy().to_string()
                },
                "text": "worker finished rejected write"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-04 reject");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(&data_dir, human_team_payload_m3("M3-04 Human Reject Team"));
        let tid = team["id"].as_str().unwrap().to_string();

        let mid = setup_human_gate_mission_m3(&forge, &ws, &tid, "W_REJECT");
        let st_open = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(25),
            "open lander_approval inbox item for reject",
            |st| {
                st.inbox
                    .iter()
                    .any(|i| i.kind == "lander_approval" && i.status == "open")
            },
        );
        let item = st_open
            .inbox
            .iter()
            .find(|i| i.kind == "lander_approval" && i.status == "open")
            .unwrap();
        assert!(
            !ws.join("src/rejected.txt").exists(),
            "file absent before reject"
        );
        assert_ne!(
            st_open
                .tasks
                .iter()
                .find(|t| t.id == "W_REJECT")
                .unwrap()
                .status,
            "merged"
        );
        let item_id = item.id.clone();

        let ans = crate::dispatch(
            "/mission/answer",
            json!({"id": mid, "itemId": item_id, "answer": "reject"}),
            data_dir.clone(),
        );
        assert!(
            ans.is_ok(),
            "/mission/answer reject must return Ok: {ans:?}"
        );

        let svc = MissionService::new(&forge);
        let start = Instant::now();
        let mut last_status = String::new();
        let mut failed_ok = false;
        while start.elapsed() < Duration::from_secs(20) {
            if let Ok(st) = svc.state(&mid) {
                let tstatus = &st.tasks.iter().find(|t| t.id == "W_REJECT").unwrap().status;
                last_status = format!("task={tstatus} mission={}", st.status);
                assert_ne!(tstatus, "merged", "rejected task must NEVER become merged");
                if tstatus == "failed" {
                    failed_ok = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        assert!(
            failed_ok,
            "rejected task must reach status failed: {last_status}"
        );
        assert!(
            !ws.join("src/rejected.txt").exists(),
            "main file must still be absent after reject"
        );
        cancel_mission_best_effort_m3(&data_dir, &mid);
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-05: commitBranch target branch commit + missing target branch refusal
// ===========================================================================

#[test]
fn m3_05_commit_branch_mode_commits_and_refuses_missing_target_branch() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-05");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let planner_a = json!({
        "tasks": [{
            "id": "CB1",
            "objective": "M3_05_CB_COMMIT_OBJ modify a.txt",
            "slotId": "executor",
            "agentId": "builtin:executor",
            "dependsOn": [],
            "writeScope": ["src/a.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "outputKind": "patch"
        }]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_a.to_string()},
            {
                "contains": "M3_05_CB_COMMIT_OBJ",
                "writeProbe": {
                    "path": "src/a.txt",
                    "content": "commit-branch-content\n",
                    "mainRootAbsPath": ws.join("src/a.txt").to_string_lossy().to_string()
                },
                "text": "cb wrote"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-05");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(
            &data_dir,
            org_team_payload_m3(
                "M3-05 Commit Branch Team",
                json!({
                    "landing": {"mode": "commitBranch", "approval": "auto", "targetBranch": "main", "allowPush": false}
                }),
            ),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        let baseline_count: u64 = git_stdout_m3(&ws, &["rev-list", "--count", "HEAD"])
            .parse()
            .unwrap();
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid_a = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-05 commit branch case A".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "approvalPolicy": "allow",
                    "autoVerify": false,
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid_a, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);
        let done_a = wait_state_m3(
            &forge,
            &mid_a,
            Duration::from_secs(30),
            "CB1 merged in commitBranch mode",
            |st| st.tasks.iter().any(|t| t.id == "CB1" && t.status == "merged"),
        );
        assert_eq!(
            done_a.tasks.iter().find(|t| t.id == "CB1").unwrap().status,
            "merged"
        );
        assert_eq!(
            fs::read_to_string(ws.join("src/a.txt")).unwrap(),
            "commit-branch-content\n"
        );
        assert_eq!(
            git_stdout_m3(&ws, &["status", "--porcelain", "--", "src/a.txt"]),
            "",
            "src/a.txt must be committed (clean worktree file status)"
        );
        let subject = git_stdout_m3(&ws, &["log", "-1", "--format=%s"]).to_lowercase();
        assert!(
            subject.contains("lander"),
            "Lander commit subject must mention lander, got: {subject}"
        );
        let author = git_stdout_m3(&ws, &["log", "-1", "--format=%an <%ae>"]);
        assert_eq!(
            author, "m3 <m3@t>",
            "Lander commit must use the repository git identity"
        );
        let after_count: u64 = git_stdout_m3(&ws, &["rev-list", "--count", "HEAD"])
            .parse()
            .unwrap();
        assert!(after_count > baseline_count, "commit count increased");

        // Case B: non-existent targetBranch must never merge and never move branch/HEAD.
        let team_b = save_team_m3(
            &data_dir,
            org_team_payload_m3(
                "M3-05 Missing Target Branch Team",
                json!({
                    "landing": {"mode": "commitBranch", "approval": "auto", "targetBranch": "does-not-exist-branch", "allowPush": false}
                }),
            ),
        );
        let tid_b = team_b["id"].as_str().unwrap().to_string();
        let planner_b = json!({
            "tasks": [{
                "id": "CB_BAD",
                "objective": "M3_05_CB_BAD_OBJ modify a.txt",
                "slotId": "executor",
                "agentId": "builtin:executor",
                "dependsOn": [],
                "writeScope": ["src/a.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }]
        });
        set_fake_rules_m3(
            &rt_dir,
            json!([
                {"contains": "Produce the JSON task plan", "text": planner_b.to_string()},
                {
                    "contains": "M3_05_CB_BAD_OBJ",
                    "writeProbe": {
                        "path": "src/a.txt",
                        "content": "should-not-be-committed-bad-branch\n",
                        "mainRootAbsPath": ws.join("src/a.txt").to_string_lossy().to_string()
                    },
                    "text": "cb bad wrote"
                }
            ]),
        );
        let branch_before = git_stdout_m3(&ws, &["symbolic-ref", "--short", "HEAD"]);
        let sha_before = git_stdout_m3(&ws, &["rev-parse", "HEAD"]);
        let mid_b = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-05 commit branch case B".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid_b,
                    "confirmMode": "auto",
                    "approvalPolicy": "allow",
                    "autoVerify": false,
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let stb0 = svc.execute(&mid_b, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &stb0);

        let start = Instant::now();
        let mut stopped_for_branch_failure = false;
        let mut last_desc = String::new();
        while start.elapsed() < Duration::from_secs(20) {
            if let Ok(st) = svc.state(&mid_b) {
                let ts = st.tasks.iter().find(|t| t.id == "CB_BAD").map(|t| t.status.as_str()).unwrap_or("pending");
                last_desc = format!("task={ts} mission={}", st.status);
                assert_ne!(ts, "merged", "task on non-existent targetBranch must NEVER merge");
                if ts == "failed" || st.status == "paused" || st.status == "failed" {
                    stopped_for_branch_failure = true;
                    break;
                }
                crate::mission::runner::schedule(&forge, &st);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        assert!(
            stopped_for_branch_failure,
            "expected task failed or mission paused/failed for missing target branch: {last_desc}"
        );
        assert_eq!(
            git_stdout_m3(&ws, &["symbolic-ref", "--short", "HEAD"]),
            branch_before,
            "current branch unchanged"
        );
        assert_eq!(
            git_stdout_m3(&ws, &["rev-parse", "HEAD"]),
            sha_before,
            "HEAD sha unchanged on missing targetBranch"
        );
        cancel_mission_best_effort_m3(&data_dir, &mid_a);
        cancel_mission_best_effort_m3(&data_dir, &mid_b);
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-06: local bare push gated by human approval (zero network)
// ===========================================================================

#[test]
fn m3_06_local_bare_push_after_human_approval() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-06");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let bare = base.join("remote.git");
    let bare_init = std::process::Command::new("git")
        .args(["init", "--bare", "-q"])
        .arg(&bare)
        .output()
        .expect("git init --bare");
    assert!(bare_init.status.success());
    run_git_m3(&ws, &["remote", "add", "origin", bare.to_str().unwrap()]);
    run_git_m3(&ws, &["push", "-u", "origin", "main"]);
    let bare_sha_initial = git_bare_rev_parse_m3(&bare, "refs/heads/main");

    let planner_payload = json!({
        "tasks": [{
            "id": "PUSH1",
            "objective": "M3_06_PUSH_OBJ modify a.txt for push",
            "slotId": "executor",
            "agentId": "builtin:executor",
            "dependsOn": [],
            "writeScope": ["src/a.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "outputKind": "patch"
        }]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M3_06_PUSH_OBJ",
                "writeProbe": {
                    "path": "src/a.txt",
                    "content": "pushed-commit-content-m3-06\n",
                    "mainRootAbsPath": ws.join("src/a.txt").to_string_lossy().to_string()
                },
                "text": "push worker wrote"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-06");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(
            &data_dir,
            org_team_payload_m3(
                "M3-06 Push Human Team",
                json!({
                    "landing": {"mode": "commitBranch", "approval": "human", "targetBranch": "main", "allowPush": true}
                }),
            ),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        assert_eq!(team_detail_m3(&data_dir, &tid)["landing"]["allowPush"], json!(true));

        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-06 local bare push human gate".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "approvalPolicy": "allow",
                    "autoVerify": false,
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        let st_open = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(25),
            "open lander_approval before push",
            |st| {
                st.inbox
                    .iter()
                    .any(|i| i.kind == "lander_approval" && i.status == "open")
            },
        );
        assert_eq!(git_bare_rev_parse_m3(&bare, "refs/heads/main"), bare_sha_initial);
        assert_eq!(
            fs::read_to_string(ws.join("src/a.txt")).unwrap(),
            "base-content\n",
            "main a.txt not landed before approval"
        );
        let item_id = st_open
            .inbox
            .iter()
            .find(|i| i.kind == "lander_approval" && i.status == "open")
            .unwrap()
            .id
            .clone();
        let ans = crate::dispatch(
            "/mission/answer",
            json!({"id": mid, "itemId": item_id, "answer": "approve"}),
            data_dir.clone(),
        );
        assert!(ans.is_ok(), "approve answer Ok: {ans:?}");

        let start = Instant::now();
        let mut pushed_and_merged = false;
        while start.elapsed() < Duration::from_secs(20) {
            let cur_bare = git_bare_rev_parse_m3(&bare, "refs/heads/main");
            if let Ok(st) = svc.state(&mid) {
                let merged = st
                    .tasks
                    .iter()
                    .any(|t| t.id == "PUSH1" && t.status == "merged");
                if cur_bare != bare_sha_initial && merged {
                    pushed_and_merged = true;
                    break;
                }
                crate::mission::runner::schedule(&forge, &st);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        assert!(pushed_and_merged, "bare sha changed AND PUSH1 merged within 20s");
        let bare_sha_after = git_bare_rev_parse_m3(&bare, "refs/heads/main");
        assert_ne!(bare_sha_after, bare_sha_initial);
        assert_eq!(bare_sha_after, git_stdout_m3(&ws, &["rev-parse", "HEAD"]));

        cancel_mission_best_effort_m3(&data_dir, &mid);
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-07: targeted message decide/reduce + /mission/message bridge routing
// ===========================================================================

#[test]
fn m3_07_targeted_message_pure_decide_and_reduce() {
    let mut st_val = base_pure_state_value_m3();
    st_val["tasks"] = json!([
        pure_task_json_m3("t-a", "alpha", "src/a.txt", "running", "patch"),
        pure_task_json_m3("t-b", "beta", "src/b.txt", "running", "patch")
    ]);
    st_val["attempts"] = json!([
        running_attempt_json_m3("att-a", "t-a"),
        running_attempt_json_m3("att-b", "t-b")
    ]);
    let st: MissionState = serde_json::from_value(st_val).expect("MissionState fixture");
    assert_eq!(
        st.attempts.iter().filter(|a| a.status == "running").count(),
        2,
        "precondition: two running attempts"
    );
    let notes_before = st.directed_notes.len();

    let events = decide(
        Some(&st),
        &Command::SendTargetedMessage {
            text: "MSG_TO_ALPHA_77".into(),
            from_slot: Some("em".into()),
            to_slot: Some("alpha".into()),
        },
    )
    .expect("SendTargetedMessage decide Ok");

    let steer_a = steered_events_for_m3(&events, "att-a");
    assert!(
        steer_a.iter().any(|m| m.contains("MSG_TO_ALPHA_77")),
        "positive control: att-a receives steer containing message: {events:?}"
    );
    assert_eq!(
        steered_events_for_m3(&events, "att-b").len(),
        0,
        "negative control: beta attempt att-b receives ZERO steers: {events:?}"
    );

    let mut next = st.clone();
    fold_events_m3(&mut next, &events);
    assert_eq!(next.directed_notes.len(), notes_before + 1);
    let note = next.directed_notes.last().unwrap();
    assert_eq!(note.to_slot, "alpha");
    assert_eq!(note.from_slot.as_deref(), Some("em"));
    assert_eq!(note.text, "MSG_TO_ALPHA_77");
}

#[test]
fn m3_07_bridge_message_route_to_slot_and_default() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-07-bridge");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let planner_payload = json!({
        "tasks": [
            {
                "id": "BA",
                "objective": "M3_07_BRIDGE_ALPHA_OBJ write ba",
                "slotId": "alpha",
                "agentId": "builtin:executor",
                "dependsOn": [],
                "writeScope": ["src/ba.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            },
            {
                "id": "BB",
                "objective": "M3_07_BRIDGE_BETA_OBJ write bb",
                "slotId": "beta",
                "agentId": "builtin:perf-demon",
                "dependsOn": [],
                "writeScope": ["src/bb.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }
        ]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M3_07_BRIDGE_ALPHA_OBJ",
                "delayMs": 8000,
                "writeProbe": {
                    "path": "src/ba.txt",
                    "content": "ba-late\n",
                    "mainRootAbsPath": ws.join("src/ba.txt").to_string_lossy().to_string()
                },
                "text": "ba done"
            },
            {
                "contains": "M3_07_BRIDGE_BETA_OBJ",
                "delayMs": 8000,
                "writeProbe": {
                    "path": "src/bb.txt",
                    "content": "bb-late\n",
                    "mainRootAbsPath": ws.join("src/bb.txt").to_string_lossy().to_string()
                },
                "text": "bb done"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-07 bridge");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(
            &data_dir,
            slots_only_team_m3(
                "M3-07 Alpha Beta Team",
                json!([
                    {"slotId": "alpha", "agentId": "builtin:executor", "responsibility": "alpha", "maxSwarm": 2},
                    {"slotId": "beta", "agentId": "builtin:perf-demon", "responsibility": "beta", "maxSwarm": 2}
                ]),
                json!({"mode": "workspaceFiles", "approval": "auto", "allowPush": false}),
            ),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-07 bridge targeted message".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "approvalPolicy": "allow",
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        let st_running = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(15),
            "alpha and beta attempts both running",
            |st| {
                let alpha_running = st.attempts.iter().any(|a| {
                    a.status == "running"
                        && a.task_id.as_deref().map_or(false, |tid| {
                            st.tasks.iter().any(|t| {
                                t.id == tid && t.card.slot_id.as_deref() == Some("alpha")
                            })
                        })
                });
                let beta_running = st.attempts.iter().any(|a| {
                    a.status == "running"
                        && a.task_id.as_deref().map_or(false, |tid| {
                            st.tasks.iter().any(|t| {
                                t.id == tid && t.card.slot_id.as_deref() == Some("beta")
                            })
                        })
                });
                alpha_running && beta_running
            },
        );
        let alpha_att_id = st_running
            .attempts
            .iter()
            .find(|a| {
                a.status == "running"
                    && a.task_id.as_deref().map_or(false, |tid| {
                        st_running
                            .tasks
                            .iter()
                            .any(|t| t.id == tid && t.card.slot_id.as_deref() == Some("alpha"))
                    })
            })
            .unwrap()
            .id
            .clone();
        let beta_att_id = st_running
            .attempts
            .iter()
            .find(|a| {
                a.status == "running"
                    && a.task_id.as_deref().map_or(false, |tid| {
                        st_running
                            .tasks
                            .iter()
                            .any(|t| t.id == tid && t.card.slot_id.as_deref() == Some("beta"))
                    })
            })
            .unwrap()
            .id
            .clone();

        call_ok_m3(
            &data_dir,
            "/mission/message",
            json!({"id": mid, "text": "BRIDGE_ALPHA_MSG", "toSlot": "alpha"}),
        );
        let st_after = MissionService::new(&forge).state(&mid).unwrap();
        let att_a = st_after
            .attempts
            .iter()
            .find(|a| a.id == alpha_att_id)
            .unwrap();
        let att_b = st_after
            .attempts
            .iter()
            .find(|a| a.id == beta_att_id)
            .unwrap();
        assert!(
            att_a.steered.iter().any(|m| m.contains("BRIDGE_ALPHA_MSG")),
            "alpha attempt steered contains bridge message: {:?}",
            att_a.steered
        );
        assert!(
            !att_b.steered.iter().any(|m| m.contains("BRIDGE_ALPHA_MSG")),
            "beta attempt steered must NOT contain targeted message: {:?}",
            att_b.steered
        );
        assert!(st_after
            .directed_notes
            .iter()
            .any(|n| n.text == "BRIDGE_ALPHA_MSG" && n.to_slot == "alpha"));

        let notes_before_broadcast = st_after.directed_notes.len();
        call_ok_m3(
            &data_dir,
            "/mission/message",
            json!({"id": mid, "text": "PLAIN_BROADCAST_MSG"}),
        );
        let st_bcast = svc.state(&mid).unwrap();
        assert_eq!(
            st_bcast.directed_notes.len(),
            notes_before_broadcast,
            "no-toSlot broadcast goes through old SendMessage path without directedNotes"
        );

        cancel_mission_best_effort_m3(&data_dir, &mid);
        let _ = svc.execute(
            &mid,
            Command::Cancel {
                reason: Some("m3 bridge test cleanup".into()),
            },
            "test",
            None,
        );
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-08: notes_block_for_slot & idle note recording + profile extra_instructions
// ===========================================================================

#[test]
fn m3_08_idle_targeted_notes_block_and_role_profile_inclusion() {
    let base = unique_base_m3("m3-08");
    let data_dir = base.join("data");
    write_ui_settings_m3(&data_dir);
    let forge = crate::forge_for(&data_dir).unwrap();
    let team = save_team_m3(
        &data_dir,
        slots_only_team_m3(
            "M3-08 Alpha Beta Team",
            json!([
                {"slotId": "alpha", "agentId": "builtin:executor", "responsibility": "alpha role", "maxSwarm": 2},
                {"slotId": "beta", "agentId": "builtin:perf-demon", "responsibility": "beta role", "maxSwarm": 2}
            ]),
            json!({"mode": "workspaceFiles", "approval": "auto", "allowPush": false}),
        ),
    );
    let tid = team["id"].as_str().unwrap().to_string();
    let (_mid, st) = create_org_draft_m3(
        &forge,
        &base.join("ws"),
        &tid,
        vec![
            card_m3("t-a", "alpha", "src/a.txt", "alpha task objective", "patch"),
            card_m3("t-b", "beta", "src/b.txt", "beta task objective", "patch"),
        ],
    );
    assert!(
        st.attempts.iter().all(|a| a.status != "running"),
        "precondition: zero running attempts in draft mission (attempts={})",
        st.attempts.len()
    );
    assert!(
        st.policy["org"]["slots"].is_array(),
        "precondition: policy.org slots present"
    );

    let ev_a = decide(
        Some(&st),
        &Command::SendTargetedMessage {
            text: "IDLE_ALPHA_NOTE_1".into(),
            from_slot: None,
            to_slot: Some("alpha".into()),
        },
    )
    .expect("idle alpha targeted message Ok");
    assert_eq!(
        ev_a.iter()
            .filter(|e| matches!(e, MissionEvent::AttemptSteered { .. }))
            .count(),
        0,
        "no fake AttemptSteered for non-existent idle attempt"
    );
    let mut next = st.clone();
    fold_events_m3(&mut next, &ev_a);

    let ev_b = decide(
        Some(&next),
        &Command::SendTargetedMessage {
            text: "BETA_ONLY_NOTE_2".into(),
            from_slot: None,
            to_slot: Some("beta".into()),
        },
    )
    .expect("idle beta targeted message Ok");
    assert_eq!(
        ev_b.iter()
            .filter(|e| matches!(e, MissionEvent::AttemptSteered { .. }))
            .count(),
        0
    );
    fold_events_m3(&mut next, &ev_b);

    assert!(next
        .directed_notes
        .iter()
        .any(|n| n.text == "IDLE_ALPHA_NOTE_1"));
    assert!(next
        .directed_notes
        .iter()
        .any(|n| n.text == "BETA_ONLY_NOTE_2"));

    let block_a = forge_mission::org_message::notes_block_for_slot(&next, "alpha");
    assert!(!block_a.is_empty(), "notes block for alpha non-empty");
    assert!(block_a.contains("IDLE_ALPHA_NOTE_1"));
    assert!(!block_a.contains("BETA_ONLY_NOTE_2"));

    let task_a = next.tasks.iter().find(|t| t.id == "t-a").expect("task t-a");
    assert_eq!(task_a.card.slot_id.as_deref(), Some("alpha"));
    let prof = crate::mission::runner::resolve_role_execution(&forge, &next, Some(task_a));
    let extra = prof.extra_instructions.unwrap_or_default();
    assert!(
        extra.contains("IDLE_ALPHA_NOTE_1"),
        "worker extra_instructions must include alpha note: {extra}"
    );
    assert!(
        !extra.contains("BETA_ONLY_NOTE_2"),
        "worker extra_instructions must NOT include beta note: {extra}"
    );

    drop(forge);
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-09: bounded peer exchange maxFollowupsPerQuestion = 2 → 3rd blocked
// ===========================================================================

#[test]
fn m3_09_bounded_peer_exchange_escalates_on_third_followup() {
    let mut st_val = base_pure_state_value_m3();
    st_val["policy"]["org"]["communication"] = json!({
        "maxQuestionDepth": 3,
        "maxFollowupsPerQuestion": 2,
        "maxDelegationDepth": 2
    });
    st_val["tasks"] = json!([
        pure_task_json_m3("t-a", "alpha", "src/a.txt", "running", "patch"),
        pure_task_json_m3("t-b", "beta", "src/b.txt", "running", "patch")
    ]);
    st_val["attempts"] = json!([
        running_attempt_json_m3("att-a", "t-a"),
        running_attempt_json_m3("att-b", "t-b")
    ]);
    let st: MissionState = serde_json::from_value(st_val).expect("MissionState fixture");
    assert_eq!(
        st.policy["org"]["communication"]["maxFollowupsPerQuestion"],
        json!(2)
    );
    assert_eq!(
        st.attempts.iter().filter(|a| a.status == "running").count(),
        2,
        "precondition: alpha/beta attempts running so delivery is non-vacuous"
    );

    let mut next = st;
    for (idx, text) in ["PEER_MSG_ALPHA_1_UNIQUE", "PEER_MSG_ALPHA_2_UNIQUE"]
        .into_iter()
        .enumerate()
    {
        let events = decide(
            Some(&next),
            &Command::SendTargetedMessage {
                text: text.into(),
                from_slot: Some("alpha".into()),
                to_slot: Some("beta".into()),
            },
        )
        .unwrap_or_else(|e| panic!("message {} must be allowed: {e}", idx + 1));
        let n_steers = events
            .iter()
            .filter(|e| matches!(e, MissionEvent::AttemptSteered { .. }))
            .count();
        assert!(n_steers >= 1, "message {} delivered via >=1 steer", idx + 1);
        fold_events_m3(&mut next, &events);
        assert_eq!(next.directed_notes.len(), idx + 1);
    }

    let notes_before_3 = next.directed_notes.len();
    let steered_before_3: usize = next.attempts.iter().map(|a| a.steered.len()).sum();
    assert_eq!(notes_before_3, 2);

    let ev3 = decide(
        Some(&next),
        &Command::SendTargetedMessage {
            text: "PEER_MSG_ALPHA_3_MUST_ESCALATE".into(),
            from_slot: Some("alpha".into()),
            to_slot: Some("beta".into()),
        },
    )
    .expect("3rd message returns Ok(events) with escalation inbox rather than Err");
    fold_events_m3(&mut next, &ev3);

    assert_eq!(
        next.directed_notes.len(),
        notes_before_3,
        "3rd note must NOT be appended beyond maxFollowupsPerQuestion=2"
    );
    let steered_after_3: usize = next.attempts.iter().map(|a| a.steered.len()).sum();
    assert_eq!(
        steered_after_3, steered_before_3,
        "3rd steer must NOT be delivered to attempts"
    );
    assert!(
        next.inbox.iter().any(|i| i.kind == "peer_exchange_limit"
            && i.status == "open"
            && i.payload["fromSlot"] == json!("alpha")
            && i.payload["toSlot"] == json!("beta")),
        "open peer_exchange_limit inbox with fromSlot/toSlot present: {:?}",
        next.inbox
            .iter()
            .map(|i| (&i.kind, &i.status, &i.payload))
            .collect::<Vec<_>>()
    );
}

// ===========================================================================
// M3-10: Backlog claimGate pure reconcile_events gate & release
// ===========================================================================

#[test]
fn m3_10_backlog_claim_gate_blocks_executor_until_triage_merges() {
    let mut st_val = base_pure_state_value_m3();
    st_val["policy"]["maxAgents"] = json!(4);
    st_val["policy"]["org"]["maxActiveAgents"] = json!(4);
    st_val["policy"]["org"]["claimGate"] = json!(true);
    st_val["policy"]["org"]["slots"] = json!([
        {"slotId": "backlog", "agentId": "builtin:backlog", "maxSwarm": 2},
        {"slotId": "executor", "agentId": "builtin:executor", "maxSwarm": 3}
    ]);
    st_val["tasks"] = json!([
        pure_task_json_m3("BL1", "backlog", "", "ready", "triage"),
        pure_task_json_m3("EX1", "executor", "src/e1.txt", "ready", "patch"),
        pure_task_json_m3("EX2", "executor", "src/e2.txt", "ready", "patch")
    ]);
    let st: MissionState = serde_json::from_value(st_val).expect("M3-10 state JSON");
    assert_eq!(st.status, "running");
    assert_eq!(
        st.active_stage().map(|s| s.kind.as_str()),
        Some("implement")
    );
    assert_eq!(st.tasks.iter().filter(|t| t.status == "ready").count(), 3);
    assert!(st.tasks.iter().all(|t| t.plan_version == st.plan_version));

    let ev1 = forge_mission::scheduler::reconcile_events(&st);
    assert!(
        count_queued_task_m3(&ev1, "BL1") >= 1,
        "positive control: Backlog task BL1 IS queued even under claimGate: {ev1:?}"
    );
    assert_eq!(
        count_queued_task_m3(&ev1, "EX1"),
        0,
        "EX1 blocked by claimGate despite maxAgents=4 capacity"
    );
    assert_eq!(
        count_queued_task_m3(&ev1, "EX2"),
        0,
        "EX2 blocked by claimGate"
    );

    // Case 2: BL1 merged → claim released for EX1 and EX2.
    let mut st2 = st.clone();
    for t in &mut st2.tasks {
        if t.id == "BL1" {
            t.status = "merged".to_string();
        }
    }
    st2.attempts.retain(|a| a.task_id.as_deref() != Some("BL1"));
    let ev2 = forge_mission::scheduler::reconcile_events(&st2);
    assert!(
        count_queued_task_m3(&ev2, "EX1") >= 1,
        "EX1 queued once BL1 merged"
    );
    assert!(
        count_queued_task_m3(&ev2, "EX2") >= 1,
        "EX2 queued once BL1 merged"
    );

    // Case 3: claimGate=false → immediate queue (backward compatibility).
    let mut st3_val = serde_json::to_value(&st).unwrap();
    st3_val["policy"]["org"]["claimGate"] = json!(false);
    let st3: MissionState = serde_json::from_value(st3_val).unwrap();
    let ev3 = forge_mission::scheduler::reconcile_events(&st3);
    assert!(
        count_queued_task_m3(&ev3, "EX1") >= 1,
        "claimGate false queues EX1"
    );
    assert!(
        count_queued_task_m3(&ev3, "EX2") >= 1,
        "claimGate false queues EX2"
    );
}

// ===========================================================================
// M3-11: session.steer RPC delivered to alpha worker session only
// ===========================================================================

#[test]
fn m3_11_session_steer_delivered_to_target_slot_session() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-11");
    let data_dir = base.join("data");
    let (rt_dir, log_file) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let planner_payload = json!({
        "tasks": [
            {
                "id": "SA",
                "objective": "M3_11_ALPHA_TASK_OBJ distinct alpha write",
                "slotId": "alpha",
                "agentId": "builtin:executor",
                "dependsOn": [],
                "writeScope": ["src/sa.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            },
            {
                "id": "SB",
                "objective": "M3_11_BETA_TASK_OBJ distinct beta write",
                "slotId": "beta",
                "agentId": "builtin:perf-demon",
                "dependsOn": [],
                "writeScope": ["src/sb.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }
        ]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M3_11_ALPHA_TASK_OBJ",
                "delayMs": 3500,
                "writeProbe": {
                    "path": "src/sa.txt",
                    "content": "sa-content\n",
                    "mainRootAbsPath": ws.join("src/sa.txt").to_string_lossy().to_string()
                },
                "text": "sa done"
            },
            {
                "contains": "M3_11_BETA_TASK_OBJ",
                "delayMs": 3500,
                "writeProbe": {
                    "path": "src/sb.txt",
                    "content": "sb-content\n",
                    "mainRootAbsPath": ws.join("src/sb.txt").to_string_lossy().to_string()
                },
                "text": "sb done"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-11");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(
            &data_dir,
            slots_only_team_m3(
                "M3-11 Alpha Beta Steer Team",
                json!([
                    {"slotId": "alpha", "agentId": "builtin:executor", "responsibility": "alpha", "maxSwarm": 2},
                    {"slotId": "beta", "agentId": "builtin:perf-demon", "responsibility": "beta", "maxSwarm": 2}
                ]),
                json!({"mode": "workspaceFiles", "approval": "auto", "allowPush": false}),
            ),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-11 session steer E2E".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "approvalPolicy": "allow",
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(10),
            "alpha and beta running attempts for steer",
            |st| {
                let a_ok = st.attempts.iter().any(|a| {
                    a.status == "running"
                        && a.task_id.as_deref().map_or(false, |t| {
                            st.tasks.iter().any(|x| x.id == t && x.card.slot_id.as_deref() == Some("alpha"))
                        })
                });
                let b_ok = st.attempts.iter().any(|a| {
                    a.status == "running"
                        && a.task_id.as_deref().map_or(false, |t| {
                            st.tasks.iter().any(|x| x.id == t && x.card.slot_id.as_deref() == Some("beta"))
                        })
                });
                a_ok && b_ok
            },
        );

        call_ok_m3(
            &data_dir,
            "/mission/message",
            json!({"id": mid, "text": "STEER_DIRECT_99", "toSlot": "alpha"}),
        );

        let start = Instant::now();
        let mut steer_entries: Vec<Value> = Vec::new();
        while start.elapsed() < Duration::from_secs(6) {
            let logs = read_log_lines_m3(&log_file);
            steer_entries = logs
                .into_iter()
                .filter(|e| {
                    e["method"] == json!("session.steer")
                        && e["params"].to_string().contains("STEER_DIRECT_99")
                })
                .collect();
            if !steer_entries.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            !steer_entries.is_empty(),
            "expected session.steer RPC logged with STEER_DIRECT_99 within 6s"
        );

        let logs = read_log_lines_m3(&log_file);
        let session_for_marker = |marker: &str| -> String {
            logs.iter()
                .find(|e| {
                    (e["method"] == json!("session.prompt") || e["method"] == json!("session.create"))
                        && e["params"].to_string().contains(marker)
                })
                .and_then(|e| e["params"]["sessionId"].as_str())
                .unwrap_or_else(|| panic!("worker session.prompt with {marker} logged"))
                .to_string()
        };
        let alpha_sid = session_for_marker("M3_11_ALPHA_TASK_OBJ");
        let beta_sid = session_for_marker("M3_11_BETA_TASK_OBJ");
        assert_ne!(alpha_sid, beta_sid, "alpha and beta have distinct worker sessions");

        for s in &steer_entries {
            assert_eq!(
                s["params"]["sessionId"].as_str(),
                Some(alpha_sid.as_str()),
                "STEER_DIRECT_99 steer must target alpha worker session only: {s}"
            );
            assert_ne!(s["params"]["sessionId"].as_str(), Some(beta_sid.as_str()));
        }

        cancel_mission_best_effort_m3(&data_dir, &mid);
        let _ = svc.execute(
            &mid,
            Command::Cancel {
                reason: Some("m3-11 steer done".into()),
            },
            "test",
            None,
        );
        std::thread::sleep(Duration::from_millis(200));
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-12: report task under commitBranch makes NO Lander commit
// ===========================================================================

#[test]
fn m3_12_commit_branch_report_task_makes_no_lander_commit() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-12");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let mut report_text = String::from("M312_REPORT_HEAD Report findings:\n");
    while report_text.len() < 1500 {
        report_text.push_str("Evidence-backed analysis with recommendations and tradeoffs. ");
    }
    report_text.push_str("\nM312_REPORT_TAIL");

    let planner_payload = json!({
        "tasks": [{
            "id": "R_M3",
            "objective": "M312_REPORT_TASK_OBJ report only",
            "writeScope": [],
            "readScope": [],
            "dependsOn": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "outputKind": "report",
            "slotId": "research"
        }]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {"contains": "M312_REPORT_TASK_OBJ", "text": report_text}
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-12");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(
            &data_dir,
            slots_only_team_m3(
                "M3-12 Commit Branch Research Team",
                json!([
                    {"slotId": "research", "agentId": "builtin:engineering-manager", "responsibility": "research report", "maxSwarm": 1},
                    {"slotId": "lander", "agentId": "builtin:lander", "responsibility": "land", "maxSwarm": 1}
                ]),
                json!({"mode": "commitBranch", "approval": "auto", "targetBranch": "main", "allowPush": false}),
            ),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        let head_before = git_stdout_m3(&ws, &["rev-parse", "HEAD"]);
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-12 report no commit".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "approvalPolicy": "allow",
                    "autoVerify": false,
                    "alwaysPlan": true,
                    "maxAgents": 1
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);
        let done = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(30),
            "report task R_M3 merged",
            |st| st.tasks.iter().any(|t| t.id == "R_M3" && t.status == "merged"),
        );
        assert_eq!(done.tasks.iter().find(|t| t.id == "R_M3").unwrap().status, "merged");
        assert_eq!(
            git_stdout_m3(&ws, &["rev-parse", "HEAD"]),
            head_before,
            "report task must NOT produce Lander commit in commitBranch mode"
        );

        cancel_mission_best_effort_m3(&data_dir, &mid);
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-13: non-org mission produces NO Lander audit entries
// ===========================================================================

#[test]
fn m3_13_non_org_mission_produces_no_lander_audit() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-13");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);

    let planner_payload = json!({
        "tasks": [{
            "id": "N1",
            "objective": "M313_NON_ORG_TASK_OBJ plain write",
            "writeScope": ["src/a.txt"],
            "readScope": [],
            "dependsOn": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "agentId": "builtin:executor",
            "outputKind": "patch"
        }]
    });
    set_fake_rules_m3(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M313_NON_ORG_TASK_OBJ",
                "writeProbe": {
                    "path": "src/a.txt",
                    "content": "non-org-content\n",
                    "mainRootAbsPath": ws.join("src/a.txt").to_string_lossy().to_string()
                },
                "text": "non-org wrote"
            }
        ]),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-13");
        let forge = crate::forge_for(&data_dir).unwrap();
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-13 plain non-org mission".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "isolation": "shared",
                    "approvalPolicy": "allow",
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "alwaysPlan": true
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        assert!(
            st0.policy.get("org").is_none(),
            "precondition: non-org mission has no policy.org"
        );
        crate::mission::runner::schedule(&forge, &st0);
        let st_merged = wait_state_m3(
            &forge,
            &mid,
            Duration::from_secs(30),
            "N1 merged in non-org mission",
            |st| {
                st.tasks
                    .iter()
                    .any(|t| t.id == "N1" && t.status == "merged")
            },
        );
        assert_eq!(
            fs::read_to_string(ws.join("src/a.txt")).unwrap(),
            "non-org-content\n",
            "positive control: non-org worker write landed"
        );
        assert!(
            st_merged.blackboard.iter().all(|b| b.author != "lander"),
            "non-org mission must produce ZERO author==lander audit entries: {:?}",
            st_merged
                .blackboard
                .iter()
                .map(|b| (&b.author, &b.key))
                .collect::<Vec<_>>()
        );

        cancel_mission_best_effort_m3(&data_dir, &mid);
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}

// ===========================================================================
// M3-14: Lander CAS `before` conflict protects concurrent external edit
// ===========================================================================

#[test]
fn m3_14_lander_cas_preserves_external_edit_on_approval() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base_m3("m3-14");
    let data_dir = base.join("data");
    let (rt_dir, _log) = setup_fake_pi_files_m3(&base, &data_dir);
    let ws = base.join("ws");
    init_git_repo_m3(&ws, true);
    fs::write(ws.join("src/cas.txt"), "base-content\n").unwrap();
    run_git_m3(&ws, &["add", "src/cas.txt"]);
    run_git_m3(&ws, &["commit", "-q", "-m", "add cas.txt"]);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M3-14");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_m3(&data_dir, human_team_payload_m3("M3-14 CAS Human Team"));
        let tid = team["id"].as_str().unwrap().to_string();
        let proj = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);

        // Positive control: fresh mission #1 lands worker-first-landed cleanly via approve.
        let planner1 = json!({
            "tasks": [{
                "id": "CAS_ONE",
                "objective": "M3_14_CAS_ONE_OBJ land first version",
                "slotId": "executor",
                "agentId": "builtin:executor",
                "dependsOn": [],
                "writeScope": ["src/cas.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }]
        });
        set_fake_rules_m3(
            &rt_dir,
            json!([
                {"contains": "Produce the JSON task plan", "text": planner1.to_string()},
                {
                    "contains": "M3_14_CAS_ONE_OBJ",
                    "writeProbe": {
                        "path": "src/cas.txt",
                        "content": "worker-first-landed\n",
                        "mainRootAbsPath": ws.join("src/cas.txt").to_string_lossy().to_string()
                    },
                    "text": "cas1 done"
                }
            ]),
        );
        let mid1 = setup_human_gate_mission_m3(&forge, &ws, &tid, "CAS_ONE");
        let st1_open = wait_state_m3(
            &forge,
            &mid1,
            Duration::from_secs(25),
            "CAS_ONE lander_approval open",
            |st| {
                st.inbox
                    .iter()
                    .any(|i| i.kind == "lander_approval" && i.status == "open")
            },
        );
        let item1 = st1_open
            .inbox
            .iter()
            .find(|i| i.kind == "lander_approval" && i.status == "open")
            .unwrap()
            .id
            .clone();
        assert!(crate::dispatch(
            "/mission/answer",
            json!({"id": mid1, "itemId": item1, "answer": "approve"}),
            data_dir.clone()
        )
        .is_ok());
        wait_state_m3(
            &forge,
            &mid1,
            Duration::from_secs(20),
            "CAS_ONE merged positive control",
            |st| {
                st.tasks
                    .iter()
                    .any(|t| t.id == "CAS_ONE" && t.status == "merged")
            },
        );
        assert_eq!(
            fs::read_to_string(ws.join("src/cas.txt")).unwrap(),
            "worker-first-landed\n",
            "positive control: happy-path approval lands worker content"
        );

        // Fresh mission #2 on independent state: external edit during human gate must NOT be overwritten.
        let planner2 = json!({
            "tasks": [{
                "id": "CAS_TWO",
                "objective": "M3_14_CAS_TWO_OBJ land second version",
                "slotId": "executor",
                "agentId": "builtin:executor",
                "dependsOn": [],
                "writeScope": ["src/cas.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }]
        });
        set_fake_rules_m3(
            &rt_dir,
            json!([
                {"contains": "Produce the JSON task plan", "text": planner2.to_string()},
                {
                    "contains": "M3_14_CAS_TWO_OBJ",
                    "writeProbe": {
                        "path": "src/cas.txt",
                        "content": "worker-second-landed\n",
                        "mainRootAbsPath": ws.join("src/cas.txt").to_string_lossy().to_string()
                    },
                    "text": "cas2 done"
                }
            ]),
        );
        let mid2 = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M3-14 CAS conflict fresh mission".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "approvalPolicy": "allow",
                    "autoVerify": false,
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 2
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let stb = svc.execute(&mid2, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &stb);
        let st2_open = wait_state_m3(
            &forge,
            &mid2,
            Duration::from_secs(25),
            "CAS_TWO lander_approval open",
            |st| {
                st.inbox.iter().any(|i| {
                    i.kind == "lander_approval"
                        && i.status == "open"
                        && (i.payload["taskId"] == json!("CAS_TWO")
                            || i.payload.to_string().contains("CAS_TWO"))
                })
            },
        );
        let item2_id = st2_open
            .inbox
            .iter()
            .find(|i| {
                i.kind == "lander_approval"
                    && i.status == "open"
                    && (i.payload["taskId"] == json!("CAS_TWO")
                        || i.payload.to_string().contains("CAS_TWO"))
            })
            .unwrap()
            .id
            .clone();
        assert_ne!(
            st2_open
                .tasks
                .iter()
                .find(|t| t.id == "CAS_TWO")
                .unwrap()
                .status,
            "merged"
        );

        // External concurrent edit AFTER worker before-snapshot and BEFORE human approve/CAS.
        fs::write(ws.join("src/cas.txt"), "external-concurrent-edit\n").unwrap();
        let ans2 = crate::dispatch(
            "/mission/answer",
            json!({"id": mid2, "itemId": item2_id, "answer": "approve"}),
            data_dir.clone(),
        );
        assert!(ans2.is_ok(), "approve dispatch Ok for CAS_TWO: {ans2:?}");

        let start = Instant::now();
        let mut conflict_settled = false;
        let mut last_desc = String::new();
        while start.elapsed() < Duration::from_secs(15) {
            if let Ok(st) = svc.state(&mid2) {
                let ts = &st.tasks.iter().find(|t| t.id == "CAS_TWO").unwrap().status;
                last_desc = format!("task={ts} mission={}", st.status);
                assert_ne!(ts, "merged", "CAS conflict task must NEVER become merged");
                if ts == "failed" || st.status == "paused" || st.status == "failed" {
                    conflict_settled = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        assert!(
            conflict_settled,
            "expected CAS conflict to fail task or pause/fail mission within 15s: {last_desc}"
        );
        assert_eq!(
            fs::read_to_string(ws.join("src/cas.txt")).unwrap(),
            "external-concurrent-edit\n",
            "external concurrent edit must NOT be overwritten by stale Lander apply"
        );

        cancel_mission_best_effort_m3(&data_dir, &mid1);
        cancel_mission_best_effort_m3(&data_dir, &mid2);
        let _ = svc.execute(
            &mid2,
            Command::Cancel {
                reason: Some("m3-14 cleanup".into()),
            },
            "test",
            None,
        );
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });
    cleanup_dir_m3(&base);
}
