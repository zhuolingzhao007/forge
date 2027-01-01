//! M1 acceptance tests: org roles (M1-01..06), per-agent chat lanes and lane-bound
//! `/run` semantics (M1-07..16), pure worker profile resolution (M1-17..19), and
//! real MissionRunner report-only vs patch behavior (M1-20..21).
//!
//! Written against the public M1 contract only: bridge JSON routes through
//! `crate::dispatch`, domain/storage types, and `resolve_role_execution`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_domain::{RunStatus, RoleOutputKind, RoleWriteMode};
use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_mission::state::{is_failure_inbox, MissionState};
use serde_json::{json, Value};

use crate::mission::runner_e2e_tests::E2E_LOCK;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_base(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "forge-m1-{tag}-{}-{}-{n}",
        std::process::id(),
        crate::now_ms()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup_dir(base: &Path) {
    let _ = fs::remove_dir_all(base);
}

fn call_ok(data: &Path, route: &str, params: Value) -> Value {
    match crate::dispatch(route, params, data.to_path_buf()) {
        Ok(s) => serde_json::from_str(&s)
            .unwrap_or_else(|e| panic!("{route} returned non-JSON ok payload ({e}): {s}")),
        Err(e) => panic!("{route} expected Ok, got Err: {e}"),
    }
}

fn call_err(data: &Path, route: &str, params: Value) -> String {
    match crate::dispatch(route, params, data.to_path_buf()) {
        Ok(s) => panic!("{route} expected Err, got Ok({s})"),
        Err(e) => e,
    }
}

fn role_payload(overrides: Value) -> Value {
    let mut base = json!({
        "name": "M1 Test Role",
        "description": "role description",
        "role": null,
        "avatar": null,
        "instructions": "Base instructions.",
        "model": null,
        "thinkingLevel": null,
        "skills": null,
        "tools": null,
        "roleWrite": null,
        "outputKind": null,
        "canDelegate": false,
    });
    if let Some(obj) = overrides.as_object() {
        for (k, v) in obj {
            base[k] = v.clone();
        }
    }
    base
}

fn save_role_ok(data: &Path, overrides: Value) -> Value {
    let v = call_ok(data, "/agents/save", role_payload(overrides));
    assert!(v["agent"].is_object(), "save must return agent RoleJson: {v}");
    v["agent"].clone()
}

fn update_payload(role: &Value, base_rev: u64) -> Value {
    json!({
        "id": role["id"],
        "name": role["name"],
        "description": role["description"],
        "role": role["role"],
        "avatar": role["avatar"],
        "instructions": role["instructions"],
        "model": role["model"],
        "thinkingLevel": role["thinkingLevel"],
        "skills": role["skills"],
        "tools": role["tools"],
        "roleWrite": role["roleWrite"],
        "outputKind": role["outputKind"],
        "canDelegate": role["canDelegate"],
        "baseRevision": base_rev,
    })
}

fn update_role_ok(data: &Path, role: &Value, base_rev: u64, overrides: Value) -> Value {
    let mut p = update_payload(role, base_rev);
    for (k, v) in overrides.as_object().expect("overrides object") {
        p[k] = v.clone();
    }
    let out = call_ok(data, "/agents/save", p);
    assert!(out["agent"].is_object(), "update must return agent: {out}");
    out["agent"].clone()
}

fn agent_detail(data: &Path, id: &str) -> Value {
    let v = call_ok(data, "/agents/detail", json!({"id": id}));
    assert!(v["agent"].is_object(), "detail must wrap RoleJson in agent: {v}");
    v["agent"].clone()
}

fn agent_list(data: &Path) -> Vec<Value> {
    let v = call_ok(data, "/agents", json!({}));
    v["agents"]
        .as_array()
        .expect("/agents must return agents array")
        .clone()
}

fn sorted_strings(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn open_project(forge: &Arc<Forge>, dir: &Path) -> forge_domain::Project {
    fs::create_dir_all(dir).unwrap();
    forge.projects.open_project(dir).unwrap()
}

fn open_lane(data: &Path, project_id: &str, agent_id: &str, extra: Value) -> Value {
    let mut p = json!({"projectId": project_id, "agentId": agent_id});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    let v = call_ok(data, "/agent-lanes/open", p);
    assert!(v["lane"].is_object(), "lane open must return lane: {v}");
    assert_lane_shape(&v["lane"]);
    v["lane"].clone()
}

fn assert_lane_shape(lane: &Value) {
    for key in ["id", "projectId", "agentId", "title", "threadId"] {
        assert!(
            lane[key].as_str().map(|s| !s.is_empty()).unwrap_or(false),
            "lane missing non-empty {key}: {lane}"
        );
    }
    assert!(lane["createdAt"].as_i64().is_some(), "lane createdAt number: {lane}");
    assert!(lane["updatedAt"].as_i64().is_some(), "lane updatedAt number: {lane}");
}

fn assert_lane_thread_id_safe(thread_id: &str, agent_id: &str) {
    assert!(!thread_id.is_empty() && thread_id.len() <= 128, "bad threadId len: {thread_id}");
    assert!(thread_id != agent_id, "threadId must differ from agent id");
    assert!(
        thread_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "threadId must be alphanumeric/hyphen: {thread_id}"
    );
}

fn list_lanes(data: &Path, project_id: &str) -> Vec<Value> {
    let v = call_ok(data, "/agent-lanes/list", json!({"projectId": project_id}));
    v["lanes"]
        .as_array()
        .expect("lanes list array")
        .clone()
}

fn write_cargo_fixture(dir: &Path, pkg: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    )
    .unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .unwrap();
}

fn write_ui_settings(data_dir: &Path) {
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

/// Recording fake Pi based on `FAKE_PI_JS` that additionally appends every
/// `session.create` and `session.prompt` request plus outgoing `tool.execute`
/// calls and tool results to `LOG_FILE` as JSON lines. Rules support
/// `{ contains, text, delayMs, writes, writeProbe }`; `writeProbe` is
/// `{ path, content, resultPath }` and writes the write_file result to `resultPath`
/// before `agent.completed` is emitted (no polling race).
fn recording_fake_pi_js(log_file: &Path) -> String {
    let log_literal = serde_json::to_string(&log_file.to_string_lossy().to_string()).unwrap();
    let template = r#"
const fs = require('fs');
const path = require('path');
const readline = require('readline');

const scenarioPath = path.join(__dirname, '..', 'scenario.json');
const LOG_FILE = __LOG_FILE_JS__;
const systems = new Map();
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
    fs.writeFileSync(resultPath, JSON.stringify({ success: ok, result: res || null }));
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
        // Emulate Pi SDK SessionManager.create disk persistence in directory.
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
                await writeOnce(p.sessionId, p.invocationId, w, null);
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

struct ChatEnv {
    base: PathBuf,
    data: PathBuf,
    log_file: PathBuf,
    scenario_file: PathBuf,
    forge: Arc<Forge>,
    // Kept alive for the whole test so per-data_dir Pi runtime stays installed.
    _runtime: crate::TestRuntimeCleanup,
}

fn finish_chat_env(env: ChatEnv) {
    let base = env.base.clone();
    drop(env);
    cleanup_dir(&base);
}

fn start_chat_env(tag: &str, rules: Value) -> ChatEnv {
    let base = unique_base(tag);
    let data = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let project_seed = base.join("seed-project");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    fs::create_dir_all(&project_seed).unwrap();
    write_ui_settings(&data);
    let log_file = base.join("pi-model-log.jsonl");
    fs::write(rt_dir.join("dist/main.js"), recording_fake_pi_js(&log_file)).unwrap();
    let scenario_file = rt_dir.join("scenario.json");
    fs::write(&scenario_file, json!({"rules": rules}).to_string()).unwrap();
    let runtime = crate::tokio_rt()
        .block_on(crate::install_test_runtime(&data, &rt_dir))
        .expect("install recording fake Pi runtime");
    let forge = crate::forge_for(&data).unwrap();
    ChatEnv {
        base,
        data,
        log_file,
        scenario_file,
        forge,
        _runtime: runtime,
    }
}

impl ChatEnv {
    fn set_rules(&self, rules: Value) {
        fs::write(&self.scenario_file, json!({"rules": rules}).to_string()).unwrap();
    }

    fn run_chat(&self, params: Value) -> Value {
        // Call via bridge route so lane resolution lives on the bridge path.
        let res = crate::dispatch("/run", params, self.data.clone());
        let s = match res {
            Ok(s) => s,
            Err(e) => panic!("/run expected Ok: {e}"),
        };
        serde_json::from_str(&s).unwrap()
    }

    fn run_chat_err(&self, params: Value) -> String {
        call_err(&self.data, "/run", params)
    }

    fn wait_completed(&self, run_id: &str) {
        let start = Instant::now();
        let mut last_live = String::new();
        while start.elapsed() < Duration::from_secs(20) {
            if let Ok(s) = crate::dispatch("/live", json!({"runIds": [run_id]}), self.data.clone()) {
                last_live = s.clone();
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    let entry = &v["runs"][run_id];
                    if entry.is_object() && entry["running"] == json!(false) {
                        assert_ne!(entry["saveFailed"], json!(true), "run save failed: {s}");
                        if let Some(run) = self.forge.storage.get_run(run_id).unwrap() {
                            assert_eq!(
                                run.status,
                                RunStatus::Completed,
                                "chat run {run_id} should complete: {s}"
                            );
                            return;
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("chat run {run_id} did not reach completed; last live: {last_live}");
    }

    fn model_entries_from(&self, offset: u64) -> Vec<Value> {
        let bytes = fs::read(&self.log_file).unwrap_or_default();
        if offset as usize >= bytes.len() {
            return Vec::new();
        }
        let slice = &bytes[offset as usize..];
        String::from_utf8_lossy(slice)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| {
                v["method"] == json!("session.create") || v["method"] == json!("session.prompt")
            })
            .collect()
    }

    fn all_log_entries(&self) -> Vec<Value> {
        fs::read_to_string(&self.log_file)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    fn log_offset(&self) -> u64 {
        fs::metadata(&self.log_file).map(|m| m.len()).unwrap_or(0)
    }

    fn lane_run_params(&self, project: &forge_domain::Project, lane: &Value, prompt: &str) -> Value {
        json!({
            "projectId": project.id.as_str(),
            "workspace": project.root,
            "prompt": prompt,
            "threadId": lane["threadId"],
            "approvalPolicy": "allow"
        })
    }
}

fn payload_for_session(entries: &[Value], session_id: &str) -> String {
    let mut out = String::new();
    for e in entries {
        if e["params"]["sessionId"] == json!(session_id) {
            out.push_str(&e["params"].to_string());
            out.push('\n');
        }
    }
    out
}

// ---------------------------------------------------------------------------
// M1-01 .. M1-06: builtin org catalog and custom role CRUD semantics
// ---------------------------------------------------------------------------

#[test]
fn m1_01_builtin_org_roles_catalog_shape_and_defaults() {
    let base = unique_base("m1-01");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let expected = [
        ("builtin:researcher", "Researcher", "readOnly", "report"),
        ("builtin:engineering-manager", "Engineering Manager", "taskScope", "patch"),
        ("builtin:backlog", "Backlog", "readOnly", "triage"),
        ("builtin:research", "Research", "readOnly", "report"),
        ("builtin:formalizer", "Formalizer", "readOnly", "spec"),
        ("builtin:executor", "Executor", "taskScope", "patch"),
        ("builtin:perf-demon", "Perf Demon", "taskScope", "patch"),
        ("builtin:lander", "Lander", "land", "patch"),
    ];

    let list = agent_list(&data);
    for (id, name, role_write, output_kind) in expected {
        let item = list
            .iter()
            .find(|a| a["id"] == json!(id))
            .unwrap_or_else(|| panic!("/agents missing builtin {id}; got ids: {:?}", list.iter().map(|a| &a["id"]).collect::<Vec<_>>()));
        assert_eq!(item["name"], json!(name), "builtin {id} name");
        let name_str = item["name"].as_str().unwrap();
        assert!(name_str.chars().all(|c| c.is_ascii()), "English ASCII name expected: {name_str}");
        assert_eq!(item["builtin"], json!(true), "{id} builtin flag");
        assert_eq!(item["archived"], json!(false), "{id} archived flag");
        assert!(item["instructions"].as_str().map(|s| !s.trim().is_empty()).unwrap_or(false), "{id} instructions");
        assert_eq!(item["roleWrite"], json!(role_write), "{id} roleWrite");
        assert_eq!(item["outputKind"], json!(output_kind), "{id} outputKind");
        for key in ["alias", "description", "thinkingLevel", "canDelegate", "revision", "skills", "tools"] {
            assert!(item.get(key).is_some(), "{id} /agents item missing key {key}: {item}");
        }
        assert!(item["canDelegate"].is_boolean(), "{id} canDelegate bool: {item}");
        assert!(item["revision"].as_u64().unwrap_or(0) >= 1, "{id} revision number");

        let detail = agent_detail(&data, id);
        assert_eq!(detail["id"], json!(id));
        for key in ["role", "avatar", "model", "thinkingLevel", "roleWrite", "outputKind"] {
            assert!(detail.get(key).is_some(), "RoleJson detail missing {key}: {detail}");
        }
    }

    drop(forge);
    cleanup_dir(&base);
}

#[test]
fn m1_02_create_role_fields_round_trip_and_revision_one() {
    let base = unique_base("m1-02");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let _forge = crate::forge_for(&data).unwrap();

    let created = save_role_ok(
        &data,
        json!({
            "name": "M1 Custom Analyst",
            "description": "Custom analyst desc",
            "role": "research",
            "avatar": "analyst.svg",
            "instructions": "Custom instructions marker M102_INST",
            "model": {"provider": "prov-a", "id": "model-b"},
            "thinkingLevel": "high",
            "skills": ["skill-x"],
            "tools": ["read_file", "list_files"],
            "roleWrite": "readOnly",
            "outputKind": "review",
            "canDelegate": true
        }),
    );
    let id = created["id"].as_str().unwrap().to_string();
    assert!(!id.is_empty() && !id.starts_with("builtin:"), "fresh custom id not builtin: {id}");
    assert_eq!(created["builtin"], json!(false));
    assert_eq!(created["revision"], json!(1));
    assert_eq!(created["archived"], json!(false));
    assert_eq!(created["name"], json!("M1 Custom Analyst"));
    assert_eq!(created["description"], json!("Custom analyst desc"));
    assert_eq!(created["instructions"], json!("Custom instructions marker M102_INST"));
    assert_eq!(created["roleWrite"], json!("readOnly"));
    assert_eq!(created["outputKind"], json!("review"));
    assert_eq!(created["thinkingLevel"], json!("high"));
    assert_eq!(created["canDelegate"], json!(true));
    assert_eq!(created["model"], json!({"provider": "prov-a", "id": "model-b"}));
    assert!(sorted_strings(&created["skills"]).contains(&"skill-x".to_string()));
    assert!(sorted_strings(&created["tools"]).contains(&"read_file".to_string()));

    let detail = agent_detail(&data, &id);
    assert_eq!(detail["revision"], json!(1));
    assert_eq!(detail["instructions"], created["instructions"]);
    assert_eq!(detail["roleWrite"], json!("readOnly"));
    assert_eq!(detail["outputKind"], json!("review"));
    assert_eq!(detail["thinkingLevel"], json!("high"));
    assert_eq!(detail["canDelegate"], json!(true));
    assert_eq!(detail["model"], json!({"provider": "prov-a", "id": "model-b"}));

    // Null optional fields round-trip as null.
    let nullable = save_role_ok(&data, json!({"name": "Nullable Role", "instructions": "null option fields"}));
    for key in ["roleWrite", "outputKind", "thinkingLevel", "model"] {
        assert_eq!(nullable[key], Value::Null, "{key} should round-trip as null: {nullable}");
    }
    assert!(nullable["canDelegate"].is_boolean());

    // Explicit non-builtin id creates with that id; nonexistent builtin: id errors.
    let explicit = save_role_ok(&data, json!({"id": "custom-explicit-m102", "name": "Explicit Id", "instructions": "explicit id"}));
    assert_eq!(explicit["id"], json!("custom-explicit-m102"));
    assert_eq!(explicit["revision"], json!(1));
    call_err(
        &data,
        "/agents/save",
        role_payload(json!({"id": "builtin:not-a-real-role-m102", "name": "Fake Builtin", "instructions": "nope"})),
    );

    cleanup_dir(&base);
}

#[test]
fn m1_03_update_appends_revision_and_enforces_base_revision() {
    let base = unique_base("m1-03");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let _forge = crate::forge_for(&data).unwrap();

    let created = save_role_ok(
        &data,
        json!({"name": "Versioned Role", "instructions": "instructions rev one"}),
    );
    let id = created["id"].as_str().unwrap().to_string();

    let rev2 = update_role_ok(
        &data,
        &created,
        1,
        json!({
            "instructions": "instructions rev two",
            "roleWrite": "taskScope",
            "outputKind": "patch",
            "thinkingLevel": "medium",
            "canDelegate": true
        }),
    );
    assert_eq!(rev2["revision"], json!(2));
    assert_eq!(rev2["instructions"], json!("instructions rev two"));
    assert_eq!(rev2["roleWrite"], json!("taskScope"));
    assert_eq!(rev2["outputKind"], json!("patch"));
    assert_eq!(rev2["thinkingLevel"], json!("medium"));
    assert_eq!(rev2["canDelegate"], json!(true));

    // Stale baseRevision 1 must fail and leave active revision + content unchanged.
    call_err(&data, "/agents/save", update_payload(&created, 1));
    let detail = agent_detail(&data, &id);
    assert_eq!(detail["revision"], json!(2));
    assert_eq!(detail["instructions"], json!("instructions rev two"));
    assert_eq!(detail["roleWrite"], json!("taskScope"));

    // Omitted baseRevision on existing id must fail.
    let mut no_base = update_payload(&rev2, 2);
    no_base.as_object_mut().unwrap().remove("baseRevision");
    call_err(&data, "/agents/save", no_base);
    assert_eq!(agent_detail(&data, &id)["revision"], json!(2));

    // Builtin edits also require matching baseRevision.
    let builtin_before = agent_detail(&data, "builtin:executor");
    let builtin_rev = builtin_before["revision"].as_u64().unwrap();
    let mut bad_builtin = update_payload(&builtin_before, builtin_rev + 100);
    bad_builtin["instructions"] = json!("SHOULD_NOT_LAND_BUILTIN_EDIT");
    call_err(&data, "/agents/save", bad_builtin);
    let builtin_after = agent_detail(&data, "builtin:executor");
    assert_eq!(builtin_after["revision"], json!(builtin_rev));
    assert_eq!(builtin_after["instructions"], builtin_before["instructions"]);

    cleanup_dir(&base);
}

#[test]
fn m1_04_invalid_save_rejected_and_revision_unchanged() {
    let base = unique_base("m1-04");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let _forge = crate::forge_for(&data).unwrap();

    let created = save_role_ok(
        &data,
        json!({"name": "Validation Target", "instructions": "valid original instructions", "thinkingLevel": "medium"}),
    );
    let id = created["id"].as_str().unwrap().to_string();

    for bad in [
        json!({"name": "   "}),
        json!({"name": ""}),
        json!({"instructions": "  \n  "}),
        json!({"instructions": ""}),
        json!({"thinkingLevel": "bogus"}),
        json!({"model": {"provider": "   ", "id": "m"}}),
        json!({"model": {"provider": "p", "id": "  "}}),
    ] {
        let mut p = update_payload(&created, 1);
        for (k, v) in bad.as_object().unwrap() {
            p[k] = v.clone();
        }
        call_err(&data, "/agents/save", p);
        let after = agent_detail(&data, &id);
        assert_eq!(after["revision"], json!(1), "revision changed after invalid save {bad}");
        assert_eq!(after["instructions"], json!("valid original instructions"));
        assert_eq!(after["thinkingLevel"], json!("medium"));
    }

    // Positive control: valid update with baseRevision 1 succeeds and becomes revision 2.
    let ok = update_role_ok(&data, &created, 1, json!({"thinkingLevel": "low", "name": "Validation Target V2"}));
    assert_eq!(ok["revision"], json!(2));
    assert_eq!(ok["thinkingLevel"], json!("low"));
    assert_eq!(ok["name"], json!("Validation Target V2"));

    cleanup_dir(&base);
}

#[test]
fn m1_05_duplicate_builtin_creates_independent_custom_copy() {
    let base = unique_base("m1-05");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let _forge = crate::forge_for(&data).unwrap();

    let src_before = agent_detail(&data, "builtin:executor");
    let copy_res = call_ok(&data, "/agents/duplicate", json!({"id": "builtin:executor"}));
    let copy = &copy_res["agent"];
    assert!(copy.is_object(), "duplicate returns agent: {copy_res}");

    let copy_id = copy["id"].as_str().unwrap();
    assert!(!copy_id.starts_with("builtin:") && copy_id != "builtin:executor");
    assert_eq!(copy["builtin"], json!(false));
    assert_eq!(copy["revision"], json!(1));
    assert_eq!(copy["archived"], json!(false));
    assert_eq!(copy["name"], json!(format!("{} Copy", src_before["name"].as_str().unwrap())));
    for key in ["instructions", "roleWrite", "outputKind", "thinkingLevel", "model"] {
        assert_eq!(copy[key], src_before[key], "duplicate must copy {key}");
    }
    assert_eq!(sorted_strings(&copy["skills"]), sorted_strings(&src_before["skills"]));
    assert_eq!(sorted_strings(&copy["tools"]), sorted_strings(&src_before["tools"]));

    // Explicit name is honored.
    let named = call_ok(&data, "/agents/duplicate", json!({"id": "builtin:executor", "name": "Executor Twin"}));
    assert_eq!(named["agent"]["name"], json!("Executor Twin"));

    // Unknown source id errors.
    call_err(&data, "/agents/duplicate", json!({"id": "nonexistent-source-role"}));

    // Editing copy must NOT change original builtin:executor.
    update_role_ok(&data, copy, 1, json!({"instructions": "EDITED_COPY_INSTRUCTIONS_ONLY"}));
    assert_eq!(agent_detail(&data, copy_id)["instructions"], json!("EDITED_COPY_INSTRUCTIONS_ONLY"));
    let src_after = agent_detail(&data, "builtin:executor");
    assert_eq!(src_after["revision"], src_before["revision"]);
    assert_eq!(src_after["instructions"], src_before["instructions"]);

    cleanup_dir(&base);
}

#[test]
fn m1_06_archive_rules_and_archived_agent_cannot_run() {
    let base = unique_base("m1-06");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();
    let ws = base.join("ws");
    let project = open_project(&forge, &ws);

    // Builtin cannot be archived.
    call_err(&data, "/agents/archive", json!({"id": "builtin:researcher"}));
    assert!(agent_list(&data).iter().any(|a| a["id"] == json!("builtin:researcher")));
    assert_eq!(agent_detail(&data, "builtin:researcher")["archived"], json!(false));

    // Unknown id archive errors.
    call_err(&data, "/agents/archive", json!({"id": "does-not-exist-archive"}));

    // Custom role with a pre-opened lane.
    let custom = save_role_ok(&data, json!({"name": "Archivable Role", "instructions": "archivable role"}));
    let cid = custom["id"].as_str().unwrap().to_string();
    let lane = open_lane(&data, project.id.as_str(), &cid, json!({}));

    let ok = call_ok(&data, "/agents/archive", json!({"id": cid}));
    assert_eq!(ok["ok"], json!(true));
    assert!(!agent_list(&data).iter().any(|a| a["id"] == json!(cid)), "archived custom omitted from /agents");
    assert_eq!(agent_detail(&data, &cid)["archived"], json!(true));

    // /run with archived agent id directly → Err.
    call_err(
        &data,
        "/run",
        json!({
            "projectId": project.id.as_str(),
            "workspace": project.root,
            "prompt": "should not run archived role",
            "agent": cid,
            "threadId": "m106-archived-direct-thread"
        }),
    );

    // /run on existing lane whose role was archived → Err and no run row for lane thread.
    let lane_thread = lane["threadId"].as_str().unwrap();
    let before = forge.storage.list_runs_for_task(lane_thread, 10).unwrap().len();
    call_err(
        &data,
        "/run",
        json!({
            "projectId": project.id.as_str(),
            "workspace": project.root,
            "prompt": "lane run after role archive",
            "threadId": lane_thread
        }),
    );
    assert_eq!(forge.storage.list_runs_for_task(lane_thread, 10).unwrap().len(), before);

    cleanup_dir(&base);
}

// ---------------------------------------------------------------------------
// M1-07 .. M1-09: lane opening, idempotency, validation, newLane
// ---------------------------------------------------------------------------

#[test]
fn m1_07_agent_lanes_default_idempotent_and_per_agent() {
    let base = unique_base("m1-07");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();
    let project = open_project(&forge, &base.join("ws"));

    let l1 = open_lane(&data, project.id.as_str(), "builtin:research", json!({}));
    let l1_again = open_lane(&data, project.id.as_str(), "builtin:research", json!({"newLane": false}));
    assert_eq!(l1["id"], l1_again["id"]);
    assert_eq!(l1["threadId"], l1_again["threadId"]);
    assert_eq!(l1["projectId"], json!(project.id.as_str()));
    assert_eq!(l1["agentId"], json!("builtin:research"));
    assert_lane_thread_id_safe(l1["threadId"].as_str().unwrap(), "builtin:research");

    let lanes = list_lanes(&data, project.id.as_str());
    assert_eq!(lanes.len(), 1, "repeated default open must not duplicate lane: {lanes:?}");

    let l2 = open_lane(&data, project.id.as_str(), "builtin:executor", json!({}));
    assert_ne!(l1["id"], l2["id"]);
    assert_ne!(l1["threadId"], l2["threadId"]);
    assert_lane_thread_id_safe(l2["threadId"].as_str().unwrap(), "builtin:executor");
    let lanes2 = list_lanes(&data, project.id.as_str());
    assert_eq!(lanes2.len(), 2);

    // Lanes are scoped to projectId.
    let other_project = open_project(&forge, &base.join("ws-other"));
    assert!(list_lanes(&data, other_project.id.as_str()).is_empty());

    cleanup_dir(&base);
}

#[test]
fn m1_08_agent_lane_open_validation_errors_and_valid_control() {
    let base = unique_base("m1-08");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();
    let project = open_project(&forge, &base.join("ws"));

    // Unregistered projectId → Err, list for unknown project is Ok([]).
    call_err(&data, "/agent-lanes/open", json!({"projectId": "unregistered-project-xyz", "agentId": "builtin:research"}));
    assert!(list_lanes(&data, "unregistered-project-xyz").is_empty());

    // Unknown agentId → Err, list unchanged.
    call_err(&data, "/agent-lanes/open", json!({"projectId": project.id.as_str(), "agentId": "unknown-agent-xyz"}));
    assert!(list_lanes(&data, project.id.as_str()).is_empty());

    // Archived agentId → Err, list unchanged.
    let custom = save_role_ok(&data, json!({"name": "Soon Archived", "instructions": "soon archived"}));
    let cid = custom["id"].as_str().unwrap();
    call_ok(&data, "/agents/archive", json!({"id": cid}));
    call_err(&data, "/agent-lanes/open", json!({"projectId": project.id.as_str(), "agentId": cid}));
    assert!(list_lanes(&data, project.id.as_str()).is_empty());

    // Valid control succeeds.
    let ok = open_lane(&data, project.id.as_str(), "builtin:researcher", json!({"title": "Research chat"}));
    assert_eq!(ok["title"], json!("Research chat"));
    assert_eq!(list_lanes(&data, project.id.as_str()).len(), 1);

    cleanup_dir(&base);
}

#[test]
fn m1_09_agent_lanes_new_lane_creates_additional_thread() {
    let base = unique_base("m1-09");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();
    let project = open_project(&forge, &base.join("ws"));

    let l1 = open_lane(&data, project.id.as_str(), "builtin:research", json!({}));
    let l2 = open_lane(&data, project.id.as_str(), "builtin:research", json!({"newLane": true}));
    assert_ne!(l1["id"], l2["id"]);
    assert_ne!(l1["threadId"], l2["threadId"]);
    assert_eq!(l2["agentId"], l1["agentId"]);
    assert_eq!(l2["projectId"], l1["projectId"]);

    let lanes = list_lanes(&data, project.id.as_str());
    assert_eq!(lanes.len(), 2);
    assert!(lanes.iter().any(|l| l["id"] == l1["id"]) && lanes.iter().any(|l| l["id"] == l2["id"]));

    cleanup_dir(&base);
}

// ---------------------------------------------------------------------------
// M1-10 .. M1-16: lane-bound /run semantics over fake Pi + real bridge
// ---------------------------------------------------------------------------

#[test]
fn m1_10_lane_role_drift_forced_by_lane_agent() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-10", json!([
        {"contains": "ping-one", "text": "x-ack"},
        {"contains": "ping-y", "text": "y-ack"}
    ]));
    let ws = env.base.join("ws");
    let project = open_project(&env.forge, &ws);

    let role_x = save_role_ok(
        &env.data,
        json!({
            "name": "Lane Role X",
            "instructions": "You are specialist X. Unique marker ROLE_X_MARKER_9f2 in system.",
            "thinkingLevel": "low"
        }),
    );
    let role_y = save_role_ok(
        &env.data,
        json!({
            "name": "Lane Role Y",
            "instructions": "You are specialist Y. Unique marker ROLE_Y_MARKER_8e1 in system.",
            "thinkingLevel": "low"
        }),
    );
    let xid = role_x["id"].as_str().unwrap();
    let yid = role_y["id"].as_str().unwrap();
    let lane_x = open_lane(&env.data, project.id.as_str(), xid, json!({}));
    let thread_x = lane_x["threadId"].as_str().unwrap().to_string();
    let expected_sid = format!("session-{thread_x}");

    // Turn on X lane with explicit wrong role agent: roleY.id.
    let off1 = env.log_offset();
    let mut p1 = env.lane_run_params(&project, &lane_x, "ping-one from X lane");
    p1["agent"] = json!(yid);
    let r1 = env.run_chat(p1);
    assert_eq!(r1["sessionId"], json!(expected_sid), "lane run sessionId forced to session-<threadId>: {r1}");
    env.wait_completed(r1["runId"].as_str().unwrap());
    let s1 = payload_for_session(&env.model_entries_from(off1), &expected_sid);
    assert!(s1.contains("ROLE_X_MARKER_9f2"), "X marker must reach model for X lane: {s1}");
    assert!(!s1.contains("ROLE_Y_MARKER_8e1"), "Y marker must NOT reach model for X lane: {s1}");

    // Turn on X lane with agent: "auto" — still lane's role.
    let off2 = env.log_offset();
    let mut p2 = env.lane_run_params(&project, &lane_x, "ping-one with auto agent");
    p2["agent"] = json!("auto");
    let r2 = env.run_chat(p2);
    env.wait_completed(r2["runId"].as_str().unwrap());
    let s2 = payload_for_session(&env.model_entries_from(off2), &expected_sid);
    assert!(s2.contains("ROLE_X_MARKER_9f2"), "auto agent on X lane still uses X role: {s2}");
    assert!(!s2.contains("ROLE_Y_MARKER_8e1"), "auto agent on X lane must not inject Y marker: {s2}");

    // Positive control: Y lane with request agent pointing at X resolves Y.
    let lane_y = open_lane(&env.data, project.id.as_str(), yid, json!({}));
    let thread_y = lane_y["threadId"].as_str().unwrap().to_string();
    let expected_sid_y = format!("session-{thread_y}");
    let offy = env.log_offset();
    let mut py = env.lane_run_params(&project, &lane_y, "ping-y from Y lane");
    py["agent"] = json!(xid);
    let ry = env.run_chat(py);
    assert_eq!(ry["sessionId"], json!(expected_sid_y));
    env.wait_completed(ry["runId"].as_str().unwrap());
    let sy = payload_for_session(&env.model_entries_from(offy), &expected_sid_y);
    assert!(sy.contains("ROLE_Y_MARKER_8e1"), "Y lane must inject Y marker: {sy}");
    assert!(!sy.contains("ROLE_X_MARKER_9f2"), "Y lane must NOT inject X marker even when request agent=X: {sy}");
    finish_chat_env(env);
}

#[test]
fn m1_11_lane_session_persistence_and_role_model_thinking_defaults() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-11", json!([{"text": "turn reply ok"}]));
    let project = open_project(&env.forge, &env.base.join("ws"));

    let role_x = save_role_ok(
        &env.data,
        json!({
            "name": "Session X Role",
            "instructions": "Session X instructions",
            "model": {"provider": "fake", "id": "role-x-model"},
            "thinkingLevel": "high"
        }),
    );
    let role_y = save_role_ok(&env.data, json!({"name": "Session Y Role", "instructions": "Session Y instructions"}));
    let lane_x = open_lane(&env.data, project.id.as_str(), role_x["id"].as_str().unwrap(), json!({}));
    let lane_y = open_lane(&env.data, project.id.as_str(), role_y["id"].as_str().unwrap(), json!({}));

    let thread_x = lane_x["threadId"].as_str().unwrap().to_string();
    let expected_sid_x = format!("session-{thread_x}");

    // Turn 1 on X: omit model and thinkingLevel in request -> role defaults used.
    let mut p1 = env.lane_run_params(&project, &lane_x, "x turn 1 prompt");
    p1["model"] = Value::Null;
    p1.as_object_mut().unwrap().remove("model");
    let r1 = env.run_chat(p1);
    assert_eq!(r1["sessionId"], json!(expected_sid_x));
    let t1_sid = r1["sessionId"].as_str().unwrap().to_string();
    env.wait_completed(r1["runId"].as_str().unwrap());
    let creates_t1: Vec<Value> = env
        .all_log_entries()
        .into_iter()
        .filter(|e| e["method"] == json!("session.create") && e["params"]["sessionId"] == json!(t1_sid))
        .collect();
    assert!(!creates_t1.is_empty(), "session.create recorded for X turn 1");
    let c1 = &creates_t1[0]["params"];
    assert_eq!(c1["persistence"]["mode"], json!("persistent"), "turn 1 persistence.mode persistent: {c1}");
    assert_eq!(c1["persistence"]["restore"], json!(false), "turn 1 persistence.restore false: {c1}");
    assert_eq!(c1["model"]["provider"], json!("fake"), "role model provider default used: {c1}");
    assert_eq!(c1["model"]["id"], json!("role-x-model"), "role model id default used: {c1}");
    assert_eq!(c1["thinkingLevel"], json!("high"), "role thinkingLevel default passed to session: {c1}");

    // Turn 2 on X: same sessionId, persistence.restore == true.
    let r2 = env.run_chat(env.lane_run_params(&project, &lane_x, "x turn 2 prompt"));
    assert_eq!(r2["sessionId"], json!(expected_sid_x));
    env.wait_completed(r2["runId"].as_str().unwrap());
    let creates_all_x: Vec<Value> = env
        .all_log_entries()
        .into_iter()
        .filter(|e| e["method"] == json!("session.create") && e["params"]["sessionId"] == json!(expected_sid_x))
        .collect();
    assert!(creates_all_x.len() >= 2, "expected session.create on turn 2 as well: {creates_all_x:?}");
    let last_create_x = creates_all_x.last().unwrap();
    assert_eq!(last_create_x["params"]["persistence"]["mode"], json!("persistent"));
    assert_eq!(last_create_x["params"]["persistence"]["restore"], json!(true), "turn 2 persistence.restore true: {last_create_x}");

    // Different agent lane gets different sessionId and threadId.
    let lane_y_thread = lane_y["threadId"].as_str().unwrap().to_string();
    assert_ne!(lane_y_thread, thread_x);
    let ry = env.run_chat(env.lane_run_params(&project, &lane_y, "y turn 1 prompt"));
    let expected_sid_y = format!("session-{lane_y_thread}");
    assert_eq!(ry["sessionId"], json!(expected_sid_y));
    assert_ne!(ry["sessionId"], json!(expected_sid_x));
    env.wait_completed(ry["runId"].as_str().unwrap());
    finish_chat_env(env);
}

#[test]
fn m1_12_lane_cross_project_run_rejected_without_run_row() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-12", json!([{"text": "ok cross"}]));
    let proj_a = open_project(&env.forge, &env.base.join("ws-a"));
    let proj_b = open_project(&env.forge, &env.base.join("ws-b"));
    let lane = open_lane(&env.data, proj_a.id.as_str(), "builtin:research", json!({}));
    let thread = lane["threadId"].as_str().unwrap();

    let before = env.forge.storage.list_runs_for_task(thread, 10).unwrap().len();
    call_err(
        &env.data,
        "/run",
        json!({
            "projectId": proj_b.id.as_str(),
            "workspace": proj_b.root,
            "prompt": "cross project run should fail",
            "threadId": thread
        }),
    );
    assert_eq!(env.forge.storage.list_runs_for_task(thread, 10).unwrap().len(), before);

    // Positive control: same thread on project A succeeds.
    let ok = env.run_chat(env.lane_run_params(&proj_a, &lane, "same project A run succeeds"));
    env.wait_completed(ok["runId"].as_str().unwrap());
    assert_eq!(env.forge.storage.list_runs_for_task(thread, 10).unwrap().len(), before + 1);
    finish_chat_env(env);
}

#[test]
fn m1_13_lane_default_single_mode_no_mission_and_team_gated_by_can_delegate() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-13", json!([{"text": "single mode answer"}]));
    let project = open_project(&env.forge, &env.base.join("ws"));

    let role = save_role_ok(
        &env.data,
        json!({
            "name": "Non Delegating Role",
            "instructions": "Non delegating role instructions",
            "canDelegate": false
        }),
    );
    assert_eq!(role["canDelegate"], json!(false));
    let lane = open_lane(&env.data, project.id.as_str(), role["id"].as_str().unwrap(), json!({}));
    let thread = lane["threadId"].as_str().unwrap().to_string();

    // executionMode omitted → single chat run, no mission linked.
    let r1 = env.run_chat(env.lane_run_params(&project, &lane, "m13 default mode run"));
    let run1_id = r1["runId"].as_str().unwrap().to_string();
    env.wait_completed(&run1_id);
    assert_eq!(
        env.forge.storage.mission_for_run(&run1_id).unwrap(),
        None,
        "default executionMode on lane must run as single (no run_missions link)"
    );

    // executionMode "auto" → still single chat run for lane default.
    let mut p2 = env.lane_run_params(&project, &lane, "m13 auto mode run");
    p2["executionMode"] = json!("auto");
    let r2 = env.run_chat(p2);
    let run2_id = r2["runId"].as_str().unwrap().to_string();
    env.wait_completed(&run2_id);
    assert_eq!(env.forge.storage.mission_for_run(&run2_id).unwrap(), None);

    // Explicit "team" with canDelegate:false → Err and no new run row for thread.
    let count_before = env.forge.storage.list_runs_for_task(&thread, 20).unwrap().len();
    let mut p3 = env.lane_run_params(&project, &lane, "m13 explicit team denied");
    p3["executionMode"] = json!("team");
    env.run_chat_err(p3);
    assert_eq!(env.forge.storage.list_runs_for_task(&thread, 20).unwrap().len(), count_before);
    finish_chat_env(env);
}

