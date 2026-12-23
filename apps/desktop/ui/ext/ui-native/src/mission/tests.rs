use std::sync::Arc;

use forge_application::Forge;
use forge_store::Storage;
use serde_json::json;

use super::api;
use super::decide::Command;
use super::service::MissionService;
use super::state::{reduce, replay, MissionState, STATUS_DRAFT, STATUS_PAUSED, STATUS_RUNNING};

fn test_forge() -> Arc<Forge> {
    Arc::new(Forge::with_storage(Arc::new(Storage::open_in_memory().unwrap())))
}

fn create(svc: &MissionService, autonomy: u8, idem: Option<&str>) -> String {
    svc.create(
        "proj-1".into(),
        "".into(),
        "给首页加个按钮".into(),
        Some("standard".into()),
        Some(autonomy),
        json!({}),
        json!({}),
        "user",
        idem,
    )
    .unwrap()
    .id
}

#[test]
fn lifecycle_create_start_pause_resume_cancel() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "给首页加个按钮".into(),
            Some("standard".into()),
            Some(1),
            json!({}),
            json!({}),
            "user",
            None,
        )
        .unwrap();
    assert_eq!(state.status, STATUS_DRAFT);
    assert_eq!(state.stages.len(), 4);
    assert!(state.stages.iter().all(|s| s.status == "pending"));
    let id = state.id.clone();

    let state = svc.execute(&id, Command::Start, "user", None).unwrap();
    assert_eq!(state.status, STATUS_RUNNING);
    assert_eq!(state.stages[0].status, "running");
    let state = svc.execute(&id, Command::Pause { reason: None }, "user", None).unwrap();
    assert_eq!(state.status, STATUS_PAUSED);
    assert_eq!(state.pause_reason.as_deref(), Some("user"));
    let state = svc.execute(&id, Command::Resume, "user", None).unwrap();
    assert_eq!(state.status, STATUS_RUNNING);
    let state = svc.execute(&id, Command::Cancel { reason: Some("stop".into()) }, "user", None).unwrap();
    assert_eq!(state.status, "cancelled");
    assert!(state.finished_at.is_some());

    let events = svc.events(&id, 0).unwrap();
    let types: Vec<&str> = events.iter().map(|e| e.event_type.as_str()).collect();
    assert_eq!(
        types,
        vec![
            "mission.created",
            "mission.started",
            "stage.started",
            "mission.paused",
            "mission.resumed",
            "mission.cancelled"
        ]
    );
    let list = svc.list(Some("proj-1"), 10).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].status, "cancelled");
}

#[test]
fn invalid_transitions_are_rejected() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    assert!(svc.execute(&id, Command::Pause { reason: None }, "user", None).is_err());
    assert!(svc.execute(&id, Command::Resume, "user", None).is_err());
    svc.execute(&id, Command::Start, "user", None).unwrap();
    assert!(svc.execute(&id, Command::Start, "user", None).is_err());
    svc.execute(&id, Command::Cancel { reason: None }, "user", None).unwrap();
    assert!(svc.execute(&id, Command::Cancel { reason: None }, "user", None).is_err());
    assert!(svc.execute(&id, Command::Resume, "user", None).is_err());
}

#[test]
fn idempotency_keys_prevent_duplicate_events() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let first = svc
        .create(
            "proj-1".into(),
            "".into(),
            "给首页加个按钮".into(),
            Some("standard".into()),
            Some(1),
            json!({}),
            json!({}),
            "user",
            Some("idem-create"),
        )
        .unwrap();
    let second = svc
        .create(
            "proj-1".into(),
            "".into(),
            "另一件事".into(),
            Some("quick".into()),
            Some(1),
            json!({}),
            json!({}),
            "user",
            Some("idem-create"),
        )
        .unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(svc.events(&first.id, 0).unwrap().len(), 1);

    svc.execute(&first.id, Command::Start, "user", Some("idem-start")).unwrap();
    let after_first = svc.events(&first.id, 0).unwrap().len();
    svc.execute(&first.id, Command::Start, "user", Some("idem-start")).unwrap();
    assert_eq!(svc.events(&first.id, 0).unwrap().len(), after_first);

    let other = create(&svc, 1, None);
    assert!(svc.execute(&other, Command::Start, "user", Some("idem-start")).is_err());
}

