//! M2 acceptance tests: org team templates (slots/edges/overrides/validation),
//! `builtin:engineering-org` catalog, org policy snapshots, slot-aware role
//! execution profiles, maxSwarm/maxActiveAgents scheduling, planner roster
//! passthrough, and real worktree isolation semantics (M2-01 .. M2-18).
//!
//! Written BEFORE production implementation against the public M2 contract only.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::{Forge, TeamService};
use forge_mission::decide::Command;
use forge_mission::events::{MissionEvent, TaskCard};
use forge_mission::service::MissionService;
use forge_mission::state::MissionState;
use forge_mission_runner::IsolationMode;
use serde_json::{json, Value};

use crate::mission::runner_e2e_tests::E2E_LOCK;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_base(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "forge-m2-{tag}-{}-{}-{n}",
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

fn role_payload(overrides: Value) -> Value {
    let mut base = json!({
        "name": "M2 Test Role",
        "description": "role description",
        "role": null,
        "avatar": null,
        "instructions": "Base M2 instructions.",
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
    assert!(
        v["agent"].is_object(),
        "save must return agent RoleJson: {v}"
    );
    v["agent"].clone()
}

fn update_role_ok(data: &Path, role: &Value, base_rev: u64, overrides: Value) -> Value {
    let mut p = json!({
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
    });
    for (k, v) in overrides.as_object().expect("overrides object") {
        p[k] = v.clone();
    }
    let out = call_ok(data, "/agents/save", p);
    assert!(out["agent"].is_object(), "update must return agent: {out}");
    out["agent"].clone()
}

fn open_project(forge: &Arc<Forge>, dir: &Path) -> forge_domain::Project {
    fs::create_dir_all(dir).unwrap();
    forge.projects.open_project(dir).unwrap()
}

// ---------------------------------------------------------------------------
// Team bridge helpers
// ---------------------------------------------------------------------------

fn teams_list_params(data: &Path, params: Value) -> Vec<Value> {
    let v = call_ok(data, "/teams/list", params);
    v["teams"]
        .as_array()
        .unwrap_or_else(|| panic!("/teams/list must return teams array: {v}"))
        .clone()
}

fn teams_list(data: &Path) -> Vec<Value> {
    teams_list_params(data, json!({}))
}

fn team_detail(data: &Path, id: &str) -> Value {
    let v = call_ok(data, "/teams/detail", json!({"id": id}));
    assert!(
        v["team"].is_object(),
        "/teams/detail must return team object: {v}"
    );
    v["team"].clone()
}

fn save_team_ok(data: &Path, params: Value) -> Value {
    let v = call_ok(data, "/teams/save", params);
    assert!(
        v["team"].is_object(),
        "/teams/save must return team object: {v}"
    );
    v["team"].clone()
}

/// Valid create payload WITHOUT `id` and WITHOUT `baseRevision`, so mutating a
/// fresh clone always exercises create (never accidentally hits CAS update Err).
/// Uses 3 DISTINCT builtin agentIds so slot-uniqueness rules are isolated.
fn valid_team_payload(name: &str) -> Value {
    json!({
        "name": name,
        "description": "M2 baseline custom team",
        "approverTitle": "Baseline Approver",
        "coordination": "lead_worker",
        "maxActiveAgents": 4,
        "allowTemporaryAgents": true,
        "slots": [
            {"slotId": "lead", "agentId": "builtin:engineering-manager", "parentSlot": null, "responsibility": "lead resp", "required": true, "maxSwarm": 1},
            {"slotId": "exec-a", "agentId": "builtin:executor", "parentSlot": "lead", "responsibility": "exec A resp", "required": true, "maxSwarm": 2},
            {"slotId": "exec-b", "agentId": "builtin:lander", "parentSlot": "lead", "responsibility": "exec B resp", "required": true, "maxSwarm": 1}
        ],
        "edges": [
            {"fromSlot": "lead", "toSlot": "exec-a", "kind": "report"},
            {"fromSlot": "exec-a", "toSlot": "lead", "kind": "chat"}
        ]
    })
}

fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        let u = c as u32;
        (0x2E80..=0x9FFF).contains(&u)
            || (0x3000..=0x303F).contains(&u)
            || (0xFF00..=0xFFEF).contains(&u)
            || (0xAC00..=0xD7AF).contains(&u)
    })
}

// ---------------------------------------------------------------------------
// Pure MissionState helpers for resolve_role_execution
// ---------------------------------------------------------------------------

fn draft_mission_with_cards(
    forge: &Arc<Forge>,
    ws_dir: &Path,
    policy: Value,
    cards: Vec<Value>,
) -> (String, MissionState) {
    let proj = open_project(forge, ws_dir);
    let svc = MissionService::new(forge);
    let mut p = json!({"confirmMode": "auto"});
    for (k, v) in policy.as_object().expect("policy object") {
        p[k] = v.clone();
    }
    let mid = svc
        .create(
            proj.id.as_str().to_string(),
            "".into(),
            "M2 slot profile resolution objective".into(),
            Some("standard".into()),
            Some(1),
            p,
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
        .expect("AddTasks for draft mission succeeds");
    }
    let st = svc.state(&mid).unwrap();
    (mid, st)
}

fn worker_card(id: &str, slot_id: Option<&str>, agent_id: Option<&str>) -> Value {
    let mut c = json!({
        "id": id,
        "objective": format!("worker objective for {id}"),
        "kind": "feature",
        "dependsOn": [],
        "writeScope": [format!("src/{}.rs", id.to_lowercase())],
        "readScope": [],
        "risk": "low",
        "verifyLevel": 1,
        "profile": "worker"
    });
    if let Some(s) = slot_id {
        c["slotId"] = json!(s);
    }
    if let Some(a) = agent_id {
        c["agentId"] = json!(a);
    }
    c
}

fn task_of<'a>(st: &'a MissionState, id: &str) -> &'a forge_mission::state::TaskState {
    st.tasks
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("task {id} must exist in state tasks"))
}

// ===========================================================================
// M2-01: builtin:engineering-org template exact catalog & idempotent seeding
// ===========================================================================

#[test]
fn m2_01_builtin_engineering_org_shape_and_idempotent_seed() {
    let base = unique_base("m2-01");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();

    // Open Forge explicitly multiple times around bridge calls to prove seeding idempotency.
    let f1 = Forge::open(&data).unwrap();
    drop(f1);
    let list1 = teams_list(&data);
    let f2 = Forge::open(&data).unwrap();
    drop(f2);
    let list2 = teams_list(&data);

    let matching1: Vec<&Value> = list2
        .iter()
        .filter(|t| t["id"] == json!("builtin:engineering-org"))
        .collect();
    assert_eq!(
        matching1.len(),
        1,
        "after two Forge::open + bridge opens /teams/list must have exactly ONE builtin:engineering-org (first list len {}): {list2:?}",
        list1.len()
    );
    let summary = matching1[0];
    assert_eq!(summary["builtin"], json!(true));
    for key in ["activeRevision", "memberCount", "updatedAt"] {
        assert!(
            summary[key].as_u64().is_some() || summary[key].as_i64().is_some(),
            "summary {key} number: {summary}"
        );
    }
    assert!(
        summary["description"].is_string(),
        "summary description string: {summary}"
    );

    let team = team_detail(&data, "builtin:engineering-org");
    assert_eq!(team["builtin"], json!(true), "builtin flag true: {team}");
    assert_eq!(team["archived"], json!(false), "not archived: {team}");
    let name = team["name"].as_str().expect("name string");
    assert!(
        !name.trim().is_empty() && !has_cjk(name),
        "name must be non-empty English (no CJK): {name}"
    );
    assert!(
        team["approverTitle"]
            .as_str()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false),
        "approverTitle must be non-empty string: {team}"
    );
    assert_eq!(
        team["allowTemporaryAgents"],
        json!(true),
        "allowTemporaryAgents true"
    );
    assert!(
        team["maxActiveAgents"].as_u64().unwrap_or(0) >= 1,
        "maxActiveAgents >= 1: {team}"
    );

    let slots = team["slots"].as_array().expect("slots array");
    assert_eq!(slots.len(), 8, "expected EXACTLY 8 slots, got {slots:?}");
    let expected = [
        ("researcher", "builtin:researcher", Value::Null),
        (
            "engineering-manager",
            "builtin:engineering-manager",
            Value::Null,
        ),
        ("backlog", "builtin:backlog", json!("researcher")),
        ("research", "builtin:research", json!("researcher")),
        ("formalizer", "builtin:formalizer", json!("researcher")),
        ("executor", "builtin:executor", json!("engineering-manager")),
        (
            "perf-demon",
            "builtin:perf-demon",
            json!("engineering-manager"),
        ),
        ("lander", "builtin:lander", json!("engineering-manager")),
    ];
    let mut seen_slot_ids = BTreeSet::new();
    for (sid, agent_id, parent) in expected {
        let slot = slots
            .iter()
            .find(|s| s["slotId"] == json!(sid))
            .unwrap_or_else(|| panic!("missing builtin slot {sid} in {slots:?}"));
        seen_slot_ids.insert(sid.to_string());
        assert_eq!(slot["agentId"], json!(agent_id), "slot {sid} agentId");
        assert_eq!(slot["parentSlot"], parent, "slot {sid} parentSlot");
        assert!(
            slot["maxSwarm"].as_u64().unwrap_or(0) >= 1,
            "slot {sid} maxSwarm must be non-null >= 1: {slot}"
        );
        assert!(
            slot["agentName"]
                .as_str()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false),
            "slot {sid} role-backed agentName non-empty: {slot}"
        );
    }
    assert_eq!(seen_slot_ids.len(), 8);
    let lander = slots
        .iter()
        .find(|s| s["slotId"] == json!("lander"))
        .unwrap();
    assert_eq!(lander["maxSwarm"], json!(1), "lander.maxSwarm must be 1");

    let edges = team["edges"].as_array().expect("edges array");
    let required_edges = [
        json!({"fromSlot": "engineering-manager", "toSlot": "researcher", "kind": "chat"}),
        json!({"fromSlot": "researcher", "toSlot": "engineering-manager", "kind": "reviewPr"}),
        json!({"fromSlot": "lander", "toSlot": "main", "kind": "land"}),
    ];
    for req in required_edges {
        assert!(
            edges.iter().any(|e| e["fromSlot"] == req["fromSlot"]
                && e["toSlot"] == req["toSlot"]
                && e["kind"] == req["kind"]),
            "missing required edge {req} in {edges:?}"
        );
    }

    cleanup_dir(&base);
}

// ===========================================================================
// M2-02: create id rules + optimistic concurrency (baseRevision) + immutability
// ===========================================================================