#[test]
fn m1_14_lane_readonly_role_blocks_write_and_taskscope_allows() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-14", json!([]));
    let ro_target = env.base.join("ws").join("m14_readonly_target.txt");
    let ts_target = env.base.join("ws").join("m14_taskscope_target.txt");
    let ro_probe_file = env.base.join("ro-probe-result.json");
    let ts_probe_file = env.base.join("ts-probe-result.json");

    env.set_rules(json!([
        {
            "contains": "M14_RO_WRITE_PROMPT",
            "writeProbe": {
                "path": "m14_readonly_target.txt",
                "content": "RO_MUST_NOT_BE_WRITTEN",
                "resultPath": ro_probe_file.to_string_lossy().to_string()
            },
            "text": "ro write attempted"
        },
        {
            "contains": "M14_TS_WRITE_PROMPT",
            "writeProbe": {
                "path": "m14_taskscope_target.txt",
                "content": "TS_WRITE_CONTENT_OK_42",
                "resultPath": ts_probe_file.to_string_lossy().to_string()
            },
            "text": "ts write attempted"
        }
    ]));

    let project = open_project(&env.forge, &env.base.join("ws"));

    // Role tools are null so gateway write policy (not tool allowlist absence) must block the write.
    let ro_role = save_role_ok(
        &env.data,
        json!({
            "name": "ReadOnly Lane Role",
            "instructions": "Read only analysis role",
            "roleWrite": "readOnly",
            "tools": null,
            "canDelegate": false
        }),
    );
    let ts_role = save_role_ok(
        &env.data,
        json!({
            "name": "TaskScope Lane Role",
            "instructions": "Task scope write role",
            "roleWrite": "taskScope",
            "tools": null,
            "canDelegate": false
        }),
    );

    let ro_lane = open_lane(&env.data, project.id.as_str(), ro_role["id"].as_str().unwrap(), json!({}));
    let r_ro = env.run_chat(env.lane_run_params(&project, &ro_lane, "M14_RO_WRITE_PROMPT"));
    env.wait_completed(r_ro["runId"].as_str().unwrap());
    let ro_probe_val: Value = serde_json::from_str(
        &fs::read_to_string(&ro_probe_file).expect("readonly writeProbe must write probe result file"),
    )
    .unwrap();
    assert_ne!(ro_probe_val["success"], json!(true), "readonly role must block write_file even with approvalPolicy allow: {ro_probe_val}");
    assert!(!ro_target.exists(), "readonly target file must NOT exist on disk: {}", ro_target.display());

    // Positive control: taskScope role with approvalPolicy "allow" writes the file.
    let ts_lane = open_lane(&env.data, project.id.as_str(), ts_role["id"].as_str().unwrap(), json!({}));
    let r_ts = env.run_chat(env.lane_run_params(&project, &ts_lane, "M14_TS_WRITE_PROMPT"));
    env.wait_completed(r_ts["runId"].as_str().unwrap());
    let ts_probe_val: Value = serde_json::from_str(
        &fs::read_to_string(&ts_probe_file).expect("taskScope writeProbe must write probe result file"),
    )
    .unwrap();
    assert_eq!(ts_probe_val["success"], json!(true), "taskScope role should allow write_file with approvalPolicy allow: {ts_probe_val}");
    assert_eq!(fs::read_to_string(&ts_target).unwrap(), "TS_WRITE_CONTENT_OK_42");
    finish_chat_env(env);
}