#[test]
fn replay_from_events_matches_incremental_state() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(&id, Command::Start, "user", None).unwrap();
    svc.execute(&id, Command::Pause { reason: Some("check".into()) }, "user", None).unwrap();
    svc.execute(&id, Command::Resume, "user", None).unwrap();
    let state = svc.load_state(&id).unwrap();
    let events = svc.events(&id, 0).unwrap();
    let parsed: Vec<(i64, i64, super::events::MissionEvent)> = events
        .iter()
        .map(|e| (e.seq, e.ts, serde_json::from_value(e.payload.clone()).unwrap()))
        .collect();
    let rebuilt = replay(MissionState { id: id.clone(), ..MissionState::default() }, parsed);
    assert_eq!(state, rebuilt);
}

#[test]
fn crash_recovery_pauses_l1_and_resumes_l2() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let l1 = create(&svc, 1, None);
    let l2 = create(&svc, 2, None);
    svc.execute(&l1, Command::Start, "user", None).unwrap();
    svc.execute(&l2, Command::Start, "user", None).unwrap();

    let recovered = MissionService::new(&forge).recover_running().unwrap();
    assert_eq!(recovered, 2);
    let state_l1 = svc.load_state(&l1).unwrap();
    assert_eq!(state_l1.status, STATUS_PAUSED);
    assert_eq!(state_l1.pause_reason.as_deref(), Some("interrupted"));
    let state_l2 = svc.load_state(&l2).unwrap();
    assert_eq!(state_l2.status, STATUS_RUNNING);
    let types: Vec<String> = svc
        .events(&l2, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.event_type)
        .collect();
    assert!(types.ends_with(&["mission.paused".into(), "mission.resumed".into()]));
    assert_eq!(state_l1.autonomy, 1);
}

#[test]
fn snapshots_at_interval_replay_identically() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(&id, Command::Start, "user", None).unwrap();
    for _ in 0..100 {
        svc.execute(&id, Command::Pause { reason: None }, "user", None).unwrap();
        svc.execute(&id, Command::Resume, "user", None).unwrap();
    }
    let events = svc.events(&id, 0).unwrap();
    assert!(events.len() >= 200);
    let snap = forge.storage.mission_latest_snapshot(&id).unwrap();
    assert!(snap.is_some());
    let state = svc.load_state(&id).unwrap();
    let parsed: Vec<_> = events
        .iter()
        .map(|e| (e.seq, e.ts, serde_json::from_value(e.payload.clone()).unwrap()))
        .collect();
    let full = replay(MissionState { id: id.clone(), ..MissionState::default() }, parsed);
    assert_eq!(state, full);
}

#[test]
fn gate_pass_advances_stage_and_completes_last_stage() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(&id, Command::Start, "user", None).unwrap();
    for kind in ["plan", "implement", "verify", "deliver"] {
        let stage_id = format!("standard:{kind}");
        let state = svc
            .execute(
                &id,
                Command::OpenGate { stage_id: stage_id.clone(), kind: "human".into(), name: format!("{kind}_gate") },
                "kernel",
                None,
            )
            .unwrap();
        let gate_id = state.gates.last().unwrap().id.clone();
        let state = svc
            .execute(
                &id,
                Command::DecideGate {
                    gate_id,
                    decision: "pass".into(),
                    result: Some(json!({"ok": true})),
                    decided_by: "user".into(),
                },
                "user",
                None,
            )
            .unwrap();
        if kind == "deliver" {
            assert_eq!(state.status, "completed");
            assert!(state.stages.iter().all(|s| s.status == "passed"));
        } else {
            assert_eq!(state.status, STATUS_RUNNING);
            let next = state.stages.iter().find(|s| s.status == "running").unwrap();
            assert_ne!(next.kind, kind);
        }
    }
}