#[test]
fn m2_02_team_create_ids_and_base_revision_optimistic_lock() {
    let base = unique_base("m2-02");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let count_before = teams_list(&data).len();

    // Omitted id → fresh non-builtin id, revision 1, builtin false.
    let created = save_team_ok(&data, valid_team_payload("M2 Org Custom Alpha"));
    let cid = created["id"].as_str().expect("created id").to_string();
    assert!(
        !cid.is_empty() && !cid.starts_with("builtin:"),
        "fresh custom id not builtin: {cid}"
    );
    assert_eq!(created["revision"], json!(1));
    assert_eq!(created["builtin"], json!(false));

    // Explicit builtin: id on create → Err and no new team persisted.
    let mut fake_builtin = valid_team_payload("Fake Builtin Team");
    fake_builtin["id"] = json!("builtin:m2-02-not-allowed");
    call_err(&data, "/teams/save", fake_builtin);
    let after_fake = teams_list(&data);
    assert_eq!(
        after_fake.len(),
        count_before + 1,
        "failed builtin create must not persist a team"
    );
    assert!(!after_fake
        .iter()
        .any(|t| t["id"] == json!("builtin:m2-02-not-allowed")));

    // Explicit valid custom id honored.
    let mut explicit = valid_team_payload("Explicit Custom Id Team");
    explicit["id"] = json!("org-team-custom-1");
    let exp_team = save_team_ok(&data, explicit);
    assert_eq!(exp_team["id"], json!("org-team-custom-1"));
    assert_eq!(exp_team["revision"], json!(1));
    assert_eq!(exp_team["builtin"], json!(false));

    // Update with matching baseRevision 1 → revision 2.
    let mut upd1 = valid_team_payload("M2 Org Custom Alpha Updated");
    upd1["id"] = json!(cid);
    upd1["baseRevision"] = json!(1);
    upd1["approverTitle"] = json!("Approver V2 M202");
    upd1["slots"][1]["responsibility"] = json!("EXEC_A_REV2_RESP");
    let rev2 = save_team_ok(&data, upd1);
    assert_eq!(rev2["revision"], json!(2));
    assert_eq!(rev2["name"], json!("M2 Org Custom Alpha Updated"));
    assert_eq!(rev2["approverTitle"], json!("Approver V2 M202"));
    let detail2 = team_detail(&data, &cid);
    assert_eq!(detail2["revision"], json!(2));
    assert_eq!(detail2["approverTitle"], json!("Approver V2 M202"));
    assert_eq!(
        detail2["slots"][1]["responsibility"],
        json!("EXEC_A_REV2_RESP")
    );

    // Prior revision immutable in store.
    let stored_rev1 = forge
        .storage
        .get_team_revision(&cid, 1)
        .unwrap()
        .expect("revision 1 must remain in store");
    assert_eq!(stored_rev1.revision, 1);
    assert_eq!(stored_rev1.identity.name, "M2 Org Custom Alpha");
    assert_eq!(
        stored_rev1.approver_title.as_deref(),
        Some("Baseline Approver")
    );

    // Stale baseRevision (1 when current is 2) → Err, revision unchanged.
    let mut stale = valid_team_payload("Stale Update Attempt");
    stale["id"] = json!(cid);
    stale["baseRevision"] = json!(1);
    call_err(&data, "/teams/save", stale);
    assert_eq!(team_detail(&data, &cid)["revision"], json!(2));

    // Omitted baseRevision on existing id → Err, revision unchanged.
    let mut omitted = valid_team_payload("Omitted Base Rev Attempt");
    omitted["id"] = json!(cid);
    call_err(&data, "/teams/save", omitted);
    assert_eq!(team_detail(&data, &cid)["revision"], json!(2));

    // Null baseRevision on existing id → Err, revision unchanged.
    let mut null_base = valid_team_payload("Null Base Rev Attempt");
    null_base["id"] = json!(cid);
    null_base["baseRevision"] = Value::Null;
    call_err(&data, "/teams/save", null_base);
    assert_eq!(team_detail(&data, &cid)["revision"], json!(2));

    cleanup_dir(&base);
}

// ===========================================================================
// M2-03: validation rules individually rejected + positive controls
// ===========================================================================

#[test]
fn m2_03_team_save_validation_rules_and_positive_controls() {
    let base = unique_base("m2-03");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();

    // Baseline valid create MUST pass.
    let baseline_team = save_team_ok(&data, valid_team_payload("M2-03 Valid Baseline"));
    assert_eq!(baseline_team["revision"], json!(1));
    assert_eq!(baseline_team["builtin"], json!(false));

    // Archived custom agent for archived agentId rule.
    let arch_role = save_role_ok(
        &data,
        json!({"name": "M2-03 Archived Role", "instructions": "to be archived"}),
    );
    let arch_agent_id = arch_role["id"].as_str().unwrap().to_string();
    let arch_res = call_ok(&data, "/agents/archive", json!({"id": arch_agent_id}));
    assert_eq!(arch_res["ok"], json!(true));

    let mut cases: Vec<(&str, Value)> = Vec::new();

    let mut c = valid_team_payload("bad whitespace name");
    c["name"] = json!("   ");
    cases.push(("whitespace name", c));

    let mut c = valid_team_payload("bad empty name");
    c["name"] = json!("");
    cases.push(("empty name", c));

    let mut c = valid_team_payload("bad empty slots");
    c["slots"] = json!([]);
    cases.push(("empty slots", c));

    let mut c = valid_team_payload("bad duplicate slotId");
    c["slots"][2]["slotId"] = json!("exec-a");
    cases.push(("duplicate slotId", c));

    let mut c = valid_team_payload("bad maxSwarm 0");
    c["slots"][1]["maxSwarm"] = json!(0);
    cases.push(("maxSwarm 0", c));

    let mut c = valid_team_payload("bad maxActiveAgents 0");
    c["maxActiveAgents"] = json!(0);
    cases.push(("maxActiveAgents 0", c));

    let mut c = valid_team_payload("bad unknown agentId");
    c["slots"][1]["agentId"] = json!("agent-does-not-exist-m203");
    cases.push(("unknown agentId", c));

    let mut c = valid_team_payload("bad archived agentId");
    c["slots"][1]["agentId"] = json!(arch_agent_id);
    cases.push(("archived agentId", c));

    let mut c = valid_team_payload("bad self parentSlot");
    c["slots"][1]["parentSlot"] = json!("exec-a");
    cases.push(("parentSlot self", c));

    let mut c = valid_team_payload("bad unknown parentSlot");
    c["slots"][1]["parentSlot"] = json!("ghost-slot-m203");
    cases.push(("parentSlot unknown slot", c));

    let mut c = valid_team_payload("bad parent cycle");
    c["slots"][0]["parentSlot"] = json!("exec-a");
    c["slots"][1]["parentSlot"] = json!("lead");
    cases.push(("parentSlot cycle A->B->A", c));

    let mut c = valid_team_payload("bad edge fromSlot unknown");
    c["edges"] = json!([{"fromSlot": "ghost-from-m203", "toSlot": "lead", "kind": "chat"}]);
    cases.push(("edge fromSlot unknown", c));

    let mut c = valid_team_payload("bad non-land edge toSlot unknown");
    c["edges"] = json!([{"fromSlot": "lead", "toSlot": "ghost-to-m203", "kind": "chat"}]);
    cases.push(("non-land edge toSlot unknown", c));

    let mut c = valid_team_payload("bad non-land edge self loop");
    c["edges"] = json!([{"fromSlot": "lead", "toSlot": "lead", "kind": "report"}]);
    cases.push(("non-land edge toSlot == fromSlot", c));

    let mut c = valid_team_payload("bad land to non-main");
    // `exec-a` IS an existing slot, so rejection cannot be blamed on unknown toSlot.
    c["edges"] = json!([{"fromSlot": "exec-b", "toSlot": "exec-a", "kind": "land"}]);
    cases.push(("land edge toSlot != main", c));

    let mut c = valid_team_payload("bad coordination");
    c["coordination"] = json!("bogus_coord");
    cases.push(("coordination bogus_coord", c));

    let initial_count = teams_list(&data).len();
    for (idx, (label, mut payload)) in cases.into_iter().enumerate() {
        // Fresh custom explicit id + NO baseRevision guarantees create semantics.
        let probe_id = format!("org-m203-invalid-{idx}");
        payload["id"] = json!(probe_id);
        assert!(payload.get("baseRevision").is_none());
        let res = crate::dispatch("/teams/save", payload, data.clone());
        assert!(
            res.is_err(),
            "invalid case '{label}' must return Err, got Ok({res:?})"
        );
        let after = teams_list(&data);
        assert_eq!(
            after.len(),
            initial_count,
            "invalid case '{label}' persisted a team in /teams/list"
        );
        assert!(
            !after.iter().any(|t| t["id"] == json!(probe_id)),
            "invalid case '{label}' persisted team {probe_id}"
        );
    }

    // Positive controls: land to "main" succeeds; lead_worker and adaptive succeed.
    let mut land_ok = valid_team_payload("M2-03 Valid Land To Main");
    land_ok["edges"] = json!([
        {"fromSlot": "exec-b", "toSlot": "main", "kind": "land"}
    ]);
    let land_team = save_team_ok(&data, land_ok);
    assert_eq!(land_team["revision"], json!(1));
    let land_edges = team_detail(&data, land_team["id"].as_str().unwrap())["edges"].clone();
    assert!(land_edges
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == json!("land") && e["toSlot"] == json!("main")));

    for coord in ["lead_worker", "adaptive"] {
        let mut ok_p = valid_team_payload(&format!("Valid Coord {coord}"));
        ok_p["coordination"] = json!(coord);
        let t = save_team_ok(&data, ok_p);
        assert_eq!(
            t["coordination"],
            json!(coord),
            "valid coordination {coord} round-trips"
        );
    }

    cleanup_dir(&base);
}

// ===========================================================================
// M2-04: same agentId in distinct slotIds vs legacy create_inline semantics
// ===========================================================================