#[test]
fn m1_15_role_revision_update_applies_to_existing_lane_next_turn() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-15", json!([{"text": "revision test ack"}]));
    let project = open_project(&env.forge, &env.base.join("ws"));

    let role_v1 = save_role_ok(
        &env.data,
        json!({
            "name": "Evolving Role",
            "instructions": "Version one instructions with unique marker ROLE_V1_MARK_aa11"
        }),
    );
    let id = role_v1["id"].as_str().unwrap().to_string();
    let lane = open_lane(&env.data, project.id.as_str(), &id, json!({}));
    let expected_sid = format!("session-{}", lane["threadId"].as_str().unwrap());

    // Turn 1 uses V1 instructions.
    let r1 = env.run_chat(env.lane_run_params(&project, &lane, "m15 turn one"));
    env.wait_completed(r1["runId"].as_str().unwrap());
    let t1_payload = payload_for_session(&env.all_log_entries().into_iter().filter(|e| {
        e["method"] == json!("session.create") || e["method"] == json!("session.prompt")
    }).collect::<Vec<_>>(), &expected_sid);
    assert!(t1_payload.contains("ROLE_V1_MARK_aa11"), "turn 1 should carry V1 marker: {t1_payload}");

    // Update role to revision 2 with V2 instructions marker.
    let role_v2 = update_role_ok(&env.data, &role_v1, 1, json!({
        "instructions": "Version two instructions with unique marker ROLE_V2_MARK_bb22"
    }));
    assert_eq!(role_v2["revision"], json!(2));

    // Turn 2 on same lane thread: threadId unchanged, model sees V2 and not V1.
    let off2 = env.log_offset();
    let r2 = env.run_chat(env.lane_run_params(&project, &lane, "m15 turn two"));
    assert_eq!(r2["threadId"], json!(lane["threadId"]));
    assert_eq!(r2["sessionId"], json!(expected_sid));
    env.wait_completed(r2["runId"].as_str().unwrap());

    let entries2 = env.model_entries_from(off2);
    let session_entries: Vec<&Value> = entries2
        .iter()
        .filter(|e| e["params"]["sessionId"] == json!(expected_sid))
        .collect();
    assert!(!session_entries.is_empty(), "turn 2 produced model session entries");
    let creates: Vec<&&Value> = session_entries.iter().filter(|e| e["method"] == json!("session.create")).collect();
    if !creates.is_empty() {
        for c in &creates {
            let sp = c["params"]["systemPrompt"].as_str().unwrap_or("");
            assert!(!sp.contains("ROLE_V1_MARK_aa11"), "turn 2 session.create systemPrompt must not carry stale V1: {sp}");
        }
        assert!(
            creates.iter().any(|c| c["params"]["systemPrompt"].as_str().unwrap_or("").contains("ROLE_V2_MARK_bb22")),
            "turn 2 session.create systemPrompt must carry V2 marker"
        );
    } else {
        // Warm session without re-create: current turn prompt payload must carry V2 and not V1.
        let last_prompt = session_entries
            .iter()
            .rev()
            .find(|e| e["method"] == json!("session.prompt"))
            .expect("turn 2 session.prompt logged");
        let msg = last_prompt["params"]["message"].as_str().unwrap_or("");
        assert!(msg.contains("ROLE_V2_MARK_bb22"), "turn 2 prompt must carry V2 marker: {msg}");
        assert!(!msg.contains("ROLE_V1_MARK_aa11"), "turn 2 prompt must not carry V1 marker: {msg}");
    }
    finish_chat_env(env);
}