#[test]
fn inbox_answer_and_validation() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    assert!(svc
        .create("proj-1".into(), "".into(), "  ".into(), None, None, json!({}), json!({}), "user", None)
        .is_err());
    assert!(svc
        .create("proj-1".into(), "".into(), "x".into(), Some("nope".into()), None, json!({}), json!({}), "user", None)
        .is_err());
    assert!(svc
        .create("".into(), "".into(), "x".into(), None, None, json!({}), json!({}), "user", None)
        .is_err());
    let id = create(&svc, 1, None);
    let state = svc
        .execute(
            &id,
            Command::OpenInbox { kind: "question".into(), blocking: true, payload: json!({"question": "?"}) },
            "kernel",
            None,
        )
        .unwrap();
    let item = state.inbox[0].id.clone();
    assert_eq!(state.blocking_inbox(), 1);
    let state = svc.execute(&id, Command::AnswerInbox { item_id: item, answer: json!("yes") }, "user", None).unwrap();
    assert_eq!(state.blocking_inbox(), 0);
    assert_eq!(state.inbox[0].answer, Some(json!("yes")));
}

#[test]
fn api_advise_and_list_and_bad_project() {
    let forge = test_forge();
    let advice = api::dispatch(&forge, "/mission/advise", &json!({"objective": "修复登录失败"})).unwrap();
    assert_eq!(advice["advice"]["pipeline"], "bugfix");
    let list = api::dispatch(&forge, "/mission/list", &json!({})).unwrap();
    assert_eq!(list["missions"].as_array().unwrap().len(), 0);
    let err = api::dispatch(&forge, "/mission/create", &json!({"projectId": "missing", "objective": "x"})).unwrap_err();
    assert!(err.contains("project not found"));
}

#[test]
fn api_create_detail_start_events_cancel_archive() {
    let forge = test_forge();
    let project = forge_domain::Project {
        id: forge_domain::ProjectId::from("proj-1"),
        name: "demo".into(),
        root: "/tmp/demo".into(),
        created_at: 1,
        updated_at: 1,
    };
    forge.storage.upsert_project(&project).unwrap();
    let created = api::dispatch(
        &forge,
        "/mission/create",
        &json!({"projectId": "proj-1", "objective": "修复登录失败", "pipeline": "bugfix", "autonomy": 1, "idemKey": "k1"}),
    )
    .unwrap();
    let id = created["mission"]["id"].as_str().unwrap().to_string();
    assert_eq!(created["mission"]["status"], "draft");
    assert_eq!(created["mission"]["pipeline"], "bugfix");

    let started = api::dispatch(&forge, "/mission/start", &json!({"id": id, "idemKey": "k2"})).unwrap();
    assert_eq!(started["mission"]["status"], "running");
    assert_eq!(started["mission"]["stages"][0]["status"], "running");

    let detail = api::dispatch(&forge, "/mission/detail", &json!({"id": id})).unwrap();
    assert_eq!(detail["mission"]["activeStageId"], "bugfix:repro");

    let events = api::dispatch(&forge, "/mission/events", &json!({"id": id, "since": 0})).unwrap();
    assert_eq!(events["events"].as_array().unwrap().len(), 3);

    let list = api::dispatch(&forge, "/mission/list", &json!({"projectId": "proj-1"})).unwrap();
    assert_eq!(list["missions"].as_array().unwrap().len(), 1);

    let cancelled = api::dispatch(&forge, "/mission/cancel", &json!({"id": id})).unwrap();
    assert_eq!(cancelled["mission"]["status"], "cancelled");
    api::dispatch(&forge, "/mission/archive", &json!({"id": id})).unwrap();
    let list = api::dispatch(&forge, "/mission/list", &json!({})).unwrap();
    assert_eq!(list["missions"].as_array().unwrap().len(), 0);
}

#[test]
fn reducer_is_deterministic_on_repeated_replay() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let events = svc.events(&id, 0).unwrap();
    let parsed: Vec<_> = events
        .iter()
        .map(|e| (e.seq, e.ts, serde_json::from_value(e.payload.clone()).unwrap()))
        .collect();
    let a = replay(MissionState { id: id.clone(), ..MissionState::default() }, parsed.clone());
    let b = replay(MissionState { id: id.clone(), ..MissionState::default() }, parsed);
    assert_eq!(a, b);
    let mut direct = MissionState { id: id.clone(), ..MissionState::default() };
    for (seq, ts, ev) in events
        .iter()
        .map(|e| (e.seq, e.ts, serde_json::from_value(e.payload.clone()).unwrap()))
    {
        reduce(&mut direct, &ev, seq, ts);
    }
    direct.id = id;
    assert_eq!(a, direct);
}