#[test]
fn m2_04_same_agent_distinct_slots_and_legacy_inline_duplicate_rejected() {
    let base = unique_base("m2-04");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let payload = json!({
        "name": "Two Slots Same Executor Role",
        "coordination": "lead_worker",
        "slots": [
            {"slotId": "lead-a", "agentId": "builtin:engineering-manager", "parentSlot": null, "responsibility": "Lead A"},
            {"slotId": "lead-b", "agentId": "builtin:researcher", "parentSlot": null, "responsibility": "Lead B"},
            {"slotId": "exec-a", "agentId": "builtin:executor", "parentSlot": "lead-a", "responsibility": "RESP_EXEC_A_UNIQUE", "maxSwarm": 1},
            {"slotId": "exec-b", "agentId": "builtin:executor", "parentSlot": "lead-b", "responsibility": "RESP_EXEC_B_UNIQUE", "maxSwarm": 2}
        ],
        "edges": [
            {"fromSlot": "exec-a", "toSlot": "lead-a", "kind": "report"},
            {"fromSlot": "exec-b", "toSlot": "lead-b", "kind": "report"}
        ]
    });
    let created = save_team_ok(&data, payload.clone());
    let tid = created["id"].as_str().unwrap().to_string();
    let detail = team_detail(&data, &tid);
    let slots = detail["slots"].as_array().unwrap();
    assert_eq!(slots.len(), 4);
    for (sid, parent, resp) in [
        ("exec-a", "lead-a", "RESP_EXEC_A_UNIQUE"),
        ("exec-b", "lead-b", "RESP_EXEC_B_UNIQUE"),
    ] {
        let s = slots
            .iter()
            .find(|s| s["slotId"] == json!(sid))
            .unwrap_or_else(|| panic!("missing slot {sid}: {slots:?}"));
        assert_eq!(s["agentId"], json!("builtin:executor"));
        assert_eq!(s["parentSlot"], json!(parent));
        assert_eq!(s["responsibility"], json!(resp));
    }

    // Duplicate slotId in create → Err (and also duplicate slotId on update → Err without rev bump).
    let mut dup_create = payload.clone();
    dup_create["name"] = json!("Dup Slot Create");
    dup_create["slots"][3]["slotId"] = json!("exec-a");
    call_err(&data, "/teams/save", dup_create);

    let mut dup_update = payload.clone();
    dup_update["id"] = json!(tid);
    dup_update["baseRevision"] = json!(1);
    dup_update["slots"][3]["slotId"] = json!("exec-a");
    call_err(&data, "/teams/save", dup_update);
    assert_eq!(team_detail(&data, &tid)["revision"], json!(1));

    // Backward compat: legacy create_inline with two members WITHOUT slot_id and SAME agent_id → Err.
    let legacy_member = |agent: &str, resp: &str| forge_domain::TeamMemberDefinition {
        agent_id: forge_domain::AgentId::from(agent),
        revision: None,
        responsibility: Some(resp.to_string()),
        required: true,
        slot_id: None,
        parent_slot: None,
        max_swarm: None,
        overrides: None,
    };
    let ts = TeamService::new(forge.storage.clone());
    let dup_inline = ts.create_inline(
        "org-m204-inline-dup",
        "Legacy Inline Dup",
        Some("two members same agent without slot_id"),
        vec![
            legacy_member("builtin:executor", "legacy r1"),
            legacy_member("builtin:executor", "legacy r2"),
        ],
        None,
    );
    assert!(
        dup_inline.is_err(),
        "legacy create_inline with duplicate agent_id and no slot_id must still fail"
    );
    assert!(
        forge
            .storage
            .get_team_definition("org-m204-inline-dup")
            .unwrap()
            .is_none(),
        "rejected create_inline must not persist definition"
    );

    // Positive control: create_inline with distinct agents and no slot_id succeeds.
    let ok_inline = ts.create_inline(
        "org-m204-inline-distinct",
        "Legacy Inline Distinct",
        None,
        vec![
            legacy_member("builtin:executor", "legacy exec"),
            legacy_member("builtin:lander", "legacy land"),
        ],
        None,
    );
    assert!(
        ok_inline.is_ok(),
        "legacy create_inline with distinct agents must succeed: {ok_inline:?}"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-05: duplicate deep-copies and editing duplicate leaves original untouched
// ===========================================================================

#[test]
fn m2_05_duplicate_team_deep_copy_and_edit_isolation() {
    let base = unique_base("m2-05");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();

    let mut src_payload = valid_team_payload("M2 Source Org Template");
    src_payload["approverTitle"] = json!("Src Approver M205");
    src_payload["maxActiveAgents"] = json!(7);
    src_payload["coordination"] = json!("adaptive");
    src_payload["slots"][1]["maxSwarm"] = json!(3);
    src_payload["slots"][1]["overrides"] = json!({
        "model": {"provider": "prov-ov", "id": "mod-ov"},
        "thinkingLevel": "medium",
        "tools": ["read_file"]
    });
    src_payload["edges"] = json!([
        {"fromSlot": "exec-a", "toSlot": "main", "kind": "land"},
        {"fromSlot": "exec-a", "toSlot": "lead", "kind": "reviewPr"}
    ]);
    let src = save_team_ok(&data, src_payload);
    let src_id = src["id"].as_str().unwrap().to_string();
    let src_before = team_detail(&data, &src_id);

    let dup_res = call_ok(
        &data,
        "/teams/duplicate",
        json!({"id": src_id, "name": "M2 Duplicated Team"}),
    );
    let dup = &dup_res["team"];
    assert!(dup.is_object(), "duplicate returns team: {dup_res}");
    let dup_id = dup["id"].as_str().unwrap().to_string();
    assert!(
        !dup_id.starts_with("builtin:") && dup_id != src_id,
        "duplicate id fresh non-builtin: {dup_id}"
    );
    assert_eq!(dup["builtin"], json!(false));
    assert_eq!(dup["revision"], json!(1));
    assert_eq!(dup["name"], json!("M2 Duplicated Team"));
    assert_eq!(dup["approverTitle"], src_before["approverTitle"]);
    assert_eq!(dup["maxActiveAgents"], src_before["maxActiveAgents"]);
    assert_eq!(dup["maxActiveAgents"], json!(7));
    assert_eq!(dup["coordination"], json!("adaptive"));
    let src_edges = src_before["edges"].as_array().unwrap();
    let dup_edges = dup["edges"].as_array().unwrap();
    assert_eq!(
        src_edges.len(),
        dup_edges.len(),
        "duplicate deep-copies edges length"
    );
    for se in src_edges {
        assert!(
            dup_edges.iter().any(|de| de["fromSlot"] == se["fromSlot"]
                && de["toSlot"] == se["toSlot"]
                && de["kind"] == se["kind"]),
            "duplicate missing edge {se}"
        );
    }
    let src_slots = src_before["slots"].as_array().unwrap();
    let dup_slots = dup["slots"].as_array().unwrap();
    assert_eq!(src_slots.len(), dup_slots.len());
    for ss in src_slots {
        let ds = dup_slots
            .iter()
            .find(|s| s["slotId"] == ss["slotId"])
            .unwrap_or_else(|| panic!("duplicate missing slot {}: {dup_slots:?}", ss["slotId"]));
        assert_eq!(ds, ss, "duplicate must deep-copy slot definition");
    }

    // Omitted name also succeeds.
    let dup_noname = call_ok(&data, "/teams/duplicate", json!({"id": src_id}));
    assert!(dup_noname["team"]["name"]
        .as_str()
        .map(|s| !s.is_empty())
        .unwrap_or(false));

    // Edit duplicate → does not alter original template detail.
    let mut edit_dup = valid_team_payload("Edited Duplicate Name M205");
    edit_dup["id"] = json!(dup_id);
    edit_dup["baseRevision"] = json!(1);
    edit_dup["maxActiveAgents"] = json!(2);
    edit_dup["approverTitle"] = json!("Dup Approver Changed");
    edit_dup["slots"][1]["responsibility"] = json!("DUP_ONLY_RESPONSIBILITY_CHANGED");
    let edited = save_team_ok(&data, edit_dup);
    assert_eq!(edited["revision"], json!(2));
    let edited_exec_a = edited["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slotId"] == json!("exec-a"))
        .unwrap();
    assert_eq!(
        edited_exec_a["responsibility"],
        json!("DUP_ONLY_RESPONSIBILITY_CHANGED")
    );

    let src_after = team_detail(&data, &src_id);
    assert_eq!(
        src_after, src_before,
        "editing duplicate must NOT mutate original template detail"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-06: archive rules — builtin protected, custom archived & hidden from list
// ===========================================================================

#[test]
fn m2_06_archive_builtin_protected_and_custom_hidden_from_list() {
    let base = unique_base("m2-06");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();

    assert!(
        teams_list(&data)
            .iter()
            .any(|t| t["id"] == json!("builtin:engineering-org")),
        "builtin org seeded in list"
    );
    call_err(
        &data,
        "/teams/archive",
        json!({"id": "builtin:engineering-org"}),
    );
    assert!(
        teams_list(&data)
            .iter()
            .any(|t| t["id"] == json!("builtin:engineering-org")),
        "builtin still listed after failed archive"
    );
    assert_eq!(
        team_detail(&data, "builtin:engineering-org")["archived"],
        json!(false)
    );

    let custom = save_team_ok(&data, valid_team_payload("M2 Archivable Custom Team"));
    let cid = custom["id"].as_str().unwrap().to_string();
    assert!(teams_list(&data).iter().any(|t| t["id"] == json!(cid)));

    let arch = call_ok(&data, "/teams/archive", json!({"id": cid}));
    assert_eq!(arch["ok"], json!(true), "archive returns ok:true: {arch}");
    assert!(
        !teams_list(&data).iter().any(|t| t["id"] == json!(cid)),
        "archived custom omitted from default /teams/list"
    );
    assert_eq!(team_detail(&data, &cid)["archived"], json!(true));

    // Optional includeArchived=true surfaces archived teams without changing default filter.
    let incl = teams_list_params(&data, json!({"includeArchived": true}));
    assert!(
        incl.iter().any(|t| t["id"] == json!(cid)),
        "includeArchived:true includes archived custom team"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-07: policy.org snapshot pins team revision AND role agentRevision
// ===========================================================================

fn assert_org_snapshot_shape(org: &Value, team_id: &str, team_rev: u64) {
    assert!(org.is_object(), "policy.org must be snapshot object: {org}");
    assert_eq!(org["teamId"], json!(team_id), "policy.org.teamId");
    assert_eq!(
        org["teamRevision"],
        json!(team_rev),
        "policy.org.teamRevision"
    );
    assert!(
        org["approverTitle"].is_string() || org["approverTitle"].is_null(),
        "org approverTitle key: {org}"
    );
    assert!(
        org["maxActiveAgents"].is_number(),
        "org maxActiveAgents number: {org}"
    );
    assert!(org["edges"].is_array(), "org edges array: {org}");
    let slots = org["slots"]
        .as_array()
        .unwrap_or_else(|| panic!("org slots array: {org}"));
    assert!(!slots.is_empty(), "org slots non-empty: {org}");
    for s in slots {
        for key in ["slotId", "agentId", "agentRevision", "maxSwarm"] {
            assert!(s.get(key).is_some(), "org slot missing key {key}: {s}");
        }
        assert!(
            s["agentRevision"].as_u64().unwrap_or(0) >= 1,
            "org slot agentRevision pinned number: {s}"
        );
        assert!(
            s.get("parentSlot").is_some(),
            "org slot parentSlot key: {s}"
        );
        assert!(
            s.get("responsibility").is_some(),
            "org slot responsibility key: {s}"
        );
    }
}

#[test]
fn m2_07_org_snapshot_pins_team_and_agent_revisions_across_updates() {
    let _serial = crate::mission::runner_e2e_tests::E2E_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let base = unique_base("m2-07");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    write_ui_settings(&data);
    let forge = crate::forge_for(&data).unwrap();

    let role_v1 = save_role_ok(
        &data,
        json!({"name": "M2-07 Snapshot Role", "instructions": "SNAPSHOT_ROLE_V1_M207", "roleWrite": "taskScope"}),
    );
    let role_id = role_v1["id"].as_str().unwrap().to_string();
    let role_rev1 = role_v1["revision"].as_u64().unwrap();
    assert_eq!(role_rev1, 1);

    let team_payload = json!({
        "name": "M2-07 Snapshot Team",
        "approverTitle": "Snap Approver V1",
        "maxActiveAgents": 3,
        "slots": [
            {"slotId": "slot-snap", "agentId": role_id, "parentSlot": null, "responsibility": "SNAP_RESP_V1_M207", "maxSwarm": 2}
        ],
        "edges": []
    });
    let t1 = save_team_ok(&data, team_payload.clone());
    let team_id = t1["id"].as_str().unwrap().to_string();
    assert_eq!(t1["revision"], json!(1));

    let proj = open_project(&forge, &base.join("ws"));
    let pid = proj.id.as_str();

    // Mission A via /mission/create bridge.
    let res_a = call_ok(
        &data,
        "/mission/create",
        json!({
            "projectId": pid,
            "objective": "M2-07 snapshot mission A",
            "pipeline": "quick",
            "policy": {"teamTemplateId": team_id, "confirmMode": "auto"}
        }),
    );
    let mid_a = res_a["mission"]["id"]
        .as_str()
        .or_else(|| res_a["id"].as_str())
        .expect("/mission/create returns mission.id")
        .to_string();
    let svc = MissionService::new(&forge);
    let st_a = svc.state(&mid_a).unwrap();
    assert_org_snapshot_shape(&st_a.policy["org"], &team_id, 1);
    assert_eq!(
        st_a.policy["org"]["approverTitle"],
        json!("Snap Approver V1")
    );
    assert_eq!(st_a.policy["org"]["maxActiveAgents"], json!(3));
    let slot_a = st_a.policy["org"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slotId"] == json!("slot-snap"))
        .unwrap()
        .clone();
    assert_eq!(slot_a["agentRevision"], json!(role_rev1));
    assert_eq!(slot_a["responsibility"], json!("SNAP_RESP_V1_M207"));
    assert_eq!(slot_a["maxSwarm"], json!(2));

    // Update team to rev 2 and role to rev 2.
    let mut team_upd = team_payload.clone();
    team_upd["id"] = json!(team_id);
    team_upd["baseRevision"] = json!(1);
    team_upd["approverTitle"] = json!("Snap Approver V2");
    team_upd["maxActiveAgents"] = json!(5);
    team_upd["slots"][0]["responsibility"] = json!("SNAP_RESP_V2_M207");
    team_upd["slots"][0]["maxSwarm"] = json!(4);
    let t2 = save_team_ok(&data, team_upd);
    assert_eq!(t2["revision"], json!(2));

    let role_v2 = update_role_ok(
        &data,
        &role_v1,
        role_rev1,
        json!({"instructions": "SNAPSHOT_ROLE_V2_M207"}),
    );
    let role_rev2 = role_v2["revision"].as_u64().unwrap();
    assert_ne!(role_rev2, role_rev1, "role update must bump revision");

    // Mission B via /mission/create after updates.
    let res_b = call_ok(
        &data,
        "/mission/create",
        json!({
            "projectId": pid,
            "objective": "M2-07 snapshot mission B",
            "pipeline": "quick",
            "policy": {"teamTemplateId": team_id, "confirmMode": "auto"}
        }),
    );
    let mid_b = res_b["mission"]["id"]
        .as_str()
        .or_else(|| res_b["id"].as_str())
        .expect("/mission/create returns mission B id")
        .to_string();
    let st_b = svc.state(&mid_b).unwrap();
    assert_org_snapshot_shape(&st_b.policy["org"], &team_id, 2);
    assert_eq!(
        st_b.policy["org"]["approverTitle"],
        json!("Snap Approver V2")
    );
    assert_eq!(st_b.policy["org"]["maxActiveAgents"], json!(5));
    let slot_b = st_b.policy["org"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slotId"] == json!("slot-snap"))
        .unwrap()
        .clone();
    assert_eq!(slot_b["agentRevision"], json!(role_rev2));
    assert_eq!(slot_b["responsibility"], json!("SNAP_RESP_V2_M207"));
    assert_eq!(slot_b["maxSwarm"], json!(4));

    // Fresh state read for Mission A: snapshot remains pinned to old revisions.
    let st_a_fresh = MissionService::new(&forge).state(&mid_a).unwrap();
    assert_eq!(st_a_fresh.policy["org"]["teamRevision"], json!(1));
    assert_eq!(
        st_a_fresh.policy["org"]["approverTitle"],
        json!("Snap Approver V1")
    );
    let slot_a_after = st_a_fresh.policy["org"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slotId"] == json!("slot-snap"))
        .unwrap();
    assert_eq!(
        slot_a_after["agentRevision"],
        json!(role_rev1),
        "Mission A must keep pinned old agentRevision"
    );
    assert_eq!(slot_a_after["responsibility"], json!("SNAP_RESP_V1_M207"));
    assert_eq!(slot_a_after["maxSwarm"], json!(2));

    // Also verify MissionService::create with teamTemplateId attaches policy.org snapshot.
    let (mid_c, st_c) = draft_mission_with_cards(
        &forge,
        &base.join("ws-svc-create"),
        json!({"teamTemplateId": team_id, "confirmMode": "auto"}),
        vec![],
    );
    assert!(!mid_c.is_empty());
    assert_org_snapshot_shape(&st_c.policy["org"], &team_id, 2);
    assert_eq!(
        st_c.policy["org"]["teamRevision"],
        json!(2),
        "svc.create pins current teamRevision"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-08: slot overrides precedence (model/thinking/tools) + responsibility
// ===========================================================================

#[test]
fn m2_08_slot_overrides_model_thinking_tools_and_responsibility() {
    let base = unique_base("m2-08");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let role = save_role_ok(
        &data,
        json!({
            "name": "M2-08 Slot Role",
            "instructions": "ROLE_INSTR_MARK_M208",
            "model": {"provider": "prov-role", "id": "mod-role"},
            "thinkingLevel": "low",
            "roleWrite": "taskScope",
            "outputKind": "patch",
            "tools": ["read_file"]
        }),
    );
    let role_id = role["id"].as_str().unwrap().to_string();

    let team_p = json!({
        "name": "M2-08 Overrides Team",
        "slots": [
            {
                "slotId": "s-ov",
                "agentId": role_id,
                "parentSlot": null,
                "responsibility": "SLOT_RESP_MARK_M208",
                "overrides": {
                    "model": {"provider": "prov-slot", "id": "mod-slot"},
                    "thinkingLevel": "high",
                    "tools": ["read_file", "list_files"]
                }
            },
            {
                "slotId": "s-plain",
                "agentId": role_id,
                "parentSlot": null,
                "responsibility": "PLAIN_SLOT_RESP_M208"
            }
        ],
        "edges": []
    });
    let team = save_team_ok(&data, team_p);
    let tid = team["id"].as_str().unwrap().to_string();

    let (_mid, st) = draft_mission_with_cards(
        &forge,
        &base.join("ws"),
        json!({"teamTemplateId": tid, "confirmMode": "auto", "agent": "auto"}),
        vec![
            worker_card("PT_OV", Some("s-ov"), None),
            worker_card("PT_PLAIN", Some("s-plain"), None),
        ],
    );
    assert!(
        st.policy["org"]["slots"].is_array(),
        "precondition: org slots snapshot attached: {}",
        st.policy
    );
    assert_eq!(task_of(&st, "PT_OV").card.slot_id.as_deref(), Some("s-ov"));
    assert_eq!(
        task_of(&st, "PT_OV").card.agent_id,
        None,
        "card agentId omitted to prove slot agentId resolution"
    );

    // Slot with overrides + card.agent_id None → slot agentId role used.
    let prof_ov =
        crate::mission::runner::resolve_role_execution(&forge, &st, Some(task_of(&st, "PT_OV")));
    let extra_ov = prof_ov
        .extra_instructions
        .as_deref()
        .expect("extra_instructions populated from slot role");
    assert!(
        extra_ov.contains("ROLE_INSTR_MARK_M208"),
        "role instructions present: {extra_ov}"
    );
    assert!(
        extra_ov.contains("SLOT_RESP_MARK_M208"),
        "slot responsibility present in extra_instructions: {extra_ov}"
    );
    let m_ov = prof_ov.model.as_ref().expect("slot override model set");
    assert_eq!(
        m_ov.provider, "prov-slot",
        "slot model.provider overrides role model"
    );
    assert_eq!(m_ov.id, "mod-slot", "slot model.id overrides role model");
    assert_eq!(
        prof_ov.thinking_level, "high",
        "slot thinkingLevel overrides role thinking_level"
    );
    let tools_ov = prof_ov
        .tools_override
        .as_ref()
        .expect("slot overrides.tools yields tools_override");
    assert!(
        tools_ov.iter().any(|t| t == "read_file"),
        "tools_override has read_file: {tools_ov:?}"
    );
    assert!(
        tools_ov.iter().any(|t| t == "list_files"),
        "slot overrides.tools overrides role tools list (list_files added): {tools_ov:?}"
    );
    for w in ["write_file", "edit_file"] {
        assert!(
            !tools_ov.iter().any(|t| t == w),
            "unlisted write tool {w} absent: {tools_ov:?}"
        );
    }

    // Positive control: slot without overrides → role's own model/thinking used + responsibility appended.
    let prof_plain =
        crate::mission::runner::resolve_role_execution(&forge, &st, Some(task_of(&st, "PT_PLAIN")));
    let extra_plain = prof_plain
        .extra_instructions
        .as_deref()
        .expect("plain slot extra_instructions");
    assert!(extra_plain.contains("ROLE_INSTR_MARK_M208"));
    assert!(extra_plain.contains("PLAIN_SLOT_RESP_M208"));
    let m_plain = prof_plain.model.as_ref().expect("role model fallback");
    assert_eq!(
        m_plain.provider, "prov-role",
        "no slot model override → role model"
    );
    assert_eq!(m_plain.id, "mod-role");
    assert_eq!(
        prof_plain.thinking_level, "low",
        "no slot thinking override → role thinkingLevel"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-09: readOnly role never escalated by slot tools overrides
// ===========================================================================

#[test]
fn m2_09_readonly_role_cannot_be_escalated_by_slot_tool_overrides() {
    let base = unique_base("m2-09");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let ro_role = save_role_ok(
        &data,
        json!({
            "name": "M2-09 ReadOnly Role",
            "instructions": "M209_READ_ONLY_ROLE_INSTR",
            "roleWrite": "readOnly",
            "outputKind": "report",
            "tools": null
        }),
    );
    let ts_role = save_role_ok(
        &data,
        json!({
            "name": "M2-09 TaskScope Role",
            "instructions": "M209_TASK_SCOPE_ROLE_INSTR",
            "roleWrite": "taskScope",
            "outputKind": "patch",
            "tools": null
        }),
    );

    let team = save_team_ok(
        &data,
        json!({
            "name": "M2-09 RO Team",
            "slots": [
                {
                    "slotId": "s-ro",
                    "agentId": ro_role["id"],
                    "responsibility": "RO_SLOT_RESP_M209",
                    "overrides": {"tools": ["read_file", "write_file", "edit_file", "run_command"]}
                },
                {
                    "slotId": "s-ts",
                    "agentId": ts_role["id"],
                    "responsibility": "TS_SLOT_RESP_M209",
                    "overrides": {"tools": ["read_file", "list_files"]}
                }
            ]
        }),
    );
    let tid = team["id"].as_str().unwrap().to_string();
    let (_m, st) = draft_mission_with_cards(
        &forge,
        &base.join("ws"),
        json!({"teamTemplateId": tid}),
        vec![
            worker_card("RO1", Some("s-ro"), None),
            worker_card("TS1", Some("s-ts"), None),
        ],
    );
    assert!(
        st.policy["org"]["slots"].is_array(),
        "precondition: org snapshot attached"
    );

    let prof_ro =
        crate::mission::runner::resolve_role_execution(&forge, &st, Some(task_of(&st, "RO1")));
    assert_eq!(
        prof_ro.approval_policy, "readonly",
        "readOnly role forced readonly despite slot write tools: {prof_ro:?}"
    );
    let tools_ro = prof_ro
        .tools_override
        .as_ref()
        .expect("readonly tools_override Some");
    for bad in ["write_file", "edit_file", "run_command"] {
        assert!(
            !tools_ro.iter().any(|t| t == bad),
            "readonly slot must NOT contain {bad}: {tools_ro:?}"
        );
    }
    assert!(
        tools_ro.iter().any(|t| t == "read_file"),
        "readonly tools keep read_file: {tools_ro:?}"
    );
    assert!(
        prof_ro
            .extra_instructions
            .as_deref()
            .unwrap_or("")
            .contains("M209_READ_ONLY_ROLE_INSTR"),
        "precondition: resolved slot's readOnly role"
    );

    // Positive control: non-readOnly role with read-only slot tool override is NOT forced readonly.
    let prof_ts =
        crate::mission::runner::resolve_role_execution(&forge, &st, Some(task_of(&st, "TS1")));
    assert_ne!(
        prof_ts.approval_policy, "readonly",
        "taskScope role must not be forced readonly"
    );
    assert!(prof_ts
        .extra_instructions
        .as_deref()
        .unwrap_or("")
        .contains("M209_TASK_SCOPE_ROLE_INSTR"));
    let tools_ts = prof_ts.tools_override.as_ref().expect("ts tools_override");
    assert!(tools_ts.iter().any(|t| t == "list_files"));
    assert!(!tools_ts.iter().any(|t| t == "write_file"));

    cleanup_dir(&base);
}

// ===========================================================================
// M2-10: pinned agentRevision used by resolve_role_execution on old mission
// ===========================================================================

#[test]
fn m2_10_resolve_role_execution_uses_pinned_agent_revision() {
    let base = unique_base("m2-10");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let role_v1 = save_role_ok(
        &data,
        json!({
            "name": "M2-10 Pinned Role",
            "instructions": "PINNED_V1_INSTR_MARK_M210",
            "roleWrite": "taskScope",
            "outputKind": "patch"
        }),
    );
    let role_id = role_v1["id"].as_str().unwrap().to_string();
    let rev1 = role_v1["revision"].as_u64().unwrap();

    let team = save_team_ok(
        &data,
        json!({
            "name": "M2-10 Pin Team",
            "slots": [{"slotId": "s-pin", "agentId": role_id, "responsibility": "PIN_SLOT_RESP"}]
        }),
    );
    let tid = team["id"].as_str().unwrap().to_string();

    let (_ma, st_a) = draft_mission_with_cards(
        &forge,
        &base.join("ws-pin"),
        json!({"teamTemplateId": tid}),
        vec![worker_card("PA1", Some("s-pin"), None)],
    );
    let org_a_slots = st_a.policy["org"]["slots"]
        .as_array()
        .expect("Mission A org snapshot slots");
    let snap_a = org_a_slots
        .iter()
        .find(|s| s["slotId"] == json!("s-pin"))
        .expect("slot s-pin in A snapshot");
    assert_eq!(
        snap_a["agentRevision"],
        json!(rev1),
        "Mission A pins role rev1"
    );

    // Update role to revision 2 with V2 instructions.
    let role_v2 = update_role_ok(
        &data,
        &role_v1,
        rev1,
        json!({"instructions": "PINNED_V2_INSTR_MARK_M210"}),
    );
    let rev2 = role_v2["revision"].as_u64().unwrap();
    assert_ne!(rev2, rev1);

    // Sanity check public revision lookup used by implementation.
    let loaded_v1 = forge.agents().revision(&role_id, rev1).unwrap();
    assert!(loaded_v1.instructions.contains("PINNED_V1_INSTR_MARK_M210"));
    let loaded_v2 = forge.agents().revision(&role_id, rev2).unwrap();
    assert!(loaded_v2.instructions.contains("PINNED_V2_INSTR_MARK_M210"));

    let (_mb, st_b) = draft_mission_with_cards(
        &forge,
        &base.join("ws-pin-b"),
        json!({"teamTemplateId": tid}),
        vec![worker_card("PB1", Some("s-pin"), None)],
    );
    let snap_b = st_b.policy["org"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slotId"] == json!("s-pin"))
        .unwrap();
    assert_eq!(
        snap_b["agentRevision"],
        json!(rev2),
        "Mission B pins new agentRevision"
    );

    let prof_a =
        crate::mission::runner::resolve_role_execution(&forge, &st_a, Some(task_of(&st_a, "PA1")));
    let extra_a = prof_a
        .extra_instructions
        .as_deref()
        .expect("extra A instructions");
    assert!(
        extra_a.contains("PINNED_V1_INSTR_MARK_M210"),
        "Mission A must use pinned V1 instructions: {extra_a}"
    );
    assert!(
        !extra_a.contains("PINNED_V2_INSTR_MARK_M210"),
        "Mission A must NOT use V2 instructions: {extra_a}"
    );

    let prof_b =
        crate::mission::runner::resolve_role_execution(&forge, &st_b, Some(task_of(&st_b, "PB1")));
    let extra_b = prof_b
        .extra_instructions
        .as_deref()
        .expect("extra B instructions");
    assert!(
        extra_b.contains("PINNED_V2_INSTR_MARK_M210"),
        "Mission B must use V2 instructions: {extra_b}"
    );
    assert!(
        !extra_b.contains("PINNED_V1_INSTR_MARK_M210"),
        "Mission B must NOT use stale V1 instructions: {extra_b}"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-11: profile.isolation defaults (org → worktree, explicit shared, non-org auto)
// ===========================================================================

#[test]
fn m2_11_isolation_profile_defaults_org_worktree_and_explicit_overrides() {
    let base = unique_base("m2-11");
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let forge = crate::forge_for(&data).unwrap();

    let team = save_team_ok(&data, valid_team_payload("M2-11 Isolation Team"));
    let tid = team["id"].as_str().unwrap().to_string();

    // Org policy without policy.isolation → default worktree.
    let (_m1, st_org) = draft_mission_with_cards(
        &forge,
        &base.join("ws-org-default"),
        json!({"teamTemplateId": tid}),
        vec![worker_card("ISO1", Some("exec-a"), None)],
    );
    assert!(
        st_org.policy["org"].is_object(),
        "precondition: policy.org attached"
    );
    assert!(
        st_org.policy.get("isolation").is_none(),
        "precondition: policy.isolation NOT explicitly set"
    );
    let prof_org = crate::mission::runner::resolve_role_execution(
        &forge,
        &st_org,
        Some(task_of(&st_org, "ISO1")),
    );
    assert_eq!(
        prof_org.isolation.as_str(),
        "worktree",
        "org policy defaults to worktree isolation"
    );

    // Org policy with explicit policy.isolation == "shared" → shared.
    let (_m2, st_shared) = draft_mission_with_cards(
        &forge,
        &base.join("ws-org-shared"),
        json!({"teamTemplateId": tid, "isolation": "shared"}),
        vec![worker_card("ISO2", Some("exec-a"), None)],
    );
    assert!(
        st_shared.policy["org"].is_object() && st_shared.policy["isolation"] == json!("shared")
    );
    let prof_shared = crate::mission::runner::resolve_role_execution(
        &forge,
        &st_shared,
        Some(task_of(&st_shared, "ISO2")),
    );
    assert_eq!(
        prof_shared.isolation.as_str(),
        "shared",
        "explicit shared isolation wins over org default"
    );

    // Non-org policy without policy.isolation → auto.
    let (_m3, st_plain) = draft_mission_with_cards(
        &forge,
        &base.join("ws-non-org"),
        json!({}),
        vec![worker_card("ISO3", None, None)],
    );
    assert!(st_plain.policy.get("org").is_none() && st_plain.policy.get("isolation").is_none());
    let prof_plain = crate::mission::runner::resolve_role_execution(
        &forge,
        &st_plain,
        Some(task_of(&st_plain, "ISO3")),
    );
    assert_eq!(
        prof_plain.isolation.as_str(),
        "auto",
        "non-org without isolation defaults to auto"
    );

    cleanup_dir(&base);
}

// ===========================================================================
// M2-12: pure scheduler reconcile_events maxSwarm / maxActiveAgents / running
// ===========================================================================

fn sched_test_state(max_active: u64, mission_max: u64, s1_already_running: bool) -> MissionState {
    let mk_task = |id: &str, slot: &str, scope: &str, status: &str, attempts: i64| {
        json!({
            "id": id,
            "planVersion": 1,
            "card": {
                "id": id,
                "objective": format!("objective {id}"),
                "kind": "feature",
                "dependsOn": [],
                "readScope": [],
                "writeScope": [scope],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "slotId": slot
            },
            "status": status,
            "risk": "low",
            "verifyLevel": 1,
            "attempts": attempts,
            "branch": Value::Null,
            "est": {}
        })
    };
    let s1a_status = if s1_already_running {
        "running"
    } else {
        "ready"
    };
    let s1a_attempts = if s1_already_running { 1 } else { 0 };
    let attempts = if s1_already_running {
        json!([{
            "id": "att-s1a-existing",
            "taskId": "s1-a",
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
        }])
    } else {
        json!([])
    };
    let st_val = json!({
        "id": "m2-12-pure-state",
        "projectId": "proj-m2-12",
        "title": "m2-12 scheduler",
        "objective": "m2-12 scheduler test",
        "pipeline": "quick",
        "autonomy": 3,
        "status": "running",
        "priority": 0,
        "policy": {
            "maxAgents": mission_max,
            "org": {
                "maxActiveAgents": max_active,
                "slots": [
                    {"slotId": "s1", "agentId": "builtin:executor", "maxSwarm": 1},
                    {"slotId": "s2", "agentId": "builtin:executor", "maxSwarm": 3}
                ]
            }
        },
        "budget": {},
        "planVersion": 1,
        "stages": [{"id": "stage-implement", "kind": "implement", "seq": 1, "status": "running", "iteration": 1, "checkpoint": Value::Null}],
        "tasks": [
            mk_task("s1-a", "s1", "src/s1_a.rs", s1a_status, s1a_attempts),
            mk_task("s1-b", "s1", "src/s1_b.rs", "ready", 0),
            mk_task("s2-a", "s2", "src/s2_a.rs", "ready", 0),
            mk_task("s2-b", "s2", "src/s2_b.rs", "ready", 0)
        ],
        "attempts": attempts,
        "gates": [],
        "inbox": [],
        "createdAt": 1,
        "updatedAt": 1,
        "lastSeq": 1
    });
    let st: MissionState = serde_json::from_value(st_val).expect("MissionState JSON deserializes");

    // Strong non-vacuous preconditions: right mission/stage status and expected ready tasks.
    assert_eq!(st.status, "running");
    assert_eq!(
        st.active_stage().map(|s| s.kind.as_str()),
        Some("implement"),
        "active stage must be implement"
    );
    let ready_ids: BTreeSet<&str> = st
        .tasks
        .iter()
        .filter(|t| t.status == "ready")
        .map(|t| t.id.as_str())
        .collect();
    if s1_already_running {
        assert_eq!(
            ready_ids,
            ["s1-b", "s2-a", "s2-b"]
                .into_iter()
                .collect::<BTreeSet<_>>()
        );
        assert!(st
            .attempts
            .iter()
            .any(|a| a.task_id.as_deref() == Some("s1-a") && a.status == "running"));
    } else {
        assert_eq!(
            ready_ids,
            ["s1-a", "s1-b", "s2-a", "s2-b"]
                .into_iter()
                .collect::<BTreeSet<_>>()
        );
    }
    for t in &st.tasks {
        assert!(t.card.depends_on.is_empty() && !t.card.write_scope.is_empty());
        assert_eq!(t.plan_version, st.plan_version);
    }
    st
}

fn count_queued_for(events: &[MissionEvent], ids: &[&str]) -> usize {
    events
        .iter()
        .filter_map(|e| match e {
            MissionEvent::AttemptQueued { attempt } => Some(attempt.task_id.as_str()),
            _ => None,
        })
        .filter(|tid| ids.contains(tid))
        .count()
}

fn total_queued_events(events: &[MissionEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, MissionEvent::AttemptQueued { .. }))
        .count()
}

#[test]
fn m2_12_reconcile_events_enforces_slot_swarm_and_team_active_limits() {
    let s1_ids = ["s1-a", "s1-b"];
    let s2_ids = ["s2-a", "s2-b"];
    let all_ids = ["s1-a", "s1-b", "s2-a", "s2-b"];

    // Case 1: maxActiveAgents 3, maxAgents 10, s1 maxSwarm 1 → s1 gets 1, s2 gets 2, total 3.
    let st1 = sched_test_state(3, 10, false);
    let ev1 = forge_mission::scheduler::reconcile_events(&st1);
    let total1 = total_queued_events(&ev1);
    let s1_q1 = count_queued_for(&ev1, &s1_ids);
    let s2_q1 = count_queued_for(&ev1, &s2_ids);
    assert_eq!(
        s1_q1, 1,
        "slot s1 maxSwarm=1 must queue EXACTLY 1 of s1-a/s1-b (not 0, not 2): {ev1:?}"
    );
    assert_eq!(
        s2_q1, 2,
        "slot s2 must fill remaining concurrency with 2 tasks: {ev1:?}"
    );
    assert_eq!(
        total1, 3,
        "total AttemptQueued must equal maxActiveAgents=3: {ev1:?}"
    );
    assert_eq!(
        total1,
        count_queued_for(&ev1, &all_ids),
        "no unexpected task ids queued: {ev1:?}"
    );

    // Case 2: maxActiveAgents 2 → total 2 and s1 ≤ 1.
    let st2 = sched_test_state(2, 10, false);
    let ev2 = forge_mission::scheduler::reconcile_events(&st2);
    assert_eq!(
        total_queued_events(&ev2),
        2,
        "total AttemptQueued capped at maxActiveAgents=2: {ev2:?}"
    );
    assert!(
        count_queued_for(&ev2, &s1_ids) <= 1,
        "s1 queued <= 1 under maxSwarm=1: {ev2:?}"
    );

    // Case 3: maxActiveAgents 4 and policy maxAgents 1 → min(4, 1) = 1.
    let st3 = sched_test_state(4, 1, false);
    let ev3 = forge_mission::scheduler::reconcile_events(&st3);
    assert_eq!(
        total_queued_events(&ev3),
        1,
        "min(maxActiveAgents=4, maxAgents=1) → 1 queued: {ev3:?}"
    );

    // Case 4 (positive control for slot capacity, not global block): 1 running attempt already on s1-a.
    let st4 = sched_test_state(3, 10, true);
    let ev4 = forge_mission::scheduler::reconcile_events(&st4);
    assert_eq!(
        count_queued_for(&ev4, &s1_ids),
        0,
        "s1 already has 1 running attempt and maxSwarm=1 → 0 additional s1 queues: {ev4:?}"
    );
    assert!(
        count_queued_for(&ev4, &s2_ids) >= 1,
        "s2 tasks must still queue (scheduler not globally blocked): {ev4:?}"
    );
    assert_eq!(
        total_queued_events(&ev4),
        count_queued_for(&ev4, &s2_ids),
        "only s2 tasks queued in saturation case: {ev4:?}"
    );
}

// ---------------------------------------------------------------------------
// Fake Pi recording runtime with cwd tracking + extended writeProbe (E2E only)
// ---------------------------------------------------------------------------

fn m2_fake_pi_js(log_file: &Path) -> String {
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

fn run_git(dir: &Path, args: &[&str]) {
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
}

/// Workspace with Cargo.toml, src/lib.rs and src/a.txt = "base-content\n".
fn write_m2_workspace(ws: &Path, pkg: &str, git_init: bool) {
    fs::create_dir_all(ws.join("src")).unwrap();
    fs::write(
        ws.join("Cargo.toml"),
        format!("[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    )
    .unwrap();
    fs::write(ws.join("src/lib.rs"), "pub fn value() -> u32 { 1 }\n").unwrap();
    fs::write(ws.join("src/a.txt"), "base-content\n").unwrap();
    if git_init {
        run_git(ws, &["init", "-q"]);
        run_git(ws, &["config", "user.email", "t@t"]);
        run_git(ws, &["config", "user.name", "t"]);
        run_git(ws, &["config", "commit.gpgsign", "false"]);
        run_git(ws, &["add", "."]);
        run_git(ws, &["commit", "-q", "-m", "init"]);
    } else {
        assert!(
            !ws.join(".git").exists(),
            "non-git fixture must NOT have .git"
        );
    }
}

/// Canonicalizes a path even when the leaf directory (e.g. deleted worktree) no
/// longer exists, resolving macOS /var → /private/var via existing ancestors.
fn canonicalize_loose(p: &Path) -> PathBuf {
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

fn set_fake_rules(rt_dir: &Path, rules: Value) {
    fs::write(
        rt_dir.join("scenario.json"),
        json!({"rules": rules}).to_string(),
    )
    .unwrap();
}

fn read_log_lines(log_file: &Path) -> Vec<Value> {
    fs::read_to_string(log_file)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn wait_m2_until<F: Fn(&MissionState) -> bool>(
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
                "status={} pause={:?} tasks={:?} attempts={:?}",
                st.status,
                st.pause_reason,
                st.tasks
                    .iter()
                    .map(|t| (&t.id, &t.status, &t.card.objective))
                    .collect::<Vec<_>>(),
                st.attempts
                    .iter()
                    .map(|a| (&a.id, &a.status, &a.reason))
                    .collect::<Vec<_>>()
            );
            if pred(&st) {
                return st;
            }
            crate::mission::runner::schedule(forge, &st);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("timed out waiting for {label} on {mid}; last: {last}");
}

fn read_probe(path: &Path) -> Value {
    let raw = fs::read_to_string(path).unwrap_or_else(|e| {
        panic!(
            "expected writeProbe result file {} to exist: {e}",
            path.display()
        )
    });
    serde_json::from_str(&raw).expect("probe JSON valid")
}

// ===========================================================================
// M2-13: planner prompt includes slot roster & TaskCard keeps slotId
// ===========================================================================

#[test]
fn m2_13_planner_roster_prompt_and_slot_id_passthrough() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base("m2-13");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m213-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), m2_fake_pi_js(&log_file)).unwrap();

    let planner_payload = json!({
        "tasks": [{
            "id": "T1",
            "objective": "UniqueTaskObjective_abc",
            "dependsOn": [],
            "writeScope": ["src/a.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "slotId": "custom-exec-slot",
            "outputKind": "patch"
        }]
    });
    set_fake_rules(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {"contains": "UniqueTaskObjective_abc", "writes": [{"path": "src/a.txt", "content": "hello-m2\n"}], "text": "written a.txt"}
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
            .expect("install fake Pi runtime for M2-13");
        let forge = crate::forge_for(&data_dir).unwrap();
        let team = save_team_ok(
            &data_dir,
            json!({
                "name": "M2-13 Roster Team",
                "slots": [
                    {"slotId": "custom-lead-slot", "agentId": "builtin:engineering-manager", "responsibility": "lead"},
                    {"slotId": "custom-exec-slot", "agentId": "builtin:executor", "parentSlot": "custom-lead-slot", "responsibility": "ROSTER_DESC_MARK_77"}
                ]
            }),
        );
        let tid = team["id"].as_str().unwrap().to_string();
        let ws = base.join("ws");
        write_m2_workspace(&ws, "m213_fixture", true);
        let proj = forge.projects.open_project(&ws).unwrap();

        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                proj.id.as_str().into(),
                "".into(),
                "M213_ROSTER_MISSION_OBJ custom roster passthrough".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": tid,
                    "confirmMode": "auto",
                    "alwaysPlan": true,
                    "autoVerify": false,
                    "maxAgents": 2,
                    "isolation": "worktree"
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);

        let done = wait_m2_until(&forge, &mid, Duration::from_secs(40), "M2-13 task T1 merged", |st| {
            st.tasks.iter().any(|t| t.id == "T1" && t.status == "merged")
        });
        let t1 = done.tasks.iter().find(|t| t.id == "T1").expect("T1 in state");
        assert_eq!(t1.status, "merged", "precondition: T1 merged before checking passthrough");

        // Non-vacuous planner log check: session.create + session.prompt for mission-plan-*.
        let logs = read_log_lines(&log_file);
        let planner_entries: Vec<&Value> = logs
            .iter()
            .filter(|e| e["method"] == json!("session.create") || e["method"] == json!("session.prompt"))
            .filter(|e| e["params"]["sessionId"].as_str().map(|s| s.starts_with("mission-plan-")).unwrap_or(false))
            .collect();
        assert!(!planner_entries.is_empty(), "expected planner session.create/session.prompt entries in log");
        let joined: String = planner_entries
            .iter()
            .map(|e| {
                format!(
                    "{}\n{}\n",
                    e["params"]["systemPrompt"].as_str().unwrap_or(""),
                    e["params"]["message"].as_str().unwrap_or("")
                ) + &e["params"].to_string()
            })
            .collect();
        assert!(joined.contains("slotId"), "planner prompt must mention slotId field: {}", &joined[..joined.len().min(1500)]);
        assert!(joined.contains("custom-exec-slot"), "planner prompt must list custom-exec-slot slotId");
        assert!(joined.contains("ROSTER_DESC_MARK_77"), "planner prompt must include slot responsibility description marker");

        // Final persisted state also carries card.slot_id.
        let fresh = svc.state(&mid).unwrap();
        let ft1 = fresh.tasks.iter().find(|t| t.id == "T1").unwrap();
        assert_eq!(ft1.card.slot_id.as_deref(), Some("custom-exec-slot"), "TaskCard.slot_id persisted as custom-exec-slot");
        assert_eq!(fs::read_to_string(ws.join("src/a.txt")).unwrap(), "hello-m2\n", "worker patch landed on main");

        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}

// ===========================================================================
// M2-14: worktree write lands on main root and worktree is cleaned up
// ===========================================================================

#[test]
fn m2_14_worktree_write_lands_main_and_worktree_cleanup_verified() {
    assert!(matches!(
        IsolationMode::parse("worktree"),
        Ok(IsolationMode::Worktree)
    ));
    assert_eq!(
        IsolationMode::parse("worktree").unwrap().as_str(),
        "worktree"
    );
    assert_eq!(IsolationMode::Worktree.as_str(), "worktree");

    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base("m2-14");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m214-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), m2_fake_pi_js(&log_file)).unwrap();

    let ws = base.join("ws");
    write_m2_workspace(&ws, "m214_fixture", true);
    let main_a_abs = ws.join("src/a.txt").to_string_lossy().to_string();
    let probe_out = base.join("m214-probe.json");

    let planner_payload = json!({
        "tasks": [{
            "id": "W1",
            "objective": "M214_WORKTREE_WRITE_OBJ write scoped file",
            "dependsOn": [],
            "writeScope": ["src/a.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "agentId": "builtin:executor",
            "outputKind": "patch"
        }]
    });
    set_fake_rules(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {
                "contains": "M214_WORKTREE_WRITE_OBJ",
                "writeProbe": {
                    "path": "src/a.txt",
                    "content": "worktree-new-content\n",
                    "mainRootAbsPath": main_a_abs,
                    "resultPath": probe_out.to_string_lossy().to_string()
                },
                "text": "wrote in worktree"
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
            .expect("install fake Pi runtime for M2-14");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let p = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let mid = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "M2-14 worktree write mission".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "approvalPolicy": "allow",
                    "isolation": "worktree",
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

        let done = wait_m2_until(
            &forge,
            &mid,
            Duration::from_secs(45),
            "M2-14 mission completed",
            |st| st.status == "completed",
        );
        assert_eq!(done.status, "completed");
        let w1 = done
            .tasks
            .iter()
            .find(|t| t.id == "W1")
            .expect("W1 task present");
        assert_eq!(w1.status, "merged", "W1 task must merge");

        let probe = read_probe(&probe_out);
        assert_eq!(
            probe["success"],
            json!(true),
            "write inside worktree succeeded: {probe}"
        );
        let cwd_str = probe["cwd"]
            .as_str()
            .expect("probe cwd recorded")
            .to_string();
        assert!(!cwd_str.is_empty());
        let canon_cwd = canonicalize_loose(Path::new(&cwd_str));
        let canon_ws = fs::canonicalize(&ws).unwrap();
        assert_ne!(
            canon_cwd, canon_ws,
            "worker cwd must NOT be main project root: cwd={cwd_str} root={canon_ws:?}"
        );
        assert_eq!(
            probe["inCwdContent"],
            json!("worktree-new-content\n"),
            "worktree file held new content during run"
        );
        assert_eq!(
            probe["mainRootContentDuringRun"],
            json!("base-content\n"),
            "main root file stayed at base content while worker wrote worktree"
        );

        assert_eq!(
            fs::read_to_string(ws.join("src/a.txt")).unwrap(),
            "worktree-new-content\n",
            "after merge main root src/a.txt updated with worktree content"
        );
        assert!(
            !Path::new(&cwd_str).exists(),
            "worktree cwd directory must be removed after merge: {cwd_str}"
        );
        let wt = std::process::Command::new("git")
            .arg("-C")
            .arg(&ws)
            .args(["worktree", "list", "--porcelain"])
            .output()
            .expect("run git worktree list");
        assert!(wt.status.success());
        let wt_text = String::from_utf8_lossy(&wt.stdout);
        let wt_count = wt_text
            .lines()
            .filter(|l| l.starts_with("worktree "))
            .count();
        assert_eq!(
            wt_count, 1,
            "only main worktree should remain (no leftover linked worktrees):\n{wt_text}"
        );

        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}

// ===========================================================================
// M2-15: out-of-scope write fails in worktree + in-scope positive control
// ===========================================================================

#[test]
fn m2_15_worktree_out_of_scope_write_rejected_and_in_scope_control_lands() {
    assert!(
        matches!(IsolationMode::parse("worktree"), Ok(IsolationMode::Worktree)),
        "m2_15 requires real Worktree isolation mode (not LayerFS fallback)"
    );
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base("m2-15");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m215-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), m2_fake_pi_js(&log_file)).unwrap();

    let ws = base.join("ws");
    write_m2_workspace(&ws, "m215_fixture", true);
    let main_a_abs = ws.join("src/a.txt").to_string_lossy().to_string();
    let probe_bad = base.join("m215-bad-probe.json");
    let probe_ok = base.join("m215-ok-probe.json");

    let planner_bad = json!({
        "tasks": [{
            "id": "BAD1",
            "objective": "M215_BAD_OBJ attempt outside writeScope",
            "dependsOn": [],
            "writeScope": ["src/a.txt"],
            "readScope": [],
            "risk": "low",
            "verifyLevel": 1,
            "profile": "worker",
            "agentId": "builtin:executor",
            "outputKind": "patch"
        }]
    });
    set_fake_rules(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_bad.to_string()},
            {
                "contains": "M215_BAD_OBJ",
                "writeProbe": {
                    "path": "src/outside.txt",
                    "content": "outside-leak-content\n",
                    "mainRootAbsPath": main_a_abs,
                    "resultPath": probe_bad.to_string_lossy().to_string()
                },
                "text": "attempted outside scope write"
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
            .expect("install fake Pi runtime for M2-15");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let p = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        let policy = json!({
            "confirmMode": "auto",
            "autoVerify": false,
            "approvalPolicy": "allow",
            "isolation": "worktree",
            "alwaysPlan": true,
            "maxAgents": 1
        });

        let mid_bad = svc
            .create(p.id.as_str().into(), "".into(), "M2-15 outside scope write mission".into(), Some("quick".into()), Some(3), policy.clone(), json!({}), "test", None)
            .unwrap()
            .id;
        let st0 = svc.execute(&mid_bad, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);
        let st_bad = wait_m2_until(&forge, &mid_bad, Duration::from_secs(35), "M2-15 BAD1 failure terminal state", |st| {
            st.tasks.iter().any(|t| t.id == "BAD1" && (t.status == "failed" || t.status == "merged"))
                || st.status == "paused"
                || st.status == "failed"
        });
        let bad1 = st_bad.tasks.iter().find(|t| t.id == "BAD1").expect("BAD1 in state");
        assert_ne!(bad1.status, "merged", "out-of-scope write task must NOT merge");
        assert!(
            bad1.status == "failed" || st_bad.status == "paused" || st_bad.status == "failed",
            "expected failure surface (task failed or mission paused/failed), got task={} mission={}",
            bad1.status, st_bad.status
        );
        let pb = read_probe(&probe_bad);
        assert_eq!(pb["success"], json!(false), "probe write_file outside writeScope must fail: {pb}");
        assert_eq!(fs::read_to_string(ws.join("src/a.txt")).unwrap(), "base-content\n", "main src/a.txt unchanged");
        assert!(!ws.join("src/outside.txt").exists(), "src/outside.txt must NOT exist in main root");
        let bad_cwd = pb["cwd"].as_str().unwrap_or("");
        assert!(!bad_cwd.is_empty(), "probe must record worker cwd");
        assert_ne!(canonicalize_loose(Path::new(bad_cwd)), fs::canonicalize(&ws).unwrap());
        assert!(!bad_cwd.contains("layerfs"), "worktree scope test must run in git worktree, not LayerFS: {bad_cwd}");

        // Positive control: same workspace, same writeScope, in-scope write succeeds.
        let planner_good = json!({
            "tasks": [{
                "id": "GOOD2",
                "objective": "M215_GOOD_OBJ in-scope write",
                "dependsOn": [],
                "writeScope": ["src/a.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "agentId": "builtin:executor",
                "outputKind": "patch"
            }]
        });
        set_fake_rules(
            &rt_dir,
            json!([
                {"contains": "Produce the JSON task plan", "text": planner_good.to_string()},
                {
                    "contains": "M215_GOOD_OBJ",
                    "writeProbe": {
                        "path": "src/a.txt",
                        "content": "in-scope-ok-m215\n",
                        "mainRootAbsPath": main_a_abs,
                        "resultPath": probe_ok.to_string_lossy().to_string()
                    },
                    "text": "wrote in-scope file"
                }
            ]),
        );

        let mid_ok = svc
            .create(p.id.as_str().into(), "".into(), "M2-15 in-scope positive control".into(), Some("quick".into()), Some(3), policy, json!({}), "test", None)
            .unwrap()
            .id;
        let st_ok0 = svc.execute(&mid_ok, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st_ok0);
        let done_ok = wait_m2_until(&forge, &mid_ok, Duration::from_secs(45), "M2-15 GOOD2 mission completed", |st| st.status == "completed");
        assert_eq!(done_ok.tasks.iter().find(|t| t.id == "GOOD2").unwrap().status, "merged");
        assert_eq!(read_probe(&probe_ok)["success"], json!(true));
        assert_eq!(fs::read_to_string(ws.join("src/a.txt")).unwrap(), "in-scope-ok-m215\n");

        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}

// ===========================================================================
// M2-16: non-git project worktree isolation fails; shared positive control merges
// ===========================================================================

#[test]
fn m2_16_non_git_worktree_fails_and_shared_isolation_control_merges() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base("m2-16");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m216-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), m2_fake_pi_js(&log_file)).unwrap();

    let ws = base.join("ws-nongit");
    write_m2_workspace(&ws, "m216_fixture", false);
    assert!(!ws.join(".git").exists(), "precondition: non-git workspace");
    let main_a_abs = ws.join("src/a.txt").to_string_lossy().to_string();
    let probe_ng = base.join("m216-ng-probe.json");
    let probe_sh = base.join("m216-sh-probe.json");

    let mk_planner = |id: &str, obj: &str| {
        json!({
            "tasks": [{
                "id": id,
                "objective": obj,
                "dependsOn": [],
                "writeScope": ["src/a.txt"],
                "readScope": [],
                "risk": "low",
                "verifyLevel": 1,
                "profile": "worker",
                "agentId": "builtin:executor",
                "outputKind": "patch"
            }]
        })
    };

    set_fake_rules(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": mk_planner("NG1", "M216_NG_OBJ non-git worktree write").to_string()},
            {
                "contains": "M216_NG_OBJ",
                "writeProbe": {
                    "path": "src/a.txt",
                    "content": "non-git-worktree-should-not-land\n",
                    "mainRootAbsPath": main_a_abs,
                    "resultPath": probe_ng.to_string_lossy().to_string()
                },
                "text": "ng write attempted"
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
            .expect("install fake Pi runtime for M2-16");
        let forge = Arc::new(Forge::open(&data_dir).unwrap());
        let p = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);

        let mid_ng = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "M2-16 non-git worktree must fail".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "approvalPolicy": "allow",
                    "isolation": "worktree",
                    "alwaysPlan": true,
                    "maxAgents": 1
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st0 = svc.execute(&mid_ng, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st0);
        let st_ng = wait_m2_until(&forge, &mid_ng, Duration::from_secs(35), "M2-16 non-git worktree failure", |st| {
            st.tasks.iter().any(|t| t.id == "NG1" && (t.status == "failed" || t.status == "merged"))
                || st.status == "paused"
                || st.status == "failed"
        });
        let ng1 = st_ng.tasks.iter().find(|t| t.id == "NG1").expect("NG1 in tasks");
        assert_ne!(ng1.status, "merged", "non-git worktree task must never merge");
        assert!(
            ng1.status == "failed" || st_ng.status == "failed" || st_ng.status == "paused",
            "expected failed/paused for non-git worktree isolation, got task={} mission={}",
            ng1.status, st_ng.status
        );
        assert_eq!(fs::read_to_string(ws.join("src/a.txt")).unwrap(), "base-content\n", "main file untouched by failed worktree mission");

        // Positive control: SAME non-git project, isolation="shared" succeeds and merges.
        set_fake_rules(
            &rt_dir,
            json!([
                {"contains": "Produce the JSON task plan", "text": mk_planner("SH1", "M216_SH_OBJ non-git shared write").to_string()},
                {
                    "contains": "M216_SH_OBJ",
                    "writeProbe": {
                        "path": "src/a.txt",
                        "content": "shared-non-git-ok\n",
                        "mainRootAbsPath": main_a_abs,
                        "resultPath": probe_sh.to_string_lossy().to_string()
                    },
                    "text": "shared write ok"
                }
            ]),
        );
        let mid_sh = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "M2-16 non-git shared positive control".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "approvalPolicy": "allow",
                    "isolation": "shared",
                    "alwaysPlan": true,
                    "maxAgents": 1
                }),
                json!({}),
                "test",
                None,
            )
            .unwrap()
            .id;
        let st_sh0 = svc.execute(&mid_sh, Command::Start, "test", None).unwrap();
        crate::mission::runner::schedule(&forge, &st_sh0);
        let st_sh = wait_m2_until(&forge, &mid_sh, Duration::from_secs(45), "M2-16 shared positive control completed", |st| st.status == "completed");
        assert_eq!(st_sh.tasks.iter().find(|t| t.id == "SH1").unwrap().status, "merged", "shared isolation control task merged");
        assert_eq!(read_probe(&probe_sh)["success"], json!(true));
        assert_eq!(fs::read_to_string(ws.join("src/a.txt")).unwrap(), "shared-non-git-ok\n");

        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}

// ===========================================================================
// M2-17: org report task runs with cwd == main project root (no worktree)
// ===========================================================================

#[test]
fn m2_17_org_report_task_runs_in_main_workspace_without_worktree() {
    let _serial = E2E_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = unique_base("m2-17");
    let data_dir = base.join("data");
    let rt_dir = base.join("fake-runtime");
    let log_file = base.join("m217-log.jsonl");
    fs::create_dir_all(rt_dir.join("dist")).unwrap();
    write_ui_settings(&data_dir);
    fs::write(rt_dir.join("dist/main.js"), m2_fake_pi_js(&log_file)).unwrap();

    let ws = base.join("ws");
    write_m2_workspace(&ws, "m217_fixture", true);

    let planner_payload = json!({
        "tasks": [{
            "id": "R1",
            "objective": "Pure report objective unique M217_REPORT_TASK_OBJ",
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
    let mut report_text = String::from("M217_REPORT_HEAD Strategy analysis report:\n");
    while report_text.len() < 1400 {
        report_text
            .push_str("Evidence-backed strategic findings with tradeoffs and recommendations. ");
    }
    report_text.push_str("\nConclusion of report. M217_REPORT_TAIL");

    set_fake_rules(
        &rt_dir,
        json!([
            {"contains": "Produce the JSON task plan", "text": planner_payload.to_string()},
            {"contains": "M217_REPORT_TASK_OBJ", "text": report_text}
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
            .expect("install fake Pi runtime for M2-17");
        let forge = crate::forge_for(&data_dir).unwrap();
        let p = forge.projects.open_project(&ws).unwrap();
        let svc = MissionService::new(&forge);
        // Org template attached WITHOUT explicit policy.isolation → org default worktree for writes,
        // but report task must run in main workspace cwd.
        let mid = svc
            .create(
                p.id.as_str().into(),
                "".into(),
                "M2-17 org report workspace cwd mission".into(),
                Some("quick".into()),
                Some(3),
                json!({
                    "teamTemplateId": "builtin:engineering-org",
                    "confirmMode": "auto",
                    "autoVerify": false,
                    "approvalPolicy": "allow",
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
        assert!(
            st0.policy["org"].is_object(),
            "precondition: policy.org attached for builtin org"
        );
        assert!(
            st0.policy.get("isolation").is_none(),
            "precondition: policy.isolation not explicitly set"
        );
        crate::mission::runner::schedule(&forge, &st0);

        let done = wait_m2_until(
            &forge,
            &mid,
            Duration::from_secs(45),
            "M2-17 report task R1 merged",
            |st| {
                st.tasks
                    .iter()
                    .any(|t| t.id == "R1" && t.status == "merged")
            },
        );
        let r1 = done.tasks.iter().find(|t| t.id == "R1").unwrap();
        assert_eq!(r1.status, "merged", "report task R1 must merge");
        assert_eq!(
            r1.card.slot_id.as_deref(),
            Some("research"),
            "report task kept slotId research"
        );

        let logs = read_log_lines(&log_file);
        let worker_creates: Vec<&Value> = logs
            .iter()
            .filter(|e| e["method"] == json!("session.create"))
            .filter(|e| {
                e["params"]["sessionId"]
                    .as_str()
                    .map(|s| !s.starts_with("mission-plan-"))
                    .unwrap_or(false)
            })
            .collect();
        assert!(
            !worker_creates.is_empty(),
            "non-vacuous: at least one worker session.create logged"
        );
        let canon_root = fs::canonicalize(&ws).unwrap();
        for wc in &worker_creates {
            let cwd_str = wc["params"]["cwd"]
                .as_str()
                .unwrap_or_else(|| panic!("worker session.create missing cwd: {wc}"));
            let canon_cwd = fs::canonicalize(cwd_str).unwrap_or_else(|e| {
                panic!("worker cwd {cwd_str} should exist during session: {e}")
            });
            assert_eq!(
                canon_cwd, canon_root,
                "report task worker cwd must be main project root, not a worktree: {wc}"
            );
        }

        drop(svc);
        drop(forge);
        drop(_runtime_cleanup);
    });

    cleanup_dir(&base);
}

// ===========================================================================
// M2-18: serde back-compat (skip_serializing_if) & TeamRevision hash stability
// ===========================================================================

#[test]
fn m2_18_legacy_serde_shapes_and_team_revision_hash_compatibility() {
    use forge_application::teams::compute_team_revision_hash;
    use forge_domain::teams::TeamRevision;

    let legacy_rev_json = r#"{
        "team_id": "org-legacy-m218",
        "revision": 1,
        "identity": {"name": "Legacy Team", "version": "1.0.0", "description": "legacy shape"},
        "members": [{"agent_id": "builtin:executor", "revision": null, "responsibility": "exec", "required": true}],
        "coordination": "lead_worker",
        "content_hash": "seed-hash",
        "created_at": 1700000000000
    }"#;

    let rev: TeamRevision = serde_json::from_str(legacy_rev_json)
        .expect("legacy TeamRevision deserializes without new keys");
    assert!(rev.org_edges.is_empty(), "org_edges defaults to empty vec");
    assert!(
        rev.approver_title.is_none(),
        "approver_title defaults to None"
    );
    assert_eq!(rev.members.len(), 1);
    assert!(
        rev.members[0].slot_id.is_none(),
        "member slot_id defaults to None"
    );
    assert!(
        rev.members[0].parent_slot.is_none(),
        "member parent_slot defaults to None"
    );
    assert!(
        rev.members[0].max_swarm.is_none(),
        "member max_swarm defaults to None"
    );
    assert!(
        rev.members[0].overrides.is_none(),
        "member overrides defaults to None"
    );

    // Round-trip back: skip_serializing_if keeps legacy JSON free of new keys.
    let ser = serde_json::to_value(&rev).expect("TeamRevision serializes");
    let top_obj = ser.as_object().unwrap();
    assert!(
        !top_obj.contains_key("org_edges"),
        "org_edges omitted when empty: {ser}"
    );
    assert!(
        !top_obj.contains_key("approver_title"),
        "approver_title omitted when None: {ser}"
    );
    let member_obj = ser["members"][0].as_object().unwrap();
    for key in ["slot_id", "parent_slot", "max_swarm", "overrides"] {
        assert!(
            !member_obj.contains_key(key),
            "member key {key} omitted when None: {ser}"
        );
    }
    for key in [
        "org_edges",
        "approver_title",
        "slot_id",
        "parent_slot",
        "max_swarm",
        "overrides",
    ] {
        assert!(!top_obj.contains_key(key));
    }

    // Positive control: populated new fields DO serialize and round-trip.
    let mut rev_populated = rev.clone();
    rev_populated.approver_title = Some("Approver Populated".into());
    rev_populated.members[0].slot_id = Some("exec-slot".into());
    rev_populated.members[0].max_swarm = Some(2);
    let ser_pop = serde_json::to_value(&rev_populated).unwrap();
    assert_eq!(ser_pop["approver_title"], json!("Approver Populated"));
    assert_eq!(ser_pop["members"][0]["slot_id"], json!("exec-slot"));
    assert_eq!(ser_pop["members"][0]["max_swarm"], json!(2));
    let back_pop: TeamRevision = serde_json::from_value(ser_pop).unwrap();
    assert_eq!(
        back_pop.approver_title.as_deref(),
        Some("Approver Populated")
    );
    assert_eq!(back_pop.members[0].slot_id.as_deref(), Some("exec-slot"));

    // TaskCard minimal JSON without slotId → slot_id None and skipped on serialize.
    let minimal_card = json!({"id": "TC1", "objective": "minimal legacy card"});
    let card: TaskCard =
        serde_json::from_value(minimal_card).expect("minimal TaskCard deserializes");
    assert!(card.slot_id.is_none());
    let card_ser = serde_json::to_value(&card).unwrap();
    assert!(
        card_ser.get("slotId").is_none(),
        "slotId omitted when None: {card_ser}"
    );
    let card_with_slot: TaskCard =
        serde_json::from_value(json!({"id": "TC2", "objective": "slot card", "slotId": "s-x"}))
            .unwrap();
    assert_eq!(card_with_slot.slot_id.as_deref(), Some("s-x"));
    assert_eq!(
        serde_json::to_value(&card_with_slot).unwrap()["slotId"],
        json!("s-x")
    );

    // compute_team_revision_hash: content_hash cleared + stable across serde roundtrip.
    let mut rev_for_hash = rev.clone();
    rev_for_hash.content_hash = String::new();
    let h1 = compute_team_revision_hash(&rev_for_hash);
    assert!(!h1.is_empty(), "hash non-empty");
    let wire = serde_json::to_string(&rev).unwrap();
    let round: TeamRevision = serde_json::from_str(&wire).unwrap();
    let mut round_cleared = round.clone();
    round_cleared.content_hash = String::new();
    let h2 = compute_team_revision_hash(&round_cleared);
    assert_eq!(
        h1, h2,
        "team revision hash must be deterministic across serde roundtrip with content_hash cleared"
    );
}