#[test]
fn m1_16_lane_session_lease_serial_lock_during_inflight_turn() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = start_chat_env("m1-16", json!([
        {"contains": "M16_SLOW_PROMPT", "delayMs": 1200, "text": "m16 slow finished"},
        {"contains": "M16_SECOND_PROMPT", "text": "m16 second finished"},
        {"contains": "M16_THIRD_PROMPT", "text": "m16 third finished"}
    ]));
    let project = open_project(&env.forge, &env.base.join("ws"));
    let lane = open_lane(&env.data, project.id.as_str(), "builtin:research", json!({}));
    let thread = lane["threadId"].as_str().unwrap().to_string();

    // Turn 1 delayed 1200ms.
    let r1 = env.run_chat(env.lane_run_params(&project, &lane, "M16_SLOW_PROMPT turn 1"));
    let run1 = r1["runId"].as_str().unwrap().to_string();

    // Wait until fake Pi has actually received session.prompt for turn 1 (session lease held).
    let start = Instant::now();
    loop {
        let saw_prompt = env.all_log_entries().iter().any(|e| {
            e["method"] == json!("session.prompt")
                && e["params"]["message"].as_str().map(|m| m.contains("M16_SLOW_PROMPT")).unwrap_or(false)
        });
        if saw_prompt {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "turn 1 session.prompt never reached fake Pi");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Immediate second /run on same lane thread → Err (session lease busy).
    env.run_chat_err(env.lane_run_params(&project, &lane, "M16_SECOND_PROMPT concurrent"));

    // After turn 1 reaches completed, follow-up run succeeds.
    env.wait_completed(&run1);
    let r3 = env.run_chat(env.lane_run_params(&project, &lane, "M16_THIRD_PROMPT after completion"));
    let run3 = r3["runId"].as_str().unwrap().to_string();
    assert_ne!(run1, run3);
    env.wait_completed(&run3);
    finish_chat_env(env);
}

// ---------------------------------------------------------------------------
// M1-17 .. M1-19: pure resolve_role_execution profile resolution (no model calls)
// ---------------------------------------------------------------------------

fn pure_mission(
    data: &Path,
    forge: &Arc<Forge>,
    policy: Value,
    card_agent: Option<&str>,
    card_output_kind: Option<&str>,
) -> MissionState {
    write_ui_settings(data);
    let proj = open_project(forge, &data.parent().unwrap().join("ws-pure"));
    let svc = MissionService::new(forge);
    let mut p = json!({"confirmMode": "auto"});
    for (k, v) in policy.as_object().unwrap() {
        p[k] = v.clone();
    }
    let mid = svc
        .create(
            proj.id.as_str().to_string(),
            "".into(),
            "pure role profile resolution objective".into(),
            Some("standard".into()),
            Some(1),
            p,
            json!({}),
            "test",
            None,
        )
        .unwrap()
        .id;
    let mut card_json = json!({
        "id": "PT1",
        "objective": "pure worker task objective",
        "kind": "feature",
        "dependsOn": [],
        "writeScope": ["src/pure_target.rs"],
        "readScope": [],
        "risk": "low",
        "verifyLevel": 1,
        "profile": "worker"
    });
    if let Some(a) = card_agent {
        card_json["agentId"] = json!(a);
    }
    if let Some(ok) = card_output_kind {
        card_json["outputKind"] = json!(ok);
    }
    let card = serde_json::from_value(card_json).expect("TaskCard deserializes");
    svc.execute(&mid, Command::AddTasks { plan_version: 1, tasks: vec![card] }, "test", None)
        .expect("AddTasks for pure profile mission succeeds");
    svc.state(&mid).unwrap()
}

fn task_of<'a>(st: &'a MissionState, id: &str) -> Option<&'a forge_mission::state::TaskState> {
    st.tasks.iter().find(|t| t.id == id)
}

#[test]
fn m1_17_resolve_role_execution_instructions_model_thinking_tools_and_agent_precedence() {
    // Compile-time touch of public domain enums listed in contract (serde values covered via bridge).
    assert_eq!(serde_json::to_value(RoleWriteMode::ReadOnly).unwrap(), json!("readOnly"));
    assert!(!RoleOutputKind::Patch.is_report());

    let base = unique_base("m1-17");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let role = save_role_ok(
        &data,
        json!({
            "name": "Pure Role A",
            "instructions": "PURE_ROLE_A_INSTRUCTIONS_MARKER_77",
            "model": {"provider": "prov-x", "id": "model-y"},
            "thinkingLevel": "high",
            "roleWrite": "taskScope",
            "outputKind": "patch",
            "tools": ["read_file", "list_files"]
        }),
    );
    let role_b = save_role_ok(
        &data,
        json!({
            "name": "Pure Policy Role B",
            "instructions": "POLICY_ROLE_B_INSTRUCTIONS_MARKER_88",
            "roleWrite": "workspace",
            "outputKind": "patch"
        }),
    );

    // Card agent_id wins over state.policy["agent"]; model/thinking/instructions resolved.
    let st = pure_mission(
        &data,
        &forge,
        json!({"agent": role_b["id"]}),
        role["id"].as_str(),
        None,
    );
    let prof = crate::mission::runner::resolve_role_execution(&forge, &st, task_of(&st, "PT1"));
    let extra = prof.extra_instructions.as_deref().expect("role instructions in extra_instructions");
    assert!(extra.contains("PURE_ROLE_A_INSTRUCTIONS_MARKER_77"), "task role instructions marker expected: {extra}");
    assert!(!extra.contains("POLICY_ROLE_B_INSTRUCTIONS_MARKER_88"), "policy role must not override explicit task role");
    let m = prof.model.as_ref().expect("role explicit model sets profile.model");
    assert_eq!(m.provider, "prov-x");
    assert_eq!(m.id, "model-y");
    assert_eq!(prof.thinking_level, "high");
    assert_ne!(prof.approval_policy, "readonly", "taskScope role must not force readonly");

    // Policy agent used when card has no agent_id (policy["agent"] != "auto").
    let st_policy = pure_mission(&data, &forge, json!({"agent": role_b["id"]}), None, None);
    let prof_p = crate::mission::runner::resolve_role_execution(&forge, &st_policy, task_of(&st_policy, "PT1"));
    assert!(prof_p.extra_instructions.as_deref().unwrap_or("").contains("POLICY_ROLE_B_INSTRUCTIONS_MARKER_88"));

    // policy["agent"] == "auto" ignored when card has no agent_id.
    let st_auto = pure_mission(&data, &forge, json!({"agent": "auto"}), None, None);
    let prof_auto = crate::mission::runner::resolve_role_execution(&forge, &st_auto, task_of(&st_auto, "PT1"));
    assert_eq!(prof_auto.extra_instructions, None, "policy agent 'auto' must not resolve a specific role");

    cleanup_dir(&base);
}

#[test]
fn m1_18_resolve_role_execution_readonly_write_mode_and_tool_allowlist() {
    let base = unique_base("m1-18");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let ro_role = save_role_ok(
        &data,
        json!({
            "name": "Pure ReadOnly Role",
            "instructions": "read only pure role",
            "roleWrite": "readOnly",
            "outputKind": "report",
            "tools": null
        }),
    );
    let st_ro = pure_mission(&data, &forge, json!({}), ro_role["id"].as_str(), None);
    let prof_ro = crate::mission::runner::resolve_role_execution(&forge, &st_ro, task_of(&st_ro, "PT1"));
    assert_eq!(prof_ro.approval_policy, "readonly", "readOnly role forces readonly approval policy");
    let tools_ro = prof_ro.tools_override.as_ref().expect("readOnly role sets tools_override Some(vec)");
    for forbidden in ["edit_file", "write_file", "run_command"] {
        assert!(!tools_ro.iter().any(|t| t == forbidden), "readOnly tools must not contain {forbidden}: {tools_ro:?}");
    }
    assert!(tools_ro.iter().any(|t| t == "read_file"), "readOnly tools include read_file: {tools_ro:?}");

    // Non-readOnly role with explicit rev.tools list: no write tools, and NOT forced readonly.
    let scope_role = save_role_ok(
        &data,
        json!({
            "name": "Pure TaskScope Tools Role",
            "instructions": "task scope pure role",
            "roleWrite": "taskScope",
            "outputKind": "patch",
            "tools": ["read_file", "list_files"]
        }),
    );
    let st_ts = pure_mission(&data, &forge, json!({}), scope_role["id"].as_str(), None);
    let prof_ts = crate::mission::runner::resolve_role_execution(&forge, &st_ts, task_of(&st_ts, "PT1"));
    assert_ne!(prof_ts.approval_policy, "readonly", "non-readOnly roleWrite must NOT force readonly");
    let tools_ts = prof_ts.tools_override.as_ref().expect("explicit rev.tools non-empty produces tools_override");
    assert!(!tools_ts.iter().any(|t| t == "edit_file"), "explicit tools without edit_file must exclude edit_file: {tools_ts:?}");
    assert!(!tools_ts.iter().any(|t| t == "write_file"), "explicit tools without write_file must exclude write_file: {tools_ts:?}");
    assert!(tools_ts.iter().any(|t| t == "read_file"));

    // workspace / land / None also do not force readonly.
    for rw in [json!("workspace"), json!("land"), Value::Null] {
        let r = save_role_ok(&data, json!({"name": format!("rw-{rw}"), "instructions": "rw mode test", "roleWrite": rw}));
        let st = pure_mission(&data, &forge, json!({}), r["id"].as_str(), None);
        let prof = crate::mission::runner::resolve_role_execution(&forge, &st, task_of(&st, "PT1"));
        assert_ne!(prof.approval_policy, "readonly", "roleWrite={rw} must not force readonly");
    }

    cleanup_dir(&base);
}

#[test]
fn m1_19_resolve_role_execution_report_only_matrix_and_no_role_control() {
    let base = unique_base("m1-19");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    for (kind, expected) in [("report", true), ("spec", true), ("triage", true), ("review", true), ("patch", false)] {
        let r = save_role_ok(
            &data,
            json!({
                "name": format!("Pure Kind {kind}"),
                "instructions": "kind role instructions",
                "outputKind": kind
            }),
        );
        let st = pure_mission(&data, &forge, json!({}), r["id"].as_str(), None);
        let prof = crate::mission::runner::resolve_role_execution(&forge, &st, task_of(&st, "PT1"));
        assert_eq!(prof.report_only, expected, "role outputKind {kind} report_only mismatch");
    }

    // task.card.output_kind explicit overrides role's outputKind in BOTH directions.
    let report_role = save_role_ok(&data, json!({"name": "Override R", "instructions": "r", "outputKind": "report"}));
    let st_override_false = pure_mission(&data, &forge, json!({}), report_role["id"].as_str(), Some("patch"));
    let prof_of = crate::mission::runner::resolve_role_execution(&forge, &st_override_false, task_of(&st_override_false, "PT1"));
    assert!(!prof_of.report_only, "card outputKind patch overrides role report -> report_only false");

    let patch_role = save_role_ok(&data, json!({"name": "Override P", "instructions": "p", "outputKind": "patch"}));
    let st_override_true = pure_mission(&data, &forge, json!({}), patch_role["id"].as_str(), Some("spec"));
    let prof_ot = crate::mission::runner::resolve_role_execution(&forge, &st_override_true, task_of(&st_override_true, "PT1"));
    assert!(prof_ot.report_only, "card outputKind spec overrides role patch -> report_only true");

    // Positive control: no role on policy or task card → report_only false, extra_instructions None.
    let st_none = pure_mission(&data, &forge, json!({}), None, None);
    let prof_none = crate::mission::runner::resolve_role_execution(&forge, &st_none, task_of(&st_none, "PT1"));
    assert!(!prof_none.report_only);
    assert_eq!(prof_none.extra_instructions, None);

    cleanup_dir(&base);
}

// ---------------------------------------------------------------------------
// M1-20 .. M1-21: real MissionRunner report-only vs patch worker behavior
// ---------------------------------------------------------------------------

fn wait_mission_until<F: Fn(&MissionState) -> bool>(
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
                "status={} pause={:?} tasks={:?} gates={:?} attempts={:?}",
                st.status,
                st.pause_reason,
                st.tasks.iter().map(|t| (&t.id, &t.status, &t.card.objective)).collect::<Vec<_>>(),
                st.gates.iter().map(|g| (&g.name, &g.status)).collect::<Vec<_>>(),
                st.attempts.iter().map(|a| (&a.id, &a.status, &a.reason)).collect::<Vec<_>>()
            );
            if pred(&st) {
                return st;
            }
        }
        if let Ok(st) = svc.state(mid) {
            crate::mission::runner::schedule(forge, &st);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let trace = forge
        .storage
        .mission_trace_list(mid, 0, 1000)
        .unwrap_or_default()
        .iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    panic!("timed out waiting for {label} on {mid}; last: {last}\ntrace tail: {}", trace.chars().rev().take(2000).collect::<String>().chars().rev().collect::<String>());
}

#[test]
fn m1_20_report_role_task_merges_without_changes_and_publishes_full_report() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let base = unique_base("m1-20");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m20-model-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), recording_fake_pi_js(&log_file)).unwrap();

    let mut report_text = String::from("REPORT_HEAD_11aa Strategy analysis report:\n");
    while report_text.len() < 1400 {
        report_text.push_str("Evidence-backed strategic findings with tradeoffs and recommendations. ");
    }
    report_text.push_str("\nConclusion of report. REPORT_TAIL_77zz");
    assert!(report_text.len() > 1200);

    let planner_payload = json!({
        "tasks": [
            {
                "id": "R1",
                "objective": "Analyze strategy and write report",
                "kind": "feature",
                "dependsOn": [],
                "writeScope": [],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "agentId": "builtin:research",
                "outputKind": "report"
            },
            {
                "id": "D2",
                "objective": "Implement based on report",
                "kind": "feature",
                "dependsOn": ["R1"],
                "writeScope": ["src/out.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "outputKind": "patch"
            }
        ]
    });
    let planner_text = planner_payload.to_string();

    // Rule order matters: planner first, T2 by its own objective BEFORE T1 so T2 prompt
    // containing upstream context can never match T1's objective rule.
    let rules = json!([
        {"contains": "Produce the JSON task plan", "text": planner_text},
        {
            "contains": "Implement based on report",
            "writes": [{"path": "src/out.txt", "content": "out-from-report-ok\n"}],
            "text": "implemented out.txt from upstream report"
        },
        {"contains": "Analyze strategy", "text": report_text}
    ]);
    fs::write(rt_dir.join("scenario.json"), json!({"rules": rules}).to_string()).unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M1-20");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let ws = base.join("ws");
        write_cargo_fixture(&ws, "m20_report_fixture");
        let original_lib = fs::read_to_string(ws.join("src/lib.rs")).unwrap();
        let p = forge.projects.open_project(&ws).unwrap();

        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "M20 strategic research then delivery".into(),
                Some("quick".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 2, "alwaysPlan": true}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        let done = wait_mission_until(&forge, &mid, Duration::from_secs(45), "M1-20 mission completed", |st| {
            st.status == "completed"
        });
        assert_eq!(done.status, "completed");

        let t1 = done.tasks.iter().find(|t| t.id == "R1").expect("task R1 present in plan");
        assert_eq!(t1.status, "merged", "report task R1 must merge despite 0 file changes: {:?}", done.tasks.iter().map(|t| (&t.id, &t.status)).collect::<Vec<_>>());
        let t1_attempts: Vec<_> = done.attempts.iter().filter(|a| a.task_id.as_deref() == Some("R1")).collect();
        assert!(!t1_attempts.is_empty(), "R1 must have run attempts");
        assert!(
            t1_attempts.iter().all(|a| a.changed_files.is_empty()),
            "R1 attempts must have empty changed_files: {:?}",
            t1_attempts.iter().map(|a| &a.changed_files).collect::<Vec<_>>()
        );

        // Original source file unchanged; T2's own file merged.
        assert_eq!(fs::read_to_string(ws.join("src/lib.rs")).unwrap(), original_lib, "original src/lib.rs unchanged");
        assert_eq!(fs::read_to_string(ws.join("src/out.txt")).unwrap(), "out-from-report-ok\n");

        // Blackboard carries full report fact keyed role-report/...
        let has_report_fact = done.blackboard.iter().any(|b| {
            b.kind == "fact"
                && b.key.starts_with("role-report/")
                && b.superseded_by.is_none()
                && b.value["report"]
                    .as_str()
                    .map(|s| s.contains("REPORT_HEAD_11aa") && s.contains("REPORT_TAIL_77zz"))
                    .unwrap_or(false)
        });
        assert!(has_report_fact, "blackboard must contain active role-report/* fact with FULL report value: {:?}", done.blackboard);

        // Downstream T2 prompt received full upstream report tail (not truncated summary).
        let logs: Vec<Value> = fs::read_to_string(&log_file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect();
        let t2_prompts: Vec<&str> = logs
            .iter()
            .filter(|e| e["method"] == json!("session.prompt"))
            .filter_map(|e| e["params"]["message"].as_str())
            .filter(|m| m.contains("Implement based on report"))
            .collect();
        assert!(!t2_prompts.is_empty(), "expected session.prompt for T2 in model log");
        assert!(
            t2_prompts.iter().any(|m| m.contains("REPORT_TAIL_77zz")),
            "T2 session.prompt must contain full upstream report ending REPORT_TAIL_77zz"
        );
        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}

#[test]
fn m1_21_patch_role_task_with_zero_changes_fails_and_never_merges() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let base = unique_base("m1-21");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m21-model-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), recording_fake_pi_js(&log_file)).unwrap();

    let planner_payload = json!({
        "tasks": [
            {
                "id": "P1",
                "objective": "Patch code with executor patch role",
                "kind": "feature",
                "dependsOn": [],
                "writeScope": ["src/never_written_p1.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "agentId": "builtin:executor",
                "outputKind": "patch"
            }
        ]
    });
    let rules = json!([
        {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
        // Negative control: patch role talks but writes zero files.
        {"contains": "Patch code with executor patch role", "text": "Reviewed the patch requirements and decided no edits are needed right now."}
    ]);
    fs::write(rt_dir.join("scenario.json"), json!({"rules": rules}).to_string()).unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        let _runtime_cleanup = crate::install_test_runtime(&data_dir, &rt_dir)
            .await
            .expect("install fake Pi runtime for M1-21");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let ws = base.join("ws");
        write_cargo_fixture(&ws, "m21_patch_fixture");
        let p = forge.projects.open_project(&ws).unwrap();

        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "M21 patch task negative control objective".into(),
                Some("quick".into()),
                Some(3),
                json!({"confirmMode": "auto", "maxAgents": 1, "alwaysPlan": true}),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        let st = wait_mission_until(&forge, &mid, Duration::from_secs(35), "M1-21 patch task failed terminal state", |st| {
            st.tasks.iter().any(|t| t.id == "P1" && t.status == "failed")
                || st.status == "paused"
                || st.status == "failed"
        });
        assert!(
            st.tasks.iter().any(|t| t.id == "P1" && t.status == "failed") || st.status == "paused" || st.status == "failed",
            "zero-change patch task must fail (task failed or mission failed/paused), got status={} tasks={:?}",
            st.status,
            st.tasks.iter().map(|t| (&t.id, &t.status)).collect::<Vec<_>>()
        );
        let p1 = st.tasks.iter().find(|t| t.id == "P1").expect("task P1 in state");
        assert_ne!(p1.status, "merged", "zero-change patch task must never merge");
        assert_eq!(p1.status, "failed", "zero-change patch task status should be failed: {p1:?}");
        assert!(
            st.attempts.iter().filter(|a| a.task_id.as_deref() == Some("P1")).all(|a| a.changed_files.is_empty()),
            "no P1 attempt should record changed files"
        );
        let has_failure_surface = st.inbox.iter().any(|i| i.status == "open" && is_failure_inbox(&i.kind))
            || st.inbox.iter().any(|i| i.status == "open" && i.kind == "triage")
            || st.pause_reason.is_some()
            || st.attempts.iter().any(|a| a.task_id.as_deref() == Some("P1") && a.reason.is_some());
        assert!(has_failure_surface, "expected failure inbox / pause reason / attempt failure reason: pause={:?} inbox={:?}", st.pause_reason, st.inbox.iter().map(|i| (&i.kind, &i.status)).collect::<Vec<_>>());
        assert!(!ws.join("src/never_written_p1.txt").exists(), "negative control target file must not exist");

        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}
