use std::sync::Arc;

use forge_application::Forge;
use forge_store::Storage;
use serde_json::{json, Value};

use super::api;
use super::decide::Command;
use super::service::MissionService;
use super::state::{
    reduce, replay, Attention, MissionState, STATUS_DRAFT, STATUS_PAUSED, STATUS_RUNNING,
};

fn test_forge() -> Arc<Forge> {
    Arc::new(Forge::with_storage(Arc::new(
        Storage::open_in_memory().unwrap(),
    )))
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
fn deleted_running_mission_cannot_be_resurrected_by_late_commit() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    let running = svc.execute(&id, Command::Start, "user", None).unwrap();
    assert_eq!(running.status, STATUS_RUNNING);
    let row = forge.storage.mission_get(&id).unwrap().unwrap();

    assert!(forge.storage.mission_delete(&id).unwrap());
    assert!(svc.load_state(&id).is_err());
    assert!(svc
        .execute(&id, Command::Pause { reason: None }, "user", None)
        .is_err());

    // Late in-flight commit, snapshot or trace writes must not recreate the deleted mission.
    assert!(forge
        .storage
        .mission_commit_existing(&row, &[], &super::service::projections_from_state(&running))
        .is_err());
    forge
        .storage
        .mission_save_snapshot(&id, running.last_seq, "{}")
        .unwrap();
    forge
        .storage
        .mission_trace_append(&id, "attempt-x", 1, "status", None, "late")
        .unwrap();

    assert!(forge.storage.mission_get(&id).unwrap().is_none());
    assert!(forge
        .storage
        .mission_load_events(&id, 0)
        .unwrap()
        .is_empty());
    assert!(forge
        .storage
        .mission_trace_list(&id, 0, 10)
        .unwrap()
        .is_empty());
    assert!(svc.state(&id).is_err());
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
    assert_eq!(state.stages[0].status, "gating");
    let state = svc
        .execute(&id, Command::Pause { reason: None }, "user", None)
        .unwrap();
    assert_eq!(state.status, STATUS_PAUSED);
    assert_eq!(state.pause_reason.as_deref(), Some("user"));
    let state = svc.execute(&id, Command::Resume, "user", None).unwrap();
    assert_eq!(state.status, STATUS_RUNNING);
    let state = svc
        .execute(
            &id,
            Command::Cancel {
                reason: Some("stop".into()),
            },
            "user",
            None,
        )
        .unwrap();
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
            "stage.gating",
            "gate.opened",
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
    assert!(svc
        .execute(&id, Command::Pause { reason: None }, "user", None)
        .is_err());
    assert!(svc.execute(&id, Command::Resume, "user", None).is_err());
    svc.execute(&id, Command::Start, "user", None).unwrap();
    assert!(svc.execute(&id, Command::Start, "user", None).is_err());
    svc.execute(&id, Command::Cancel { reason: None }, "user", None)
        .unwrap();
    assert!(svc
        .execute(&id, Command::Cancel { reason: None }, "user", None)
        .is_err());
    let resumed = svc.execute(&id, Command::Resume, "user", None).unwrap();
    assert_eq!(resumed.status, STATUS_RUNNING);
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

    svc.execute(&first.id, Command::Start, "user", Some("idem-start"))
        .unwrap();
    let after_first = svc.events(&first.id, 0).unwrap().len();
    svc.execute(&first.id, Command::Start, "user", Some("idem-start"))
        .unwrap();
    assert_eq!(svc.events(&first.id, 0).unwrap().len(), after_first);

    let other = create(&svc, 1, None);
    assert!(svc
        .execute(&other, Command::Start, "user", Some("idem-start"))
        .is_err());
}

#[test]
fn replay_from_events_matches_incremental_state() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(&id, Command::Start, "user", None).unwrap();
    svc.execute(
        &id,
        Command::Pause {
            reason: Some("check".into()),
        },
        "user",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Resume, "user", None).unwrap();
    let state = svc.load_state(&id).unwrap();
    let events = svc.events(&id, 0).unwrap();
    let parsed: Vec<(i64, i64, super::events::MissionEvent)> = events
        .iter()
        .map(|e| {
            (
                e.seq,
                e.ts,
                serde_json::from_value(e.payload.clone()).unwrap(),
            )
        })
        .collect();
    let rebuilt = replay(
        MissionState {
            id: id.clone(),
            ..MissionState::default()
        },
        parsed,
    );
    assert_eq!(state, rebuilt);
}

fn recover_expired(forge: &Arc<Forge>, id: &str) {
    let lease = forge.storage.acquire_mission_lease(id, 1).unwrap().unwrap();
    let old_row = forge.storage.mission_get(id).unwrap().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3));
    assert!(!forge.storage.renew_mission_lease(&lease, 60_000).unwrap());
    assert!(forge
        .storage
        .mission_recovery_ids(false)
        .unwrap()
        .contains(&id.to_string()));
    let _owner = MissionService::claim(forge, id).unwrap();
    assert!(forge
        .storage
        .mission_commit_owned(&old_row, &[], &lease)
        .is_err());
    assert!(!forge.storage.release_mission_lease(&lease).unwrap());
}

#[test]
fn active_execution_is_exclusive_and_remote_pause_fences_its_workers() {
    let dir = std::env::temp_dir().join(format!("forge-lease-{}", forge_domain::LeaseId::new()));
    let first = Arc::new(Forge::open(&dir).unwrap());
    let second = Arc::new(Forge::open(&dir).unwrap());
    let ui = MissionService::new(&first);
    let remote = MissionService::new(&second);
    let id = create(&ui, 2, None);
    let started = ui.execute(&id, Command::Start, "user", None).unwrap();
    let old = MissionService::claim(&first, &id).unwrap().unwrap();
    assert!(old.renew().unwrap());
    assert!(second
        .storage
        .mission_recovery_ids(true)
        .unwrap()
        .is_empty());
    assert!(MissionService::claim(&second, &id).unwrap().is_none());
    assert_eq!(remote.state(&id).unwrap(), started);
    ui.invalidate_cache(&id);
    assert_eq!(
        ui.detail_if_changed(&id, Some(started.last_seq)).unwrap()["changed"],
        false
    );

    remote
        .execute(&id, Command::Pause { reason: None }, "user", None)
        .unwrap();
    let stale = forge_store::NewMissionEvent {
        ts: super::now_ms(),
        actor: "stale".into(),
        event_type: "stale".into(),
        payload: json!({}),
        causation: Some(started.last_seq),
        correlation: None,
        idem_key: None,
    };
    let row = super::service::row_from_state(&started, None);
    assert!(matches!(
        first
            .storage
            .mission_commit_existing(&row, &[stale], &Default::default()),
        Err(forge_store::StorageError::MissionConflict(_))
    ));
    assert_eq!(ui.state(&id).unwrap().status, STATUS_PAUSED);
    assert_eq!(
        ui.detail_if_changed(&id, Some(started.last_seq)).unwrap()["status"],
        STATUS_PAUSED
    );
    let resumed = remote.execute(&id, Command::Resume, "user", None).unwrap();
    let new = MissionService::claim(&second, &id).unwrap().unwrap();
    assert!(!old.renew().unwrap());
    assert!(old
        .execute(&id, Command::Cancel { reason: None }, "runner", None)
        .is_err());
    drop(old);
    assert!(new.renew().unwrap());
    assert_eq!(new.state(&id).unwrap(), resumed);
    drop(new);
    assert!(MissionService::claim(&first, &id).unwrap().is_some());
    drop((ui, remote, first, second));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn crash_recovery_only_requeues_inflight_attempts_and_keeps_idle_missions() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let idle = create(&svc, 1, None);
    svc.execute(&idle, Command::Start, "user", None).unwrap();
    recover_expired(&forge, &idle);
    assert_eq!(svc.load_state(&idle).unwrap().status, STATUS_RUNNING);

    let active = create(&svc, 2, None);
    let task = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    svc.execute(
        &active,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![task],
        },
        "user",
        None,
    )
    .unwrap();
    svc.execute(&active, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &active, "plan_approval");
    let before = svc.load_state(&active).unwrap();
    assert!(before.attempts.iter().any(|a| a.status == "queued"));

    recover_expired(&forge, &active);
    let after = svc.load_state(&active).unwrap();
    assert_eq!(after.status, STATUS_RUNNING);
    assert_eq!(after.attempts[0].status, "aborted");
    assert_eq!(after.attempts.len(), 2);
    assert_eq!(after.attempts[1].status, "queued");
    assert_eq!(after.tasks[0].status, "running");
    assert_eq!(after.budget_ledger.reserved_tokens, 1000);
    let types: Vec<String> = svc
        .events(&active, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.event_type)
        .collect();
    assert!(types.contains(&"attempt.aborted".to_string()));
    assert!(types.contains(&"mission.paused".to_string()));
    assert!(types.contains(&"mission.resumed".to_string()));
}

#[test]
fn snapshots_at_interval_replay_identically() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(&id, Command::Start, "user", None).unwrap();
    for _ in 0..100 {
        svc.execute(&id, Command::Pause { reason: None }, "user", None)
            .unwrap();
        svc.execute(&id, Command::Resume, "user", None).unwrap();
    }
    let events = svc.events(&id, 0).unwrap();
    assert!(events.len() >= 200);
    let snap = forge.storage.mission_latest_snapshot(&id).unwrap();
    assert!(snap.is_some());
    let state = svc.load_state(&id).unwrap();
    let parsed: Vec<_> = events
        .iter()
        .map(|e| {
            (
                e.seq,
                e.ts,
                serde_json::from_value(e.payload.clone()).unwrap(),
            )
        })
        .collect();
    let full = replay(
        MissionState {
            id: id.clone(),
            ..MissionState::default()
        },
        parsed,
    );
    assert_eq!(state, full);
}

#[test]
fn w3_plan_lint_failure_skips_review_and_fails_mission() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    let tasks = vec![task_card("T1", &[], &[], est(1000, 0.1))];
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks,
        },
        "kernel",
        None,
    )
    .unwrap();
    let state = svc.execute(&id, Command::Start, "user", None).unwrap();
    assert_eq!(state.status, "failed");
    assert_eq!(state.stages[0].status, "failed");
    assert_eq!(
        state.gates.len(),
        1,
        "must not open architect_review after plan_lint failure"
    );
    let gate = &state.gates[0];
    assert_eq!(gate.name, "plan_lint");
    assert_eq!(gate.status, "failed");
    assert_eq!(gate.result["errors"][0]["code"], "PL009");
    assert!(state.inbox.is_empty());
}

#[test]
fn w3_plan_gates_order_review_skip_and_human_approval() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    let tasks = vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))];
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks,
        },
        "kernel",
        None,
    )
    .unwrap();
    let state = svc.execute(&id, Command::Start, "user", None).unwrap();
    assert_eq!(state.stages[0].status, "gating");
    let names: Vec<(&str, &str)> = state
        .gates
        .iter()
        .map(|g| (g.name.as_str(), g.status.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("plan_lint", "passed"),
            ("architect_review", "skipped"),
            ("plan_approval", "waiting_human")
        ]
    );
    assert_eq!(
        state.attempts.len(),
        0,
        "workers must not start before plan approval"
    );
    assert_eq!(state.inbox.len(), 1);
    assert!(state.inbox[0].blocking);
    let inbox_id = state.inbox[0].id.clone();

    let approved = api::dispatch(
        &forge,
        "/mission/inbox/answer",
        &json!({"id": id, "inboxId": inbox_id, "decision": "pass"}),
    )
    .unwrap();
    let m = &approved["mission"];
    assert_eq!(m["stages"][0]["status"], "passed");
    assert_eq!(m["stages"][1]["status"], "gating");
    assert_eq!(m["inbox"][0]["status"], "answered");
    assert_eq!(m["attempts"][0]["id"], "T1-a1");
    assert_eq!(m["attempts"][0]["status"], "queued");
}

#[test]
fn w3_judge_review_branches() {
    use super::judge::{judge_review, ReviewEscalation, ReviewFinding, ReviewInput, Verdict};
    let base = ReviewInput {
        checks_completed: vec!["cards".into(), "contracts".into(), "scope".into()],
        findings: vec![],
        escalations: vec![],
    };
    assert_eq!(
        judge_review(&base, &["cards", "contracts", "scope"]),
        Verdict::Approve
    );
    let invalid = ReviewInput {
        checks_completed: vec!["cards".into()],
        findings: vec![ReviewFinding {
            severity: "fatal".into(),
            status: "open".into(),
            message: "x".into(),
        }],
        escalations: vec![],
    };
    assert!(matches!(
        judge_review(&invalid, &["cards"]),
        Verdict::Invalid(_)
    ));
    let incomplete = ReviewInput {
        checks_completed: vec!["cards".into()],
        ..base.clone()
    };
    assert_eq!(
        judge_review(&incomplete, &["cards", "contracts", "scope"]),
        Verdict::Incomplete(vec!["contracts".into(), "scope".into()])
    );
    let escalated = ReviewInput {
        escalations: vec![ReviewEscalation {
            blocking: true,
            message: "need human".into(),
        }],
        ..base.clone()
    };
    assert_eq!(
        judge_review(&escalated, &["cards", "contracts", "scope"]),
        Verdict::WaitingHuman
    );
    let revise = ReviewInput {
        findings: vec![ReviewFinding {
            severity: "blocker".into(),
            status: "open".into(),
            message: "missing error handling".into(),
        }],
        ..base.clone()
    };
    assert_eq!(
        judge_review(&revise, &["cards", "contracts", "scope"]),
        Verdict::Revise(vec!["missing error handling".into()])
    );
    let waived = ReviewInput {
        findings: vec![ReviewFinding {
            severity: "blocker".into(),
            status: "waived".into(),
            message: "ok".into(),
        }],
        ..base
    };
    assert_eq!(
        judge_review(&waived, &["cards", "contracts", "scope"]),
        Verdict::Approve
    );
}

#[test]
fn w3_review_gate_submit_verdicts() {
    use super::judge::{ReviewEscalation, ReviewFinding, ReviewInput};
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    // Approve path
    let id = create(&svc, 1, None);
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![medium_task("T1", &[], &["src/a/**"])],
        },
        "kernel",
        None,
    )
    .unwrap();
    let state = svc.execute(&id, Command::Start, "user", None).unwrap();
    let review_gate = state
        .gates
        .iter()
        .find(|g| g.name == "architect_review")
        .unwrap()
        .clone();
    assert_eq!(review_gate.status, "waiting_review");
    let missing = svc.execute(
        &id,
        Command::SubmitReview {
            gate_id: review_gate.id.clone(),
            review: ReviewInput {
                checks_completed: vec!["cards".into()],
                ..Default::default()
            },
            decided_by: "arch".into(),
        },
        "arch",
        None,
    );
    assert!(missing.unwrap_err().contains("incomplete"));
    let waiting = svc
        .execute(
            &id,
            Command::SubmitReview {
                gate_id: review_gate.id.clone(),
                review: ReviewInput {
                    checks_completed: vec!["cards".into(), "contracts".into(), "scope".into()],
                    findings: vec![],
                    escalations: vec![ReviewEscalation {
                        blocking: true,
                        message: "contract ambiguous".into(),
                    }],
                },
                decided_by: "arch".into(),
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(
        waiting
            .gates
            .iter()
            .find(|g| g.name == "architect_review")
            .unwrap()
            .status,
        "waiting_human"
    );
    assert_eq!(waiting.inbox.len(), 1);
    // Human answers the escalated review through standard Inbox answer -> DecideGate.
    let inbox_id = waiting.inbox[0].id.clone();
    api::dispatch(
        svc.forge(),
        "/mission/inbox/answer",
        &json!({"id": id, "inboxId": inbox_id, "decision": "pass"}),
    )
    .unwrap();
    let approved = svc.state(&id).unwrap();
    assert_eq!(
        approved
            .gates
            .iter()
            .find(|g| g.name == "architect_review")
            .unwrap()
            .status,
        "passed"
    );
    assert_eq!(
        approved
            .inbox
            .iter()
            .find(|i| i.id == inbox_id)
            .map(|i| i.status.as_str()),
        Some("answered")
    );
    let plan_gate = approved
        .gates
        .iter()
        .find(|g| g.name == "plan_approval")
        .unwrap();
    assert_eq!(plan_gate.status, "waiting_human");

    // Warning findings (non-blocking) still approve the review gate.
    let idw = create(&svc, 1, None);
    svc.execute(
        &idw,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![medium_task("T1", &[], &["src/a/**"])],
        },
        "kernel",
        None,
    )
    .unwrap();
    let stw = svc.execute(&idw, Command::Start, "user", None).unwrap();
    let rgw = stw
        .gates
        .iter()
        .find(|g| g.name == "architect_review")
        .unwrap()
        .id
        .clone();
    let warned = svc
        .execute(
            &idw,
            Command::SubmitReview {
                gate_id: rgw,
                review: ReviewInput {
                    checks_completed: vec!["cards".into(), "contracts".into(), "scope".into()],
                    findings: vec![ReviewFinding {
                        severity: "warning".into(),
                        status: "open".into(),
                        message: "note".into(),
                    }],
                    escalations: vec![],
                },
                decided_by: "arch".into(),
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(
        warned
            .gates
            .iter()
            .find(|g| g.name == "architect_review")
            .unwrap()
            .status,
        "passed"
    );

    // Revise path fails mission
    let id2 = create(&svc, 1, None);
    svc.execute(
        &id2,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![medium_task("T1", &[], &["src/a/**"])],
        },
        "kernel",
        None,
    )
    .unwrap();
    let st2 = svc.execute(&id2, Command::Start, "user", None).unwrap();
    let rg2 = st2
        .gates
        .iter()
        .find(|g| g.name == "architect_review")
        .unwrap()
        .clone();
    let revised = svc
        .execute(
            &id2,
            Command::SubmitReview {
                gate_id: rg2.id,
                review: ReviewInput {
                    checks_completed: vec!["cards".into(), "contracts".into(), "scope".into()],
                    findings: vec![ReviewFinding {
                        severity: "blocker".into(),
                        status: "open".into(),
                        message: "bad contract".into(),
                    }],
                    escalations: vec![],
                },
                decided_by: "arch".into(),
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(revised.status, "failed");
    assert_eq!(
        revised
            .gates
            .iter()
            .find(|g| g.name == "architect_review")
            .unwrap()
            .status,
        "failed"
    );
}

#[test]
fn w3_full_flow_plan_implement_verify_acceptance_completes_mission() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    let state = svc.execute(&id, Command::Start, "user", None).unwrap();
    assert_eq!(
        state
            .gates
            .iter()
            .find(|g| g.name == "plan_approval")
            .unwrap()
            .status,
        "waiting_human"
    );
    let after_plan = pass_gate(&svc, &id, "plan_approval");
    assert_eq!(after_plan.stages[0].status, "passed");
    assert_eq!(after_plan.stages[1].kind, "implement");
    let attempt_id = after_plan.attempts[0].id.clone();
    let after_t1 = settle_attempt(&svc, &id, &attempt_id, &["src/a/x.rs"]);
    assert_eq!(after_t1.stages[1].status, "passed");
    let verify_stage = after_t1.stages.iter().find(|s| s.kind == "verify").unwrap();
    assert_eq!(verify_stage.status, "gating");
    let acceptance = after_t1
        .gates
        .iter()
        .find(|g| g.name == "acceptance")
        .unwrap();
    assert_eq!(acceptance.status, "waiting_human");
    assert_eq!(after_t1.status, STATUS_RUNNING);
    let final_state = pass_gate(&svc, &id, "acceptance");
    assert_eq!(final_state.status, "completed");
    assert!(
        final_state.stages.iter().all(|s| s.status == "passed"),
        "stages: {:?}",
        final_state
            .stages
            .iter()
            .map(|s| (&s.kind, &s.status))
            .collect::<Vec<_>>()
    );
    assert_eq!(final_state.tasks[0].status, "merged");
    assert_eq!(final_state.attempts[0].status, "accepted");
    assert!(final_state.inbox.iter().all(|i| i.status == "answered"));
}

#[test]
fn inbox_answer_and_validation() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    assert!(svc
        .create(
            "proj-1".into(),
            "".into(),
            "  ".into(),
            None,
            None,
            json!({}),
            json!({}),
            "user",
            None
        )
        .is_err());
    assert!(svc
        .create(
            "proj-1".into(),
            "".into(),
            "x".into(),
            Some("nope".into()),
            None,
            json!({}),
            json!({}),
            "user",
            None
        )
        .is_err());
    assert!(svc
        .create(
            "".into(),
            "".into(),
            "x".into(),
            None,
            None,
            json!({}),
            json!({}),
            "user",
            None
        )
        .is_err());
    let id = create(&svc, 1, None);
    let state = svc
        .execute(
            &id,
            Command::OpenInbox {
                kind: "question".into(),
                blocking: true,
                payload: json!({"question": "?"}),
            },
            "kernel",
            None,
        )
        .unwrap();
    let item = state.inbox[0].id.clone();
    assert_eq!(state.blocking_inbox(), 1);
    let state = svc
        .execute(
            &id,
            Command::AnswerInbox {
                item_id: item,
                answer: json!("yes"),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(state.blocking_inbox(), 0);
    assert_eq!(state.inbox[0].answer, Some(json!("yes")));
}

#[test]
fn api_advise_and_list_and_bad_project() {
    let forge = test_forge();
    let advice = api::dispatch(
        &forge,
        "/mission/advise",
        &json!({"objective": "修复登录失败"}),
    )
    .unwrap();
    assert_eq!(advice["advice"]["pipeline"], "bugfix");
    let list = api::dispatch(&forge, "/mission/list", &json!({})).unwrap();
    assert_eq!(list["missions"].as_array().unwrap().len(), 0);
    let err = api::dispatch(
        &forge,
        "/mission/create",
        &json!({"projectId": "missing", "objective": "x"}),
    )
    .unwrap_err();
    assert!(err.contains("project not found"));
}

fn register_test_project(forge: &Forge) {
    let project = forge_domain::Project {
        id: forge_domain::ProjectId::from("proj-1"),
        name: "demo".into(),
        root: std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        created_at: 1,
        updated_at: 1,
    };
    forge.storage.register_project(&project, None).unwrap();
}

#[test]
fn api_create_detail_start_events_cancel_archive() {
    let forge = test_forge();
    register_test_project(&forge);
    let created = api::dispatch(
        &forge,
        "/mission/create",
        &json!({"projectId": "proj-1", "objective": "修复登录失败", "pipeline": "bugfix", "autonomy": 1, "idemKey": "k1"}),
    )
    .unwrap();
    let id = created["mission"]["id"].as_str().unwrap().to_string();
    assert_eq!(created["mission"]["status"], "running");
    assert_eq!(created["mission"]["pipeline"], "bugfix");
    // Gates reconcile in the same commit: the gateless first stage is already done.
    assert_eq!(created["mission"]["stages"][0]["status"], "passed");

    let detail = api::dispatch(&forge, "/mission/detail", &json!({"id": id})).unwrap();
    assert_eq!(detail["mission"]["activeStageId"], "bugfix:plan");

    let events = api::dispatch(&forge, "/mission/events", &json!({"id": id, "since": 0})).unwrap();
    assert!(events["events"].as_array().unwrap().len() >= 5);

    let list = api::dispatch(&forge, "/mission/list", &json!({"projectId": "proj-1"})).unwrap();
    assert_eq!(list["missions"].as_array().unwrap().len(), 1);

    let cancelled = api::dispatch(&forge, "/mission/cancel", &json!({"id": id})).unwrap();
    assert_eq!(cancelled["mission"]["status"], "cancelled");
    api::dispatch(&forge, "/mission/archive", &json!({"id": id})).unwrap();
    let list = api::dispatch(&forge, "/mission/list", &json!({})).unwrap();
    assert_eq!(list["missions"].as_array().unwrap().len(), 0);
}

#[test]
fn every_pipeline_plans_tasks_before_implementing() {
    // Only a `plan` stage produces tasks; without one, `implement` waits on `tasks_merged` forever.
    for name in crate::pipeline::PIPELINES {
        let kinds: Vec<String> = crate::pipeline::stages(name)
            .into_iter()
            .map(|s| s.kind)
            .collect();
        let at = |kind: &str| kinds.iter().position(|k| k == kind);
        assert!(
            matches!((at("plan"), at("implement")), (Some(plan), Some(implement)) if plan < implement),
            "{name}: {kinds:?}"
        );
    }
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
        .map(|e| {
            (
                e.seq,
                e.ts,
                serde_json::from_value(e.payload.clone()).unwrap(),
            )
        })
        .collect();
    let a = replay(
        MissionState {
            id: id.clone(),
            ..MissionState::default()
        },
        parsed.clone(),
    );
    let b = replay(
        MissionState {
            id: id.clone(),
            ..MissionState::default()
        },
        parsed,
    );
    assert_eq!(a, b);
    let mut direct = MissionState {
        id: id.clone(),
        ..MissionState::default()
    };
    for (seq, ts, ev) in events.iter().map(|e| {
        (
            e.seq,
            e.ts,
            serde_json::from_value(e.payload.clone()).unwrap(),
        )
    }) {
        reduce(&mut direct, &ev, seq, ts);
    }
    direct.id = id;
    assert_eq!(a, direct);
}

fn task_card(
    id: &str,
    deps: &[&str],
    scope: &[&str],
    est: serde_json::Value,
) -> super::events::TaskCard {
    serde_json::from_value(json!({
        "id": id,
        "objective": format!("task {id}"),
        "dependsOn": deps,
        "writeScope": scope,
        "est": est,
    }))
    .unwrap()
}

fn est(tokens: i64, cost: f64) -> serde_json::Value {
    json!({ "tokens": tokens, "costUsd": cost })
}

fn assert_bounds(state: &MissionState, max: usize) {
    let active_tasks = state
        .tasks
        .iter()
        .filter(|t| t.status == "running" || t.status == "verifying")
        .count();
    let active_attempts = state
        .attempts
        .iter()
        .filter(|a| a.status == "queued" || a.status == "running")
        .count();
    assert!(
        active_tasks <= max,
        "active tasks {active_tasks} > max {max}"
    );
    assert!(
        active_attempts <= max,
        "active attempts {active_attempts} > max {max}"
    );
}

fn settle_attempt(
    svc: &MissionService,
    id: &str,
    attempt_id: &str,
    files: &[&str],
) -> MissionState {
    let files: Vec<String> = files.iter().map(|s| s.to_string()).collect();
    svc.execute(
        id,
        Command::StartAttempt {
            attempt_id: attempt_id.into(),
            run_id: Some("run-x".into()),
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let state = svc
        .execute(
            id,
            Command::SubmitAttempt {
                attempt_id: attempt_id.into(),
                changed_files: files,
                summary: "done".into(),
                tokens: 1000,
                cost_usd: 0.1,
            },
            "worker",
            None,
        )
        .unwrap();
    svc.execute(
        id,
        Command::AcceptAttempt {
            attempt_id: attempt_id.into(),
        },
        "kernel",
        None,
    )
    .unwrap_or(state)
}

fn pass_gate(svc: &MissionService, id: &str, name: &str) -> MissionState {
    let st = svc.state(id).unwrap();
    let gate = st
        .gates
        .iter()
        .find(|g| g.status == "waiting_human" && g.name == name)
        .unwrap_or_else(|| {
            panic!(
                "no waiting_human gate {name}: {:?}",
                st.gates
                    .iter()
                    .map(|g| (&g.name, &g.status))
                    .collect::<Vec<_>>()
            )
        })
        .clone();
    svc.execute(
        id,
        Command::DecideGate {
            gate_id: gate.id,
            decision: "pass".into(),
            result: None,
            decided_by: "tester".into(),
        },
        "tester",
        None,
    )
    .unwrap()
}

fn medium_task(id: &str, deps: &[&str], scope: &[&str]) -> super::events::TaskCard {
    serde_json::from_value(json!({
        "id": id,
        "objective": format!("task {id}"),
        "dependsOn": deps,
        "writeScope": scope,
        "risk": "medium",
        "verifyLevel": 2,
        "est": est(1000, 0.1),
    }))
    .unwrap()
}

#[test]
fn w2_scheduler_bounds_parallelism_and_unlocks_dependents() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "并行重构".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 2}),
            json!({"maxTokens": 100000}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id.clone();
    let tasks = vec![
        task_card("T1", &[], &["src/a/**"], est(1000, 0.1)),
        task_card("T2", &[], &["src/b/**"], est(1000, 0.1)),
        task_card("T3", &["T1"], &["src/c/**"], est(1000, 0.1)),
        task_card("T4", &["T2"], &["src/d/**"], est(1000, 0.1)),
        task_card("T5", &["T3", "T4"], &["src/e/**"], est(1000, 0.1)),
    ];
    let state = svc
        .execute(
            &id,
            Command::AddTasks {
                plan_version: 1,
                tasks,
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(state.tasks.len(), 5);
    assert_eq!(state.tasks[0].status, "ready");
    assert_eq!(state.tasks[2].status, "blocked");
    // Draft missions do not dispatch workers yet.
    assert_eq!(state.attempts.len(), 0);

    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    let state = svc.state(&id).unwrap();
    assert_bounds(&state, 2);
    let queued: Vec<&str> = state
        .attempts
        .iter()
        .filter(|a| a.status == "queued")
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(queued.len(), 2, "queued: {queued:?}");
    assert!(queued.contains(&"T1-a1") && queued.contains(&"T2-a1"));
    assert_eq!(state.budget_ledger.reserved_tokens, 2000);
    assert_eq!(
        state.budget_ledger.reserved_cost_usd.to_bits(),
        0.2f64.to_bits()
    );

    // T1 submits in scope, then accepts; T3 unlocks while T2 is still running.
    let after_t1 = settle_attempt(&svc, &id, "T1-a1", &["src/a/x.rs"]);
    assert_eq!(after_t1.tasks[0].status, "merged");
    assert_eq!(after_t1.budget_ledger.spent_tokens, 1000);
    assert_eq!(after_t1.budget_ledger.reserved_tokens, 2000);
    assert_eq!(
        after_t1
            .attempts
            .iter()
            .filter(|a| a.status == "queued")
            .count(),
        2
    );
    assert_bounds(&after_t1, 2);
    let after_t1 = svc
        .execute(
            &id,
            Command::SubmitAttempt {
                attempt_id: "T1-a1".into(),
                changed_files: vec!["src/a/x.rs".into()],
                summary: "ok".into(),
                tokens: 1000,
                cost_usd: 0.1,
            },
            "worker",
            None,
        )
        .unwrap_err();
    assert!(
        after_t1.contains("submitted")
            || after_t1.contains("rejected")
            || after_t1.contains("expected")
    );

    // T2 finishes; T4 unlocks. Then T3, T4 finish and T5 unlocks.
    let after_t2 = settle_attempt(&svc, &id, "T2-a1", &["src/b/x.rs"]);
    assert_eq!(after_t2.tasks[1].status, "merged");
    assert!(after_t2.tasks[3].status == "running");
    assert_bounds(&after_t2, 2);
    let _ = settle_attempt(&svc, &id, "T3-a1", &["src/c/x.rs"]);
    let after_t4 = settle_attempt(&svc, &id, "T4-a1", &["src/d/x.rs"]);
    assert_eq!(after_t4.tasks[3].status, "merged");
    assert!(after_t4.tasks[4].status == "running");
    let final_state = settle_attempt(&svc, &id, "T5-a1", &["src/e/x.rs"]);
    assert!(final_state.tasks.iter().all(|t| t.status == "merged"));
    assert!(final_state.attempts.iter().all(|a| a.status == "accepted"));
    assert_eq!(final_state.budget_ledger.reserved_tokens, 0);
    assert_eq!(final_state.budget_ledger.spent_tokens, 5000);
    let events = svc.events(&id, 0).unwrap();
    let ready_count = events
        .iter()
        .filter(|e| e.event_type == "task.ready")
        .count();
    assert_eq!(ready_count, 3);
    let merged_count = events
        .iter()
        .filter(|e| e.event_type == "task.merged")
        .count();
    assert_eq!(merged_count, 5);
}

#[test]
fn w2_out_of_scope_and_locked_changes_fail_attempts_without_merge() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "越界校验".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 1}),
            json!({"maxTokens": 100000}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id.clone();
    let tasks = vec![
        task_card("T1", &[], &["src/a/**"], est(1000, 0.1)),
        task_card("T2", &[], &["src/b/**"], est(1000, 0.1)),
        task_card("T3", &["T1"], &["src/c/**"], est(1000, 0.1)),
    ];
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks,
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    let state = svc.state(&id).unwrap();
    assert_eq!(state.attempts.len(), 1);
    assert_eq!(state.attempts[0].id, "T1-a1");

    // T1 writes outside its scope: rejected, task fails, reservation released, T2 gets the slot.
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let state = svc
        .execute(
            &id,
            Command::SubmitAttempt {
                attempt_id: "T1-a1".into(),
                changed_files: vec!["src/evil/x.rs".into()],
                summary: "oops".into(),
                tokens: 1000,
                cost_usd: 0.1,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(state.attempts[0].status, "rejected");
    assert!(state.attempts[0]
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("out of write scope"));
    assert_eq!(state.tasks[0].status, "failed");
    assert_eq!(state.tasks[2].status, "blocked");
    assert_eq!(state.budget_ledger.reserved_tokens, 1000);
    assert_eq!(state.budget_ledger.spent_tokens, 0);

    // T2 was scheduled by reconcile; submitting a locked path fails the same way.
    let t2 = state
        .attempts
        .iter()
        .find(|a| a.task_id.as_deref() == Some("T2"))
        .unwrap()
        .id
        .clone();
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: t2.clone(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let state = svc
        .execute(
            &id,
            Command::SubmitAttempt {
                attempt_id: t2,
                changed_files: vec![".git/config".into()],
                summary: "drop".into(),
                tokens: 1000,
                cost_usd: 0.1,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(state.tasks[1].status, "failed");
    assert!(state.attempts.iter().all(|a| a.status == "rejected"));
    assert_eq!(state.budget_ledger.reserved_tokens, 0);
    assert_eq!(state.tasks[2].status, "blocked");
}

#[test]
fn w2_budget_limits_dispatch() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "预算限制".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 3}),
            json!({"maxCostUsd": 1.0}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id.clone();
    let tasks = vec![
        task_card("T1", &[], &["src/a/**"], est(1000, 0.8)),
        task_card("T2", &[], &["src/b/**"], est(1000, 0.8)),
    ];
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks,
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    let state = svc.state(&id).unwrap();
    assert_eq!(state.attempts.len(), 1, "only one task fits the budget");
    assert_eq!(state.tasks[0].status, "running");
    assert_eq!(state.tasks[1].status, "ready");
    // Failed attempt releases reservation; the other task still exceeds the remaining budget.
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let state = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "boom".into(),
                infra: false,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(state.tasks[0].status, "failed");
    // Releasing T1's reservation lets T2 (0.8 <= max 1.0) schedule.
    assert_eq!(state.tasks[1].status, "running");
    assert_eq!(state.attempts.len(), 2);
    assert_eq!(state.budget_ledger.reserved_cost_usd, 0.8);
}

#[test]
fn w2_api_add_tasks_and_attempt_flow() {
    let forge = test_forge();
    register_test_project(&forge);
    let created = api::dispatch(
        &forge,
        "/mission/create",
        &json!({
            "projectId": "proj-1",
            "objective": "任务流",
            "policy": {"maxAgents": 1},
            "budget": {"maxTokens": 100000}
        }),
    )
    .unwrap();
    let id = created["mission"]["id"].as_str().unwrap().to_string();
    let task = json!({
        "id": "T1", "objective": "do it", "writeScope": ["src/a/**"], "est": {"tokens": 1000, "costUsd": 0.1}
    });
    api::dispatch(
        &forge,
        "/mission/tasks/add",
        &json!({"id": id, "tasks": [task]}),
    )
    .unwrap();
    let pending = api::dispatch(&forge, "/mission/detail", &json!({"id": id})).unwrap();
    let inbox_id = pending["mission"]["inbox"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    api::dispatch(
        &forge,
        "/mission/inbox/answer",
        &json!({"id": id, "inboxId": inbox_id, "decision": "pass"}),
    )
    .unwrap();
    let detail = api::dispatch(&forge, "/mission/detail", &json!({"id": id})).unwrap();
    assert_eq!(detail["mission"]["tasks"][0]["status"], "running");
    let attempt_id = detail["mission"]["attempts"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    api::dispatch(
        &forge,
        "/mission/attempt/start",
        &json!({"id": id, "attemptId": attempt_id}),
    )
    .unwrap();
    let submitted = api::dispatch(
        &forge,
        "/mission/attempt/submit",
        &json!({"id": id, "attemptId": attempt_id, "changedFiles": ["src/a/x.rs"], "summary": "done", "tokens": 1000, "costUsd": 0.1}),
    )
    .unwrap();
    assert_eq!(submitted["mission"]["tasks"][0]["status"], "verifying");
    let accepted = api::dispatch(
        &forge,
        "/mission/attempt/accept",
        &json!({"id": id, "attemptId": attempt_id}),
    )
    .unwrap();
    assert_eq!(accepted["mission"]["tasks"][0]["status"], "merged");
    assert_eq!(accepted["mission"]["attempts"][0]["status"], "accepted");
    assert_eq!(accepted["mission"]["budgetLedger"]["spentTokens"], 1000);
}

#[test]
fn w4_steer_takeover_and_handback_on_running_attempt() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: Some("run-1".into()),
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();

    let state = svc
        .execute(
            &id,
            Command::SteerAttempt {
                attempt_id: "T1-a1".into(),
                message: "聚焦错误分支".into(),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(state.attempts[0].steered, vec!["聚焦错误分支".to_string()]);
    assert_eq!(state.attempts[0].status, "running");

    let state = svc
        .execute(
            &id,
            Command::TakeoverStart {
                attempt_id: "T1-a1".into(),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(state.attempts[0].status, "takeover");
    assert!(svc
        .execute(
            &id,
            Command::SteerAttempt {
                attempt_id: "T1-a1".into(),
                message: "x".into()
            },
            "user",
            None
        )
        .is_err());
    assert!(svc
        .execute(
            &id,
            Command::TakeoverStart {
                attempt_id: "T1-a1".into()
            },
            "user",
            None
        )
        .is_err());

    let state = svc
        .execute(
            &id,
            Command::TakeoverEnd {
                attempt_id: "T1-a1".into(),
                summary: Some("手动补充校验".into()),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(state.attempts[0].status, "running");
    assert_eq!(
        state.attempts[0].takeover_summary.as_deref(),
        Some("手动补充校验")
    );
    assert_eq!(
        state.attempts[0].steered.last().map(String::as_str),
        Some("[takeover] 手动补充校验")
    );
    let types: Vec<String> = svc
        .events(&id, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.event_type)
        .collect();
    assert!(types.contains(&"human.steer".to_string()));
    assert!(types.contains(&"human.takeover_started".to_string()));
    assert!(types.contains(&"human.takeover_ended".to_string()));

    let submitted = svc
        .execute(
            &id,
            Command::SubmitAttempt {
                attempt_id: "T1-a1".into(),
                changed_files: vec!["src/a/x.rs".into()],
                summary: "done".into(),
                tokens: 1000,
                cost_usd: 0.1,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(submitted.tasks[0].status, "verifying");
    let settled = svc
        .execute(
            &id,
            Command::AcceptAttempt {
                attempt_id: "T1-a1".into(),
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(settled.tasks[0].status, "merged");
    assert_eq!(settled.attempts[0].status, "accepted");
}

#[test]
fn w4_rollback_to_plan_aborts_attempts_and_reopens_gates() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "回滚".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 2}),
            json!({"maxTokens": 100000}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id.clone();
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let before = svc.state(&id).unwrap();
    assert_eq!(before.budget_ledger.reserved_tokens, 1000);

    let rolled = svc
        .execute(
            &id,
            Command::Rollback {
                target_stage_id: "standard:plan".into(),
                reason: Some("重做计划".into()),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(rolled.status, STATUS_RUNNING);
    assert_eq!(rolled.stages[0].status, "gating");
    assert_eq!(rolled.stages[0].iteration, 1);
    assert_eq!(rolled.stages[1].status, "stale");
    assert!(rolled.tasks.iter().all(|t| t.status == "stale"));
    assert_eq!(rolled.attempts[0].status, "aborted");
    assert_eq!(rolled.budget_ledger.reserved_tokens, 0);
    assert_eq!(rolled.budget_ledger.spent_tokens, 0);
    // reconcile restarts the plan stage; plan_lint waits for fresh tasks.
    let restarted = svc.state(&id).unwrap();
    assert_eq!(restarted.stages[0].status, "gating");
    let fresh_gate = restarted
        .gates
        .iter()
        .find(|g| g.name == "plan_lint" && g.status == "pending")
        .expect("new iteration plan_lint pending");
    assert!(fresh_gate.id.contains(":i1:"));
    assert!(
        restarted
            .gates
            .iter()
            .filter(|g| g.name == "plan_lint" && g.status == "stale")
            .count()
            == 1
    );
    assert!(restarted.attempts.iter().all(|a| a.status != "queued"));

    // Re-add the task (stale id is replaced) and continue from plan.
    let state = svc
        .execute(
            &id,
            Command::AddTasks {
                plan_version: 2,
                tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(state.tasks.len(), 1);
    assert_eq!(state.tasks[0].status, "ready");
    assert_eq!(
        state
            .gates
            .iter()
            .find(|g| g.name == "plan_lint" && g.status == "passed")
            .map(|g| g.id.contains(":i1:")),
        Some(true)
    );
    let after_approval = pass_gate(&svc, &id, "plan_approval");
    assert_eq!(after_approval.stages[1].status, "gating");
    let queued = after_approval
        .attempts
        .iter()
        .find(|a| a.status == "queued")
        .expect("new attempt queued");
    assert_eq!(queued.id, "T1-a2");
    let settled = settle_attempt(&svc, &id, "T1-a2", &["src/a/x.rs"]);
    assert_eq!(settled.tasks[0].status, "merged");
    let verify = settled.stages.iter().find(|s| s.kind == "verify").unwrap();
    assert_eq!(verify.status, "gating");
    assert!(settled.gates.iter().any(|g| g.stage_id == "standard:verify"
        && g.name == "acceptance"
        && g.status == "waiting_human"));
}

#[test]
fn w4_rollback_to_implement_keeps_tasks_and_reopens_verify() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    settle_attempt(&svc, &id, "T1-a1", &["src/a/x.rs"]);
    let state = svc.state(&id).unwrap();
    assert_eq!(state.stages[1].status, "passed");
    assert!(state
        .gates
        .iter()
        .any(|g| g.name == "acceptance" && g.status == "waiting_human"));
    // can't rollback to a non-passed (gating) stage
    assert!(svc
        .execute(
            &id,
            Command::Rollback {
                target_stage_id: "standard:verify".into(),
                reason: None
            },
            "user",
            None
        )
        .is_err());
    let rolled = svc
        .execute(
            &id,
            Command::Rollback {
                target_stage_id: "standard:implement".into(),
                reason: None,
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(rolled.status, STATUS_RUNNING);
    assert_eq!(rolled.stages[1].status, "gating");
    assert_eq!(rolled.stages[1].iteration, 1);
    assert_eq!(rolled.stages[2].status, "stale");
    // tasks were merged during implement (target == implement) -> stale
    assert_eq!(rolled.tasks[0].status, "stale");
    assert!(rolled
        .gates
        .iter()
        .filter(|g| g.stage_id == "standard:verify")
        .all(|g| g.status == "stale"));
    let restarted = svc.state(&id).unwrap();
    assert_eq!(restarted.stages[1].status, "gating");
    assert!(restarted
        .gates
        .iter()
        .any(|g| g.stage_id == "standard:implement"
            && g.id.contains(":i1:")
            && g.status == "pending"));
    assert_eq!(restarted.attempts[0].status, "stale");
}

#[test]
fn w4_api_steer_takeover_handback_and_rollback() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();

    let steered = api::dispatch(
        &forge,
        "/mission/attempt/steer",
        &json!({"id": id, "attemptId": "T1-a1", "message": "先写测试"}),
    )
    .unwrap();
    assert_eq!(steered["mission"]["attempts"][0]["steered"][0], "先写测试");
    let taken = api::dispatch(
        &forge,
        "/mission/attempt/takeover",
        &json!({"id": id, "attemptId": "T1-a1"}),
    )
    .unwrap();
    assert_eq!(taken["mission"]["attempts"][0]["status"], "takeover");
    let back = api::dispatch(
        &forge,
        "/mission/attempt/handback",
        &json!({"id": id, "attemptId": "T1-a1", "summary": "修完"}),
    )
    .unwrap();
    assert_eq!(back["mission"]["attempts"][0]["status"], "running");
    assert_eq!(back["mission"]["attempts"][0]["takeoverSummary"], "修完");
    let rolled = api::dispatch(
        &forge,
        "/mission/rollback",
        &json!({"id": id, "targetStageId": "standard:plan"}),
    )
    .unwrap();
    assert_eq!(rolled["mission"]["status"], "running");
    assert_eq!(rolled["mission"]["stages"][0]["status"], "gating");
    assert_eq!(rolled["mission"]["attempts"][0]["status"], "aborted");
}

fn start_with_tasks(
    svc: &MissionService,
    policy: serde_json::Value,
    tasks: Vec<super::events::TaskCard>,
) -> String {
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "退款对账".into(),
            Some("standard".into()),
            Some(1),
            policy,
            json!({"maxTokens": 1_000_000, "maxCostUsd": 10.0}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id;
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks,
        },
        "planner",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(svc, &id, "plan_approval");
    id
}

#[test]
fn w5_blackboard_version_conflict_and_contract_propagation() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "契约传播".into(),
            Some("standard".into()),
            Some(1),
            json!({}),
            json!({}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id;
    let mut a = task_card("A", &[], &["src/a/**"], est(1000, 0.1));
    a.contracts = json!({"provides": ["RefundService.create"], "consumes": []});
    let mut b = task_card("B", &["A"], &["src/b/**"], est(1000, 0.1));
    b.contracts = json!({"provides": [], "consumes": ["RefundService.create"]});
    let mut c = task_card("C", &[], &["src/c/**"], est(1000, 0.1));
    c.contracts = json!({"provides": [], "consumes": ["RefundService.create"]});
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![a.clone(), b.clone(), c.clone()],
        },
        "planner",
        None,
    )
    .unwrap();

    let v1 = json!({"params": [{"name": "orderId", "type": "string"}], "returns": {"type": "Refund"}, "errors": ["ORDER_NOT_PAID"]});
    let s1 = svc
        .execute(
            &id,
            Command::PostBlackboard {
                kind: "contract".into(),
                key: "RefundService.create".into(),
                value: v1,
                author: "arch".into(),
                evidence: vec![],
                expected_version: None,
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(s1.blackboard.len(), 1);
    assert_eq!(s1.blackboard[0].version, 1);
    assert_eq!(s1.tasks[2].status, "ready");

    let v2 = json!({"params": [{"name": "orderId", "type": "string"}, {"name": "reason", "type": "string", "required": false}], "returns": {"type": "Refund"}, "errors": ["ORDER_NOT_PAID", "AMOUNT_EXCEEDS"]});
    let s2 = svc
        .execute(
            &id,
            Command::PostBlackboard {
                kind: "contract".into(),
                key: "RefundService.create".into(),
                value: v2,
                author: "arch".into(),
                evidence: vec![],
                expected_version: Some(1),
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(s2.blackboard.len(), 2);
    assert_eq!(
        s2.active_blackboard("RefundService.create")
            .unwrap()
            .version,
        2
    );
    assert_eq!(s2.blackboard[0].status, "superseded");
    let events2 = svc.events(&id, 0).unwrap();
    assert!(
        !events2.iter().any(|e| e.event_type == "task.staled"),
        "additive change must not stale tasks"
    );

    let conflict = svc.execute(
        &id,
        Command::PostBlackboard {
            kind: "contract".into(),
            key: "RefundService.create".into(),
            value: json!({"returns": {"type": "Refund"}}),
            author: "arch".into(),
            evidence: vec![],
            expected_version: Some(1),
        },
        "arch",
        None,
    );
    assert!(conflict.unwrap_err().contains("version conflict"));

    let v3 = json!({"params": [{"name": "orderId", "type": "string"}], "returns": {"type": "RefundResult"}, "errors": ["ORDER_NOT_PAID"]});
    let s3 = svc
        .execute(
            &id,
            Command::PostBlackboard {
                kind: "contract".into(),
                key: "RefundService.create".into(),
                value: v3,
                author: "arch".into(),
                evidence: vec![],
                expected_version: Some(2),
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(
        s3.active_blackboard("RefundService.create")
            .unwrap()
            .version,
        3
    );
    assert_eq!(
        s3.tasks.iter().find(|t| t.id == "B").unwrap().status,
        "stale"
    );
    assert_eq!(
        s3.tasks.iter().find(|t| t.id == "C").unwrap().status,
        "stale"
    );
    let events3 = svc.events(&id, 0).unwrap();
    assert!(events3.iter().any(|e| e.event_type == "bb.superseded"));
    assert!(events3.iter().any(|e| e.event_type == "task.staled"));
}

#[test]
fn w5_contract_breaking_steers_running_and_follows_up_merged_consumer() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let mut p = task_card("P", &[], &["src/p/**"], est(1000, 0.1));
    p.contracts = json!({"provides": ["RefundService.create"], "consumes": []});
    let mut c = task_card("C", &[], &["src/c/**"], est(1000, 0.1));
    c.contracts = json!({"provides": [], "consumes": ["RefundService.create"]});
    let id = start_with_tasks(&svc, json!({"maxAgents": 2}), vec![p, c]);
    let state = svc.state(&id).unwrap();
    assert_eq!(state.attempts.len(), 2);
    assert!(state.tasks.iter().all(|t| t.status == "running"));

    let v1 = json!({"returns": {"type": "Refund"}, "errors": ["A"]});
    svc.execute(
        &id,
        Command::PostBlackboard {
            kind: "contract".into(),
            key: "RefundService.create".into(),
            value: v1,
            author: "arch".into(),
            evidence: vec![],
            expected_version: None,
        },
        "arch",
        None,
    )
    .unwrap();
    let v2 = json!({"returns": {"type": "RefundV2"}, "errors": ["A"]});
    let s2 = svc
        .execute(
            &id,
            Command::PostBlackboard {
                kind: "contract".into(),
                key: "RefundService.create".into(),
                value: v2,
                author: "arch".into(),
                evidence: vec![],
                expected_version: Some(1),
            },
            "arch",
            None,
        )
        .unwrap();
    let c_attempt = s2
        .attempts
        .iter()
        .find(|a| a.task_id.as_deref() == Some("C"))
        .unwrap();
    assert_eq!(c_attempt.id, "C-a1");
    assert!(c_attempt.steered.iter().any(|m| m.contains("breaking")));
    let p_attempt = s2
        .attempts
        .iter()
        .find(|a| a.task_id.as_deref() == Some("P"))
        .unwrap();
    assert!(p_attempt.steered.is_empty());

    // Settle C so it becomes merged, then a breaking change creates a follow-up task.
    settle_attempt(&svc, &id, "C-a1", &["src/c/x.rs"]);
    let v3 = json!({"returns": {"type": "RefundV3"}, "errors": ["A"]});
    let s3 = svc
        .execute(
            &id,
            Command::PostBlackboard {
                kind: "contract".into(),
                key: "RefundService.create".into(),
                value: v3,
                author: "arch".into(),
                evidence: vec![],
                expected_version: Some(2),
            },
            "arch",
            None,
        )
        .unwrap();
    assert_eq!(
        s3.tasks.iter().find(|t| t.id == "C").unwrap().status,
        "merged"
    );
    let follow = s3
        .tasks
        .iter()
        .find(|t| t.id == "C-contract-3")
        .expect("follow-up task created");
    assert!(follow.card.objective.contains("RefundService.create"));
    assert_eq!(
        follow.card.contracts["consumes"],
        json!(["RefundService.create"])
    );
    let events = svc.events(&id, 0).unwrap();
    assert!(events.iter().any(|e| e.event_type == "human.steer"));
    assert!(events
        .iter()
        .any(|e| e.event_type == "task.added" && e.payload.to_string().contains("C-contract-3")));
}

#[test]
fn w5_living_plan_auto_approve_and_inbox_approval() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "活计划".into(),
            Some("standard".into()),
            Some(2),
            json!({"allowedWriteScopes": ["src/**"]}),
            json!({"maxCostUsd": 10.0}),
            "user",
            None,
        )
        .unwrap();
    let id = state.id;
    let t1 = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    let t2 = task_card("T2", &["T1"], &["src/b/**"], est(1000, 0.1));
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![t1, t2],
        },
        "planner",
        None,
    )
    .unwrap();
    let proposal = super::events::PlanProposal {
        kind: "change_scope".into(),
        target: Some("T1".into()),
        reason: "缩小写入范围".into(),
        tasks: vec![],
        supersede: vec![],
        scope: Some(vec!["src/c/**".into()]),
        depends_on: None,
    };
    let s = svc
        .execute(
            &id,
            Command::ProposePlanChange { proposal },
            "replanner",
            None,
        )
        .unwrap();
    assert_eq!(s.plan_version, 1);
    assert_eq!(s.plan_proposals.len(), 1);
    assert_eq!(s.plan_proposals[0].status, "applied");
    assert_eq!(
        s.tasks
            .iter()
            .find(|t| t.id == "T1")
            .unwrap()
            .card
            .write_scope,
        vec!["src/c/**".to_string()]
    );
    assert!(s.inbox.is_empty());

    // autonomy L1 requires approval via Inbox
    let low = create(&svc, 1, None);
    let t1 = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    svc.execute(
        &low,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![t1],
        },
        "planner",
        None,
    )
    .unwrap();
    let proposal = super::events::PlanProposal {
        kind: "change_scope".into(),
        target: Some("T1".into()),
        reason: "需要审批".into(),
        tasks: vec![],
        supersede: vec![],
        scope: Some(vec!["src/z/**".into()]),
        depends_on: None,
    };
    let pending = svc
        .execute(
            &low,
            Command::ProposePlanChange { proposal },
            "replanner",
            None,
        )
        .unwrap();
    assert_eq!(pending.plan_version, 0);
    assert_eq!(pending.plan_proposals[0].status, "pending");
    let inbox_id = pending.inbox[0].id.clone();
    assert_eq!(pending.inbox[0].kind, "plan_change");
    assert_eq!(pending.inbox[0].payload["proposalId"], "pc-1");
    let answered = api::dispatch(
        &forge,
        "/mission/inbox/answer",
        &json!({"id": low, "inboxId": inbox_id, "decision": "pass"}),
    )
    .unwrap();
    assert_eq!(answered["mission"]["planVersion"], 1);
    assert_eq!(answered["mission"]["planProposals"][0]["status"], "applied");
    assert_eq!(answered["mission"]["inbox"][0]["status"], "answered");
    assert_eq!(
        answered["mission"]["tasks"][0]["card"]["writeScope"],
        json!(["src/z/**"])
    );

    // AC mapping changes are never auto-approved
    let ac_state = svc
        .create(
            "proj-1".into(),
            "".into(),
            "AC".into(),
            Some("standard".into()),
            Some(2),
            json!({"allowedWriteScopes": ["src/**"]}),
            json!({}),
            "user",
            None,
        )
        .unwrap();
    let mut ac_task = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    ac_task.ac_ids = vec!["AC-1".into()];
    svc.execute(
        &ac_state.id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![ac_task],
        },
        "planner",
        None,
    )
    .unwrap();
    let proposal = super::events::PlanProposal {
        kind: "change_scope".into(),
        target: Some("T1".into()),
        reason: "AC".into(),
        tasks: vec![],
        supersede: vec![],
        scope: Some(vec!["src/d/**".into()]),
        depends_on: None,
    };
    let ac_result = svc
        .execute(
            &ac_state.id,
            Command::ProposePlanChange { proposal },
            "replanner",
            None,
        )
        .unwrap();
    assert_eq!(ac_result.plan_proposals[0].status, "pending");
}

#[test]
fn w5_triage_env_retry_inbox_and_circuit_breaker() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = start_with_tasks(
        &svc,
        json!({"maxAgents": 1}),
        vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
    );
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let first = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "ETIMEDOUT: tests timed out".into(),
                infra: false,
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(first.triage.len(), 1);
    assert_eq!(first.triage[0].category, "env");
    assert!(first.triage[0].action.starts_with("env_retry:"));
    assert_eq!(first.attempts.len(), 2);
    assert_eq!(first.attempts[1].id, "T1-a2");
    assert_eq!(first.attempts[1].status, "queued");
    assert!(first.tasks.iter().find(|t| t.id == "T1").unwrap().status == "running");
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a2".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let second = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: "T1-a2".into(),
                reason: "ETIMEDOUT: tests timed out".into(),
                infra: false,
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(second.triage.len(), 2);
    assert_eq!(second.triage[1].action, "inbox");
    assert!(second
        .inbox
        .iter()
        .any(|i| i.kind == "env" && i.status == "open"));
    assert_eq!(
        second.attempts.len(),
        2,
        "env auto-fix must retry at most once"
    );
    assert_eq!(
        second.tasks.iter().find(|t| t.id == "T1").unwrap().status,
        "failed"
    );

    // circuit breaker after 3 identical impl_bug failures
    let id2 = start_with_tasks(
        &svc,
        json!({"maxAgents": 1}),
        vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
    );
    for expected in 1..=3 {
        let attempt = format!("T1-a{expected}");
        svc.execute(
            &id2,
            Command::StartAttempt {
                attempt_id: attempt.clone(),
                run_id: None,
                snap_start: None,
            },
            "worker",
            None,
        )
        .unwrap();
        let s = svc
            .execute(
                &id2,
                Command::FailAttempt {
                    attempt_id: attempt,
                    reason: "assertion failed: expected 1 got 2".into(),
                    infra: false,
                },
                "kernel",
                None,
            )
            .unwrap();
        if expected < 3 {
            assert_eq!(s.triage.len(), expected);
            assert_eq!(s.triage[expected - 1].category, "impl_bug");
            assert_eq!(s.triage[expected - 1].action, "retry_worker");
        } else {
            assert_eq!(s.triage.len(), 3);
            assert_eq!(s.triage[2].action, "inbox");
            assert!(s
                .inbox
                .iter()
                .any(|i| i.kind == "replan" && i.payload["count"] == 3));
            assert_eq!(s.attempts.len(), 3);
        }
    }

    // spec ambiguity goes straight to human triage, no auto retry
    let id3 = start_with_tasks(
        &svc,
        json!({"maxAgents": 1}),
        vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
    );
    svc.execute(
        &id3,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let s3 = svc
        .execute(
            &id3,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "ambiguous requirement: unclear target format".into(),
                infra: false,
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(s3.triage.len(), 1);
    assert_eq!(s3.triage[0].category, "spec_ambiguity");
    assert_eq!(s3.triage[0].action, "inbox");
    assert!(s3
        .inbox
        .iter()
        .any(|i| i.kind == "triage" && i.payload["category"] == "spec_ambiguity"));
    assert_eq!(s3.attempts.len(), 1, "spec ambiguity must not auto retry");
}

#[test]
fn infra_and_non_healable_env_failures_never_auto_retry() {
    use crate::state::Attention;
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let mk = || {
        start_with_tasks(
            &svc,
            json!({"maxAgents": 1}),
            vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        )
    };

    // Runtime process error from the runner: contains "error" but is infrastructure.
    let id = mk();
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let s = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "runtime process error: runtime entry not found".into(),
                infra: true,
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(s.triage[0].category, "env");
    assert_eq!(s.triage[0].action, "inbox");
    assert_eq!(s.attempts.len(), 1, "infra failure must not auto-retry");
    assert_eq!(s.attention(), Some(Attention::Failure));
    let inbox_id = s
        .inbox
        .iter()
        .find(|i| i.kind == "env" && i.status == "open")
        .expect("env inbox item opened")
        .id
        .clone();

    // User retry answers the env item and requeues the task with nothing left open.
    let after = svc
        .execute(
            &id,
            Command::AnswerInbox {
                item_id: inbox_id,
                answer: json!({"decision": "retry"}),
            },
            "user",
            None,
        )
        .unwrap();
    assert!(after.inbox.iter().all(|i| i.status != "open"));
    assert_eq!(after.attention(), None);

    // Pause + resume requeues a failed task and settles its failure reports too.
    let s2 = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: "T1-a2".into(),
                reason: "runtime process error: address already in use".into(),
                infra: true,
            },
            "kernel",
            None,
        )
        .unwrap();
    assert!(s2
        .inbox
        .iter()
        .any(|i| i.kind == "env" && i.status == "open"));
    svc.execute(
        &id,
        Command::Pause {
            reason: Some("fix runtime".into()),
        },
        "user",
        None,
    )
    .unwrap();
    let resumed = svc.execute(&id, Command::Resume, "user", None).unwrap();
    assert_eq!(
        resumed.attention(),
        None,
        "resume must settle failure inbox items"
    );
    assert!(resumed
        .tasks
        .iter()
        .any(|t| t.id == "T1" && t.status != "failed"));

    // Non-healable env reason arriving through a verification path (infra=false).
    let id_env = mk();
    svc.execute(
        &id_env,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let s_env = svc
        .execute(
            &id_env,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "verification failed L1: cargo: command not found".into(),
                infra: false,
            },
            "test",
            None,
        )
        .unwrap();
    assert_eq!(s_env.triage[0].category, "env");
    assert_eq!(
        s_env.attempts.len(),
        1,
        "command-not-found must not auto-retry"
    );
    assert_eq!(s_env.attention(), Some(Attention::Failure));

    // Policy failure opens a report instead of stalling silently in "running".
    let id_pol = mk();
    svc.execute(
        &id_pol,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let s_pol = svc
        .execute(
            &id_pol,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "out of write scope: other/x.rs".into(),
                infra: false,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(s_pol.triage[0].category, "policy");
    assert_eq!(s_pol.attention(), Some(Attention::Failure));
}

fn drive_to_verify(svc: &MissionService, id: &str, task_id: &str, files: &[&str]) -> MissionState {
    let st = svc.state(id).unwrap();
    if let Some(g) = st
        .gates
        .iter()
        .find(|g| g.name == "architect_review" && g.status == "waiting_review")
    {
        svc.execute(
            id,
            Command::SubmitReview {
                gate_id: g.id.clone(),
                review: super::judge::ReviewInput {
                    checks_completed: vec!["cards".into(), "contracts".into(), "scope".into()],
                    findings: vec![],
                    escalations: vec![],
                },
                decided_by: "architect".into(),
            },
            "architect",
            None,
        )
        .unwrap();
    }
    let st = svc.state(id).unwrap();
    if let Some(g) = st
        .gates
        .iter()
        .find(|g| g.name == "plan_approval" && g.status == "waiting_human")
    {
        svc.execute(
            id,
            Command::DecideGate {
                gate_id: g.id.clone(),
                decision: "pass".into(),
                result: None,
                decided_by: "user".into(),
            },
            "user",
            None,
        )
        .unwrap();
    }
    let st = svc.state(id).unwrap();
    if let Some(att) = st
        .attempts
        .iter()
        .find(|a| a.task_id.as_deref() == Some(task_id) && a.status == "queued")
    {
        settle_attempt(svc, id, &att.id, files);
    }
    svc.state(id).unwrap()
}

#[test]
fn w6_tournament_start_submit_judge_merges_winner_and_marks_losers_superseded() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "proj-1".into(),
            "".into(),
            "竞赛任务".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 2}),
            json!({"maxTokens": 1_000_000}),
            "user",
            None,
        )
        .unwrap()
        .id;
    let t1 = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    let t2 = task_card("T2", &["T1"], &["src/b/**"], est(1000, 0.1));
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![t1.clone(), t2],
        },
        "kernel",
        None,
    )
    .unwrap();
    let st = svc.state(&id).unwrap();
    assert_eq!(
        super::tournament::trigger_score(&st, "T1"),
        2,
        "dependent task is on critical path"
    );
    // single-variant tournament is rejected
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let err = svc
        .execute(
            &id,
            Command::StartTournament {
                task_id: "T1".into(),
                variants: vec![super::events::TournamentVariantInput {
                    label: "A".into(),
                    model: None,
                    strategy: None,
                }],
                mode: None,
            },
            "user",
            None,
        )
        .unwrap_err();
    assert!(err.contains("2-3 variants"), "unexpected: {err}");
    let started = svc
        .execute(
            &id,
            Command::StartTournament {
                task_id: "T1".into(),
                variants: vec![
                    super::events::TournamentVariantInput {
                        label: "A".into(),
                        model: Some("m-a".into()),
                        strategy: None,
                    },
                    super::events::TournamentVariantInput {
                        label: "B".into(),
                        model: Some("m-b".into()),
                        strategy: None,
                    },
                ],
                mode: Some("full".into()),
            },
            "kernel",
            None,
        )
        .unwrap();
    assert_eq!(started.tournaments.len(), 1);
    assert_eq!(started.tournaments[0].status, "running");
    assert_eq!(started.attempts.len(), 2);
    assert_eq!(started.tasks[0].status, "running");
    let st = svc
        .execute(
            &id,
            Command::StartAttempt {
                attempt_id: "T1-v1".into(),
                run_id: None,
                snap_start: None,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(st.attempts[0].status, "running");
    let st = svc
        .execute(
            &id,
            Command::SubmitAttempt {
                attempt_id: "T1-v1".into(),
                changed_files: vec!["src/a/x.rs".into()],
                summary: "A".into(),
                tokens: 100,
                cost_usd: 0.01,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(
        st.tasks[0].status, "running",
        "tournament task stays running until judged"
    );
    assert_eq!(st.tournaments[0].status, "running");
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-v2".into(),
            run_id: None,
            snap_start: None,
        },
        "worker",
        None,
    )
    .unwrap();
    let st = svc
        .execute(
            &id,
            Command::SubmitAttempt {
                attempt_id: "T1-v2".into(),
                changed_files: vec!["src/a/y.rs".into()],
                summary: "B".into(),
                tokens: 120,
                cost_usd: 0.012,
            },
            "worker",
            None,
        )
        .unwrap();
    assert_eq!(st.tournaments[0].status, "judging");
    let judged = svc
        .execute(
            &id,
            Command::JudgeTournament {
                tournament_id: "tour-1".into(),
                ranking: vec!["B".into(), "A".into()],
                rationale: Some("B is smaller".into()),
            },
            "judge",
            None,
        )
        .unwrap();
    assert_eq!(judged.tournaments[0].status, "judged");
    assert_eq!(
        judged.tournaments[0].winner_attempt_id.as_deref(),
        Some("T1-v2")
    );
    assert_eq!(judged.tasks[0].status, "merged");
    let v1 = judged.attempts.iter().find(|a| a.id == "T1-v1").unwrap();
    let v2 = judged.attempts.iter().find(|a| a.id == "T1-v2").unwrap();
    assert_eq!(v1.status, "superseded");
    assert_eq!(v2.status, "accepted");
    // invalid winner (rejected label) is refused
    let err = svc
        .execute(
            &id,
            Command::JudgeTournament {
                tournament_id: "tour-1".into(),
                ranking: vec!["A".into()],
                rationale: None,
            },
            "judge",
            None,
        )
        .unwrap_err();
    assert!(err.contains("already judged"), "unexpected: {err}");
    let _ = t1.risk;
}

#[test]
fn w6_redteam_breach_records_findings_regression_and_uncertain_waits_for_human() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    // high-risk task triggers architect review + redteam gate
    let id = svc
        .create(
            "proj-1".into(),
            "".into(),
            "高风险任务".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 1}),
            json!({"maxTokens": 1_000_000}),
            "user",
            None,
        )
        .unwrap()
        .id;
    let mut t = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    t.risk = "high".into();
    t.verify_level = 3;
    t.ac_ids = vec!["AC-1".into()];
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![t],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let st = drive_to_verify(&svc, &id, "T1", &["src/a/x.rs"]);
    let gate = st
        .gates
        .iter()
        .find(|g| g.name == "redteam")
        .expect("redteam gate");
    assert_eq!(gate.status, "waiting_review");
    let gate_id = gate.id.clone();
    // invalid reports are rejected: empty and unknown kind
    let err = svc
        .execute(
            &id,
            Command::SubmitRedteamReport {
                gate_id: gate_id.clone(),
                report: super::events::RedteamReport { attacks: vec![] },
            },
            "redteam",
            None,
        )
        .unwrap_err();
    assert!(err.contains("incomplete"), "unexpected: {err}");
    let err = svc
        .execute(
            &id,
            Command::SubmitRedteamReport {
                gate_id: gate_id.clone(),
                report: super::events::RedteamReport {
                    attacks: vec![super::events::AttackReport {
                        id: "a0".into(),
                        kind: "magic".into(),
                        target_ac: None,
                        outcome: "held".into(),
                        message: None,
                        repro: None,
                    }],
                },
            },
            "redteam",
            None,
        )
        .unwrap_err();
    assert!(err.contains("unknown kind"), "unexpected: {err}");
    let mut many = Vec::new();
    for i in 0..(super::redteam::MAX_ATTACKS + 1) {
        many.push(super::events::AttackReport {
            id: format!("x{i}"),
            kind: "property".into(),
            target_ac: None,
            outcome: "held".into(),
            message: None,
            repro: None,
        });
    }
    assert!(
        super::redteam::validate_report(&super::events::RedteamReport { attacks: many }).is_err()
    );
    // breach flow
    let st = svc
        .execute(
            &id,
            Command::SubmitRedteamReport {
                gate_id: gate_id.clone(),
                report: super::events::RedteamReport {
                    attacks: vec![
                        super::events::AttackReport {
                            id: "a1".into(),
                            kind: "property".into(),
                            target_ac: Some("AC-1".into()),
                            outcome: "breached".into(),
                            message: Some("invariant broken".into()),
                            repro: Some("cargo test invariant".into()),
                        },
                        super::events::AttackReport {
                            id: "a2".into(),
                            kind: "boundary".into(),
                            target_ac: None,
                            outcome: "held".into(),
                            message: None,
                            repro: None,
                        },
                    ],
                },
            },
            "redteam",
            None,
        )
        .unwrap();
    let gate = st.gates.iter().find(|g| g.id == gate_id).unwrap();
    assert_eq!(gate.status, "failed");
    assert_eq!(st.findings.len(), 1);
    assert_eq!(st.findings[0].severity, "blocker");
    assert_eq!(st.findings[0].source, "redteam");
    assert_eq!(st.findings[0].target.as_deref(), Some("AC-1"));
    assert_eq!(st.regression_tests.len(), 1);
    assert_eq!(st.regression_tests[0].attack_id.as_deref(), Some("a1"));
    assert_eq!(st.regression_tests[0].task_id.as_deref(), Some("T1"));
    assert_eq!(st.tasks[0].status, "stale");
    assert_eq!(st.status, "running");

    // uncertain flow (policy redteam on low-risk task): waits for human then passes
    let id2 = svc
        .create(
            "proj-1".into(),
            "".into(),
            "红队策略任务".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 1, "redteam": true}),
            json!({"maxTokens": 1_000_000}),
            "user",
            None,
        )
        .unwrap()
        .id;
    let t2 = task_card("T1", &[], &["src/b/**"], est(1000, 0.1));
    svc.execute(
        &id2,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![t2],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id2, Command::Start, "user", None).unwrap();
    let st2 = drive_to_verify(&svc, &id2, "T1", &["src/b/x.rs"]);
    let g2 = st2
        .gates
        .iter()
        .find(|g| g.name == "redteam")
        .expect("redteam gate")
        .id
        .clone();
    let st2 = svc
        .execute(
            &id2,
            Command::SubmitRedteamReport {
                gate_id: g2.clone(),
                report: super::events::RedteamReport {
                    attacks: vec![super::events::AttackReport {
                        id: "u1".into(),
                        kind: "fuzz".into(),
                        target_ac: None,
                        outcome: "uncertain".into(),
                        message: Some("needs human".into()),
                        repro: None,
                    }],
                },
            },
            "redteam",
            None,
        )
        .unwrap();
    assert_eq!(
        st2.gates.iter().find(|g| g.id == g2).unwrap().status,
        "waiting_human"
    );
    assert!(st2
        .inbox
        .iter()
        .any(|i| i.kind == "redteam" && i.status == "open"));
    let st2 = svc
        .execute(
            &id2,
            Command::DecideGate {
                gate_id: g2.clone(),
                decision: "pass".into(),
                result: None,
                decided_by: "user".into(),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(
        st2.gates.iter().find(|g| g.id == g2).unwrap().status,
        "passed"
    );
    assert!(st2
        .gates
        .iter()
        .any(|g| g.name == "acceptance" && g.status == "waiting_human"));
    // all-held report is a pass (direct judge)
    let verdict = super::redteam::validate_report(&super::events::RedteamReport {
        attacks: vec![super::events::AttackReport {
            id: "h1".into(),
            kind: "contract".into(),
            target_ac: None,
            outcome: "held".into(),
            message: None,
            repro: None,
        }],
    })
    .unwrap();
    assert!(matches!(
        verdict,
        super::redteam::RedteamVerdict::Pass { total: 1 }
    ));
}

#[test]
fn w6_fork_copies_plan_shares_budget_compares_and_adopts() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "proj-1".into(),
            "".into(),
            "分叉基线".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 1}),
            json!({"maxCostUsd": 10.0}),
            "user",
            None,
        )
        .unwrap()
        .id;
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![task_card("T1", &[], &["src/a/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    // invalid variant
    assert!(svc.fork(&id, None, "weird".into(), None).is_err());
    let c1 = svc
        .fork(
            &id,
            None,
            "plan_override".into(),
            Some("try smaller scope".into()),
        )
        .unwrap();
    assert_ne!(c1.id, id);
    assert_eq!(c1.parent_id.as_deref(), Some(id.as_str()));
    assert_eq!(c1.fork_seq, Some(1));
    assert_eq!(c1.fork_variant.as_deref(), Some("plan_override"));
    assert_eq!(c1.tasks.len(), 1);
    assert_eq!(c1.budget_ledger.max_cost_usd, Some(2.5));
    assert_eq!(c1.budget_ledger.spent_cost_usd, 0.0);
    let c2 = svc.fork(&id, None, "model_override".into(), None).unwrap();
    let c3 = svc
        .fork(&id, None, "constraint_change".into(), None)
        .unwrap();
    assert_eq!(c2.fork_seq, Some(2));
    assert_eq!(c3.fork_seq, Some(3));
    let err = svc
        .fork(&id, None, "plan_override".into(), None)
        .unwrap_err();
    assert!(err.contains("fork limit"), "unexpected: {err}");
    // change child plan via inbox approval
    let child_id = c1.id.clone();
    svc.execute(
        &child_id,
        Command::ProposePlanChange {
            proposal: super::events::PlanProposal {
                kind: "change_scope".into(),
                target: Some("T1".into()),
                reason: "smaller scope".into(),
                tasks: vec![],
                supersede: vec![],
                scope: Some(vec!["src/z/**".into()]),
                depends_on: None,
            },
        },
        "user",
        None,
    )
    .unwrap();
    let c = svc
        .execute(
            &child_id,
            Command::DecidePlanChange {
                proposal_id: "pc-1".into(),
                approved: true,
                feedback: None,
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(c.plan_version, 1);
    assert_eq!(c.tasks[0].card.write_scope, vec!["src/z/**".to_string()]);
    let cmp = api::dispatch(
        &forge,
        "/mission/compare",
        &json!({"parentId": id, "childId": child_id}),
    )
    .unwrap();
    assert_eq!(cmp["delta"]["planVersion"], 1);
    assert_eq!(cmp["parent"]["id"], id);
    assert_eq!(cmp["child"]["id"], child_id);
    let adopted = api::dispatch(&forge, "/mission/fork/adopt", &json!({"id": child_id})).unwrap();
    assert_eq!(adopted["mission"]["id"], id);
    assert_eq!(adopted["mission"]["planVersion"], 1);
    assert_eq!(
        adopted["mission"]["tasks"][0]["card"]["writeScope"][0],
        "src/z/**"
    );
    let rows = svc.list(None, 100).unwrap();
    assert!(
        rows.iter().all(|r| r.id != child_id),
        "adopted child should be archived"
    );
    // after adopting, two active children remain, so one more fork is allowed
    let c4 = svc.fork(&id, None, "plan_override".into(), None).unwrap();
    assert_eq!(c4.fork_seq, Some(4));
}

#[test]
fn w7_triggers_playbooks_and_calibration() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    // trigger validation + save
    let bad = super::learning::TriggerSpec {
        source: "ci_failed".into(),
        pipeline: "nope".into(),
        autonomy: 1,
        objective_template: "x".into(),
        policy: json!({}),
        budget: json!({}),
        rate_limit_per_hour: 0,
        rate_limit_per_day: 0,
    };
    assert!(svc.trigger_save("proj-1", "bad", bad, None).is_err());
    let spec = super::learning::TriggerSpec {
        source: "ci_failed".into(),
        pipeline: "bugfix".into(),
        autonomy: 1,
        objective_template: "修复 CI：{{reason}}".into(),
        policy: json!({}),
        budget: json!({"maxTokens": 100000}),
        rate_limit_per_hour: 1,
        rate_limit_per_day: 3,
    };
    let trg = svc
        .trigger_save("proj-1", "ci-fix", spec.clone(), None)
        .unwrap();
    let tid = trg["id"].as_str().unwrap().to_string();
    assert_eq!(svc.trigger_list(Some("proj-1")).unwrap().len(), 1);
    let fired = svc
        .trigger_fire(&tid, Some("sig-1"), &json!({"reason": "test failed"}))
        .unwrap();
    assert_eq!(fired["skipped"], false);
    let mission = &fired["mission"];
    assert_eq!(mission["objective"], "修复 CI：test failed");
    assert_eq!(mission["pipeline"], "bugfix");
    // duplicate dedupeKey within window is skipped
    let dup = svc
        .trigger_fire(&tid, Some("sig-1"), &json!({"reason": "test failed"}))
        .unwrap();
    assert_eq!(dup["skipped"], true);
    // second distinct fire exceeds per-hour limit
    let err = svc
        .trigger_fire(&tid, Some("sig-2"), &json!({}))
        .unwrap_err();
    assert!(err.contains("rate limited"), "unexpected: {err}");
    let off = svc.trigger_toggle(&tid, false).unwrap();
    assert_eq!(off["enabled"], false);
    assert!(svc
        .trigger_fire(&tid, Some("sig-3"), &json!({}))
        .unwrap_err()
        .contains("disabled"));

    // playbook save/list/apply
    let pid = svc
        .create(
            "proj-1".into(),
            "".into(),
            "退款标准流程".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 2}),
            json!({"maxTokens": 1_000_000}),
            "user",
            None,
        )
        .unwrap()
        .id;
    svc.execute(
        &pid,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![
                task_card("T1", &[], &["src/a/**"], est(1000, 0.1)),
                task_card("T2", &["T1"], &["src/b/**"], est(1000, 0.1)),
            ],
        },
        "kernel",
        None,
    )
    .unwrap();
    let pb = svc
        .playbook_save(&pid, "退款标准流程", vec!["refund".into()])
        .unwrap();
    let pb_id = pb["id"].as_str().unwrap().to_string();
    assert_eq!(pb["skeleton"]["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(svc.playbook_list(Some("proj-1")).unwrap().len(), 1);
    let applied = svc
        .playbook_apply(&pb_id, None, Some("新退款需求"))
        .unwrap();
    assert_eq!(applied.objective, "新退款需求");
    assert_eq!(applied.pipeline, "standard");
    assert_eq!(applied.tasks.len(), 2);
    assert_eq!(applied.policy["playbookId"], pb_id);
    let listed = svc.playbook_list(Some("proj-1")).unwrap();
    assert_eq!(listed[0]["uses"], 1);

    // calibration: complete a mission and check auto-recorded sample
    let mid = svc
        .create(
            "proj-1".into(),
            "".into(),
            "校准任务".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 1}),
            json!({"maxTokens": 1_000_000}),
            "user",
            None,
        )
        .unwrap()
        .id;
    svc.execute(
        &mid,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![task_card("T1", &[], &["src/c/**"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&mid, Command::Start, "user", None).unwrap();
    let st = drive_to_verify(&svc, &mid, "T1", &["src/c/x.rs"]);
    let acc = st
        .gates
        .iter()
        .find(|g| g.name == "acceptance" && g.status == "waiting_human")
        .expect("acceptance gate")
        .id
        .clone();
    let done = svc
        .execute(
            &mid,
            Command::DecideGate {
                gate_id: acc,
                decision: "pass".into(),
                result: None,
                decided_by: "user".into(),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(done.status, "completed");
    // reconcile happens within the same execute; calibration recorded via after_mission_events
    let cal = svc.calibration_list().unwrap();
    let std = cal
        .iter()
        .find(|c| c["bucket"] == "standard")
        .expect("standard calibration");
    assert!(std["n"].as_i64().unwrap() >= 1);
    assert_eq!(std["p50Tokens"].as_i64().unwrap(), 1000);
    assert_eq!(std["retryRate"].as_f64().unwrap(), 0.0);
    // summary quantiles are ordered
    let s = super::learning::calibration_summary(&[
        super::learning::CalibrationSample {
            minutes: 1.0,
            tokens: 10,
            cost_usd: 0.0,
            attempts: 1,
        },
        super::learning::CalibrationSample {
            minutes: 5.0,
            tokens: 20,
            cost_usd: 0.0,
            attempts: 2,
        },
        super::learning::CalibrationSample {
            minutes: 3.0,
            tokens: 30,
            cost_usd: 0.0,
            attempts: 1,
        },
    ]);
    assert_eq!(s["n"], 3);
    assert!(s["p80Min"].as_f64().unwrap() >= s["p50Min"].as_f64().unwrap());
    assert!((s["retryRate"].as_f64().unwrap() - 0.3333).abs() < 0.01);
}
#[test]
fn cancel_requeues_work_and_followup_message_resumes_mission() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, Some("standard"));
    let task = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![task],
        },
        "user",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    assert!(svc
        .load_state(&id)
        .unwrap()
        .attempts
        .iter()
        .any(|a| a.status == "queued"));

    let cancelled = svc
        .execute(
            &id,
            Command::Cancel {
                reason: Some("user".into()),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.attempts[0].status, "aborted");
    assert_eq!(cancelled.tasks[0].status, "ready");
    assert_eq!(cancelled.budget_ledger.reserved_tokens, 0);
    assert_eq!(cancelled.stages[1].status, "cancelled");

    let resumed = svc
        .execute(
            &id,
            Command::SendMessage {
                text: "继续，优先写最小实现".into(),
                model: None,
                thinking_level: None,
                approval_policy: None,
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(resumed.status, STATUS_RUNNING);
    assert_eq!(
        resumed.messages.last().unwrap().text,
        "继续，优先写最小实现"
    );
    assert!(resumed
        .attempts
        .iter()
        .any(|a| a.status == "queued" && a.id == "T1-a2"));
}

#[test]
fn verification_only_task_submits_with_empty_change_set() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, Some("standard"));
    let mut card = task_card("T1", &[], &["hello.txt"], est(500, 0.01));
    card.objective = "验证 hello.txt 存在且内容正确（不修改文件）".into();
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![card],
        },
        "user",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    let st = svc.state(&id).unwrap();
    assert!(st.attempts.iter().any(|a| a.status == "queued"));
    let done = settle_attempt(&svc, &id, "T1-a1", &[]);
    assert!(
        done.tasks
            .iter()
            .any(|t| t.id == "T1" && t.status == "merged"),
        "verification task should merge with empty change set: {:?}",
        done.attempts
            .iter()
            .map(|a| (&a.id, &a.status, &a.summary))
            .collect::<Vec<_>>()
    );
}

#[test]
fn unknown_mission_id_errors_without_creating_rows() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    assert!(svc.load_state("missing").is_err());
    assert!(svc.detail("missing").is_err());
    assert!(svc.events("missing", 0).is_err());
    assert!(svc
        .execute("missing", Command::Pause { reason: None }, "user", None)
        .is_err());
    assert!(svc.list(None, 10).unwrap().is_empty());
    assert_eq!(forge.storage.mission_list(None, 10).unwrap().len(), 0);
}

#[test]
fn crash_recovery_keeps_l1_paused_without_new_attempt() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    let task = task_card("T1", &[], &["src/a/**"], est(1000, 0.1));
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![task],
        },
        "user",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    let before = svc.state(&id).unwrap();
    assert!(before.attempts.iter().any(|a| a.status == "queued"));

    recover_expired(&forge, &id);
    let after = svc.state(&id).unwrap();
    assert_eq!(after.status, STATUS_PAUSED);
    assert_eq!(after.attempts.len(), before.attempts.len());
    assert!(after.attempts.iter().all(|a| a.status == "aborted"));
    let types: Vec<String> = svc
        .events(&id, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.event_type)
        .collect();
    assert!(types.contains(&"mission.paused".to_string()));
    assert!(!types.contains(&"mission.resumed".to_string()));
}

#[test]
fn confirm_modes_control_human_gates_without_deadlocks() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    for (mode, first_approval_waits) in [("auto", false), ("key", true), ("strict", true)] {
        let id = svc
            .create(
                "proj-1".into(),
                "".into(),
                "测试确认策略".into(),
                Some("standard".into()),
                Some(1),
                json!({"confirmMode": mode}),
                json!({}),
                "user",
                None,
            )
            .unwrap()
            .id;
        svc.execute(
            &id,
            Command::AddTasks {
                plan_version: 1,
                tasks: vec![task_card("T1", &[], &["a.txt"], est(1000, 0.1))],
            },
            "planner",
            None,
        )
        .unwrap();
        let st = svc.execute(&id, Command::Start, "user", None).unwrap();
        let plan_gate = st.gates.iter().find(|g| g.name == "plan_approval").unwrap();
        assert_eq!(
            plan_gate.status == "waiting_human",
            first_approval_waits,
            "mode={mode}"
        );
        if first_approval_waits {
            pass_gate(&svc, &id, "plan_approval");
        }
        let running = svc.state(&id).unwrap();
        assert!(running.tasks.iter().any(|t| t.status == "running"));
        settle_attempt(&svc, &id, "T1-a1", &["a.txt"]);
        let after = svc.state(&id).unwrap();
        if mode == "strict" {
            assert_eq!(after.status, STATUS_RUNNING);
        } else {
            assert_eq!(after.status, "completed");
        }
    }
}

#[test]
fn follow_up_after_completion_adds_delta_tasks_without_resetting_merged_work() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "proj-1".into(),
            "".into(),
            "做一个工具".into(),
            Some("standard".into()),
            Some(1),
            json!({"confirmMode": "key"}),
            json!({}),
            "user",
            None,
        )
        .unwrap()
        .id;
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["todo.py"], est(1000, 0.1))],
        },
        "planner",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    settle_attempt(&svc, &id, "T1-a1", &["todo.py"]);
    assert_eq!(svc.state(&id).unwrap().status, "completed");

    let reopened = svc
        .execute(
            &id,
            Command::SendMessage {
                text: "再加一个 export 子命令".into(),
                model: None,
                thinking_level: None,
                approval_policy: None,
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(reopened.status, STATUS_RUNNING);
    assert_eq!(
        reopened.tasks.iter().find(|t| t.id == "T1").unwrap().status,
        "merged"
    );
    assert!(reopened.pending_followup.is_some());
    assert_eq!(super::scheduler::reconcile_events(&reopened).len(), 0);

    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: reopened.plan_version,
            tasks: vec![task_card(
                "T1",
                &[],
                &["todo.py", "test_todo.py"],
                est(1000, 0.1),
            )],
        },
        "planner",
        None,
    )
    .unwrap();
    let after = svc.state(&id).unwrap();
    assert!(after.pending_followup.is_none());
    assert_eq!(
        after.tasks.iter().find(|t| t.id == "T1").unwrap().status,
        "merged"
    );
    let new_task = after
        .tasks
        .iter()
        .find(|t| t.id != "T1" && t.status == "running");
    assert!(
        new_task.is_some(),
        "expected a new delta task dispatched: {:?}",
        after
            .tasks
            .iter()
            .map(|t| (&t.id, &t.status))
            .collect::<Vec<_>>()
    );
    assert_ne!(new_task.unwrap().id, "T1");
}

#[test]
fn message_while_running_steers_active_attempts() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = create(&svc, 1, None);
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["src/a.rs"], est(1000, 0.1))],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    pass_gate(&svc, &id, "plan_approval");
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "runner",
        None,
    )
    .unwrap();
    let s = svc
        .execute(
            &id,
            Command::SendMessage {
                text: "优先保证向后兼容".into(),
                model: None,
                thinking_level: None,
                approval_policy: None,
            },
            "user",
            None,
        )
        .unwrap();
    let a = s.attempts.iter().find(|a| a.id == "T1-a1").unwrap();
    assert!(a.steered.iter().any(|m| m.contains("向后兼容")));
}

#[test]
fn key_mode_keeps_replanning_review_until_user_approves_once() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "proj-1".into(),
            "".into(),
            "写脚本".into(),
            Some("standard".into()),
            Some(1),
            json!({"confirmMode": "key"}),
            json!({}),
            "user",
            None,
        )
        .unwrap()
        .id;
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["a.py"], est(1000, 0.1))],
        },
        "planner",
        None,
    )
    .unwrap();
    let st1 = svc.execute(&id, Command::Start, "user", None).unwrap();
    let g1 = st1
        .gates
        .iter()
        .find(|g| g.name == "plan_approval" && g.status == "waiting_human")
        .unwrap()
        .clone();

    // Reject with feedback: must NOT fail the mission; plan stage reopens at iteration 1.
    let after_reject = svc
        .execute(
            &id,
            Command::DecideGate {
                gate_id: g1.id.clone(),
                decision: "fail".into(),
                result: Some(json!({"feedback": "不要 README，改成写 extra.md"})),
                decided_by: "user".into(),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(after_reject.status, STATUS_RUNNING);
    assert!(after_reject.tasks.iter().all(|t| t.status == "stale"));
    assert!(after_reject
        .messages
        .iter()
        .any(|m| m.text.contains("不要 README")));

    // Planner adds revised plan -> plan_approval must ask AGAIN because user hasn't approved yet.
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![task_card("T1", &[], &["extra.md"], est(1000, 0.1))],
        },
        "planner",
        None,
    )
    .unwrap();
    let st2 = svc.state(&id).unwrap();
    let g2 = st2
        .gates
        .iter()
        .find(|g| g.name == "plan_approval" && g.status == "waiting_human");
    assert!(
        g2.is_some(),
        "revised plan must still require approval before first user sign-off: {:?}",
        st2.gates
    );

    // User approves this time (decided_by="user" via actor "user" in runner/API).
    svc.execute(
        &id,
        Command::DecideGate {
            gate_id: g2.unwrap().id.clone(),
            decision: "pass".into(),
            result: None,
            decided_by: "user".into(),
        },
        "user",
        None,
    )
    .unwrap();

    // Worker starts after the first approval (mission now has a running attempt).
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: "T1-a1".into(),
            run_id: None,
            snap_start: None,
        },
        "runner",
        None,
    )
    .unwrap();
    // Rollback later (after user approved once) -> auto mode for future plan approvals in key mode.
    let rolled = svc
        .execute(
            &id,
            Command::Rollback {
                target_stage_id: "standard:plan".into(),
                reason: Some("again".into()),
            },
            "user",
            None,
        )
        .unwrap();
    let _ = rolled;
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 2,
            tasks: vec![task_card("T1", &[], &["b.py"], est(1000, 0.1))],
        },
        "planner",
        None,
    )
    .unwrap();
    let st3 = svc.state(&id).unwrap();
    let g3 = st3
        .gates
        .iter()
        .find(|g| g.name == "plan_approval" && g.id.contains(":i2:"));
    assert!(
        g3.map(|g| g.status.as_str() != "waiting_human")
            .unwrap_or(false),
        "after first user approval key mode must not ask again: {:?}",
        st3.gates
            .iter()
            .map(|g| (&g.id, &g.status))
            .collect::<Vec<_>>()
    );
}

#[test]
fn resume_and_followup_requeue_failed_tasks_without_looping() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "p1".into(),
            "".into(),
            "重试恢复语义".into(),
            Some("quick".into()),
            Some(1),
            json!({"confirmMode": "auto"}),
            json!({}),
            "user",
            None,
        )
        .unwrap()
        .id;
    let card = serde_json::from_value(json!({
        "id": "T1", "objective": "实现 add", "writeScope": ["src/lib.rs"], "verifyLevel": 1, "risk": "low"
    }))
    .unwrap();
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![card],
        },
        "test",
        None,
    )
    .unwrap();
    let mut st = svc.execute(&id, Command::Start, "user", None).unwrap();

    // Burn 3 automatic attempts via triage until task is failed and no queued attempts remain.
    for _ in 0..3 {
        let aid = st
            .attempts
            .iter()
            .find(|a| a.status == "queued")
            .unwrap()
            .id
            .clone();
        svc.execute(
            &id,
            Command::StartAttempt {
                attempt_id: aid.clone(),
                run_id: None,
                snap_start: None,
            },
            "test",
            None,
        )
        .unwrap();
        st = svc
            .execute(
                &id,
                Command::FailAttempt {
                    attempt_id: aid,
                    reason: "verification failed L1: error[E0308]".into(),
                    infra: false,
                },
                "test",
                None,
            )
            .unwrap();
    }
    assert_eq!(st.tasks[0].status, "failed");
    assert!(!st.attempts.iter().any(|a| a.status == "queued"));
    svc.execute(
        &id,
        Command::Pause {
            reason: Some("auto verify exhausted".into()),
        },
        "test",
        None,
    )
    .unwrap();

    // Explicit Resume requeues the failed task into a new queued/running attempt once.
    st = svc.execute(&id, Command::Resume, "user", None).unwrap();
    assert_eq!(st.status, STATUS_RUNNING);
    let retry_attempt = st
        .attempts
        .iter()
        .find(|a| matches!(a.status.as_str(), "queued" | "running"))
        .expect("Resume must dispatch a fresh attempt for failed task")
        .id
        .clone();
    // Fail that single human-triggered attempt again -> task failed again (no infinite auto loop).
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: retry_attempt.clone(),
            run_id: None,
            snap_start: None,
        },
        "test",
        None,
    )
    .ok();
    st = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: retry_attempt,
                reason: "verification failed L1: still broken".into(),
                infra: false,
            },
            "test",
            None,
        )
        .unwrap();
    assert_eq!(st.tasks[0].status, "failed");
    assert!(!st.attempts.iter().any(|a| a.status == "queued"));

    // Follow-up message on paused mission requeues failed task and records user message.
    svc.execute(
        &id,
        Command::Pause {
            reason: Some("still failing".into()),
        },
        "test",
        None,
    )
    .unwrap();
    st = svc
        .execute(
            &id,
            Command::SendMessage {
                text: "FIX_AFTER_PAUSE 改用 i64 实现".into(),
                model: None,
                thinking_level: None,
                approval_policy: None,
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(st.status, STATUS_RUNNING);
    assert!(st
        .messages
        .iter()
        .any(|m| m.text.contains("FIX_AFTER_PAUSE")));
    assert!(
        st.attempts
            .iter()
            .any(|a| matches!(a.status.as_str(), "queued" | "running")),
        "SendMessage on paused mission must requeue failed task: {:?}",
        st.attempts
    );
}

#[test]
fn attempt_verification_record_persists_across_replay() {
    use super::events::{AttemptVerification, AttemptVerificationCheck};
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "p1".into(),
            "".into(),
            "记录验证结果".into(),
            Some("quick".into()),
            Some(1),
            json!({"confirmMode": "auto"}),
            json!({}),
            "user",
            None,
        )
        .unwrap()
        .id;
    let card = serde_json::from_value(json!({
        "id": "T1", "objective": "实现 add", "writeScope": ["src/lib.rs"], "verifyLevel": 2, "risk": "low"
    }))
    .unwrap();
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 1,
            tasks: vec![card],
        },
        "test",
        None,
    )
    .unwrap();
    let st = svc.execute(&id, Command::Start, "user", None).unwrap();
    let aid = st
        .attempts
        .iter()
        .find(|a| a.status == "queued")
        .unwrap()
        .id
        .clone();
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: aid.clone(),
            run_id: None,
            snap_start: None,
        },
        "test",
        None,
    )
    .unwrap();

    let rec = AttemptVerification {
        level: "L2".into(),
        passed: true,
        skipped: false,
        outcome: "passed".into(),
        duration_ms: 1234,
        summary: "L2 合并前自动验证通过".into(),
        checks: vec![AttemptVerificationCheck {
            id: "cargo-test".into(),
            command: "cargo test".into(),
            kind: "test".into(),
            outcome: "passed".into(),
            exit_code: Some(0),
            duration_ms: 1000,
        }],
    };
    let updated = svc
        .execute(
            &id,
            Command::RecordAttemptVerification {
                attempt_id: aid.clone(),
                verification: rec.clone(),
            },
            "runner",
            None,
        )
        .unwrap();
    let att = updated.attempts.iter().find(|a| a.id == aid).unwrap();
    assert_eq!(att.verification.as_ref(), Some(&rec));
    assert_eq!(att.status, "running");
    assert_eq!(updated.attempts.len(), 1);

    let reloaded = svc.load_state(&id).unwrap();
    assert_eq!(
        reloaded
            .attempts
            .iter()
            .find(|a| a.id == aid)
            .unwrap()
            .verification,
        Some(rec)
    );
}

#[test]
fn failed_redteam_gate_followup_reopens_implement_for_delta_fix() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "proj-1".into(),
            "".into(),
            "高风险任务红队闭环".into(),
            Some("standard".into()),
            Some(1),
            json!({"maxAgents": 1}),
            json!({}),
            "user",
            None,
        )
        .unwrap()
        .id;
    let mut t = task_card("T1", &[], &["src/lib.rs"], est(1000, 0.1));
    t.risk = "high".into();
    t.verify_level = 3;
    t.ac_ids = vec!["AC-1".into()];
    svc.execute(
        &id,
        Command::AddTasks {
            plan_version: 0,
            tasks: vec![t],
        },
        "kernel",
        None,
    )
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let st = drive_to_verify(&svc, &id, "T1", &["src/lib.rs"]);
    let rg = st
        .gates
        .iter()
        .find(|g| g.name == "redteam")
        .expect("redteam gate")
        .clone();
    assert_eq!(rg.status, "waiting_review");

    let st_b = svc
        .execute(
            &id,
            Command::SubmitRedteamReport {
                gate_id: rg.id.clone(),
                report: super::events::RedteamReport {
                    attacks: vec![super::events::AttackReport {
                        id: "A1".into(),
                        kind: "boundary".into(),
                        target_ac: Some("AC-1".into()),
                        outcome: "breached".into(),
                        message: Some("unicode expansion leaked non-alphanumeric".into()),
                        repro: Some("slugify(\"İ\")".into()),
                    }],
                },
            },
            "redteam",
            None,
        )
        .unwrap();
    assert!(st_b
        .gates
        .iter()
        .any(|g| g.name == "redteam" && g.status == "failed"));
    assert!(!st_b.tasks.iter().any(|t| t.status == "failed"));

    svc.execute(
        &id,
        Command::Pause {
            reason: Some("redteam breach".into()),
        },
        "user",
        None,
    )
    .unwrap();
    let resumed = svc.execute(&id, Command::Resume, "user", None).unwrap();
    assert_eq!(resumed.status, STATUS_RUNNING);
    assert!(resumed
        .pending_followup
        .as_deref()
        .unwrap_or("")
        .contains("unicode expansion"));
    assert!(resumed
        .stages
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "implement" | "verify" | "deliver"))
        .all(|s| s.iteration >= 1));

    svc.execute(
        &id,
        Command::Pause {
            reason: Some("stop again".into()),
        },
        "user",
        None,
    )
    .unwrap();
    let st_msg = svc
        .execute(
            &id,
            Command::SendMessage {
                text: "请把字符串先整体 to_lowercase 再折叠非字母字符".into(),
                model: None,
                thinking_level: None,
                approval_policy: None,
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(
        st_msg.pending_followup.as_deref(),
        Some("请把字符串先整体 to_lowercase 再折叠非字母字符")
    );

    svc.execute(
        &id,
        Command::Pause {
            reason: Some("manual".into()),
        },
        "user",
        None,
    )
    .unwrap();
    let id_clean = create(&svc, 1, None);
    svc.execute(&id_clean, Command::Start, "user", None)
        .unwrap();
    svc.execute(
        &id_clean,
        Command::Pause {
            reason: Some("manual".into()),
        },
        "user",
        None,
    )
    .unwrap();
    let plain = svc
        .execute(&id_clean, Command::Resume, "user", None)
        .unwrap();
    assert!(
        plain.pending_followup.is_none(),
        "manual resume without failed gates should not start delta followup"
    );
}

#[test]
fn redteam_and_architect_review_respect_explicit_policy_and_auto_mode() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    // auto mode (autonomy=3) + low risk MUST NOT force redteam.
    let created = svc
        .create(
            "p1".into(),
            "auto low risk".into(),
            "small edit".into(),
            Some("standard".into()),
            Some(3),
            json!({"confirmMode": "auto", "architectReview": false}),
            json!({}),
            "user",
            None,
        )
        .unwrap();
    let id = created.id.clone();
    assert!(!super::redteam::needs_redteam(&created));

    let card: super::events::TaskCard = serde_json::from_value(json!({
        "id": "T1",
        "objective": "high risk edit",
        "dependsOn": [],
        "writeScope": ["src/a.rs"],
        "risk": "high",
        "verifyLevel": 3
    }))
    .unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let st = svc
        .execute(
            &id,
            Command::AddTasks {
                plan_version: 1,
                tasks: vec![card],
            },
            "planner",
            None,
        )
        .unwrap();
    // architectReview=false skipped architect_review even for high risk!
    assert_eq!(
        st.gates
            .iter()
            .find(|g| g.name == "architect_review")
            .map(|g| g.status.as_str()),
        Some("skipped")
    );
    let mut with_high = st.clone();
    with_high.policy = json!({"confirmMode": "auto", "redteam": false});
    assert!(!super::redteam::needs_redteam(&with_high));
    with_high.policy = json!({"redteam": true});
    assert!(super::redteam::needs_redteam(&with_high));
}

#[test]
fn answer_triage_inbox_requeues_failed_task_with_guidance_instead_of_stalling() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(
            "p1".into(),
            "triage recovery".into(),
            "fix bug".into(),
            Some("quick".into()),
            Some(3),
            json!({"confirmMode": "auto"}),
            json!({}),
            "user",
            None,
        )
        .unwrap()
        .id;
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let card: super::events::TaskCard = serde_json::from_value(json!({
        "id": "T1",
        "objective": "update file",
        "dependsOn": [],
        "writeScope": ["src/lib.rs"],
        "risk": "low",
        "verifyLevel": 2
    }))
    .unwrap();
    let st = svc
        .execute(
            &id,
            Command::AddTasks {
                plan_version: 1,
                tasks: vec![card],
            },
            "planner",
            None,
        )
        .unwrap();
    let aid = st.attempts[0].id.clone();
    svc.execute(
        &id,
        Command::StartAttempt {
            attempt_id: aid.clone(),
            run_id: None,
            snap_start: None,
        },
        "runner",
        None,
    )
    .unwrap();
    let failed = svc
        .execute(
            &id,
            Command::FailAttempt {
                attempt_id: aid,
                reason: "worker produced no file changes".into(),
                infra: false,
            },
            "runner",
            None,
        )
        .unwrap();
    let triage_inbox = failed
        .inbox
        .iter()
        .find(|i| i.kind == "triage" && i.status == "open")
        .expect("triage inbox must be open")
        .id
        .clone();
    assert_eq!(failed.tasks[0].status, "failed");

    let recovered = svc
        .execute(
            &id,
            Command::AnswerInbox {
                item_id: triage_inbox,
                answer: json!("请直接写入 src/lib.rs"),
            },
            "user",
            None,
        )
        .unwrap();
    assert!(recovered
        .messages
        .iter()
        .any(|m| m.text.contains("请直接写入 src/lib.rs")));
    assert!(
        recovered.attempts.iter().any(|a| a.status == "queued"),
        "answering triage inbox must requeue failed task: {:?}",
        recovered.attempts
    );
}

#[test]
fn empty_write_scope_task_counts_as_verification_only() {
    let card: super::events::TaskCard = serde_json::from_value(json!({
        "id": "T3",
        "objective": "check output files",
        "dependsOn": [],
        "writeScope": [],
        "risk": "low",
        "verifyLevel": 1
    }))
    .unwrap();
    assert!(super::guard::is_verification_only(&card));
}

#[test]
fn key_mode_quick_mission_runs_without_plan_approval() {
    let forge = test_forge();
    let svc = MissionService::new(&forge);
    for (pipeline, waits) in [("quick", false), ("standard", true)] {
        let id = svc
            .create_started(
                "proj-1".into(),
                "".into(),
                "改一个文件".into(),
                Some(pipeline.into()),
                Some(1),
                json!({"confirmMode": "key"}),
                json!({}),
                "user",
                None,
            )
            .unwrap()
            .id;
        let task = serde_json::from_value(json!({
            "id": "T1", "objective": "do", "writeScope": ["a.txt"], "risk": "low"
        }))
        .unwrap();
        let state = svc
            .execute(
                &id,
                Command::AddTasks {
                    plan_version: 1,
                    tasks: vec![task],
                },
                "planner",
                None,
            )
            .unwrap();
        assert_eq!(state.status, STATUS_RUNNING);
        assert_eq!(
            state.attention(),
            waits.then_some(Attention::Approval),
            "{pipeline}"
        );
        assert_eq!(state.tasks[0].status == "running", !waits, "{pipeline}");
    }
}

#[test]
fn failed_task_asks_for_attention_and_can_be_retried_or_skipped() {
    let forge = test_forge();
    register_test_project(&forge);
    let dispatch = |route: &str, body: Value| api::dispatch(&forge, route, &body);
    let svc = MissionService::new(&forge);

    let fail_first_task = |tasks: Value| {
        let id = dispatch(
            "/mission/create",
            json!({"projectId": "proj-1", "objective": "x", "pipeline": "quick", "confirmMode": "auto",
                   "policy": {"confirmMode": "auto", "maxAgents": 1}}),
        )
        .unwrap()["mission"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        dispatch("/mission/tasks/add", json!({"id": id, "tasks": tasks})).unwrap();
        svc.execute(
            &id,
            Command::StartAttempt {
                attempt_id: "T1-a1".into(),
                run_id: None,
                snap_start: None,
            },
            "worker",
            None,
        )
        .unwrap();
        svc.execute(
            &id,
            Command::FailAttempt {
                attempt_id: "T1-a1".into(),
                reason: "boom".into(),
                infra: false,
            },
            "worker",
            None,
        )
        .unwrap();
        id
    };
    let detail =
        |id: &str| dispatch("/mission/detail", json!({"id": id})).unwrap()["mission"].clone();
    let failure_item = |id: &str| {
        detail(id)["inbox"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["status"] == "open")
            .cloned()
            .expect("open failure item")
    };
    let task = |name: &str, deps: Value| json!({"id": name, "objective": "do", "writeScope": [format!("{name}.txt")], "dependsOn": deps});

    // A lone task cannot be skipped; retry puts it back to work.
    let alone = fail_first_task(json!([task("T1", json!([]))]));
    assert_eq!(detail(&alone)["attention"], "failure");
    let listed = dispatch("/mission/list", json!({})).unwrap();
    assert_eq!(listed["missions"][0]["attention"], "failure");
    let item = failure_item(&alone);
    assert_eq!(item["actions"], json!(["retry"]));
    let answer = |id: &str, item: &Value, decision: &str| {
        dispatch(
            "/mission/inbox/answer",
            json!({"id": id, "inboxId": item["id"], "decision": decision}),
        )
    };
    assert!(answer(&alone, &item, "skip")
        .unwrap_err()
        .contains("cannot be skipped"));
    assert!(answer(&alone, &item, "pass")
        .unwrap_err()
        .contains("retry or skip"));
    // Repeated failures add a second report on the same task; one decision settles both.
    let replan = Command::OpenInbox {
        kind: "replan".into(),
        blocking: true,
        payload: json!({"taskId": "T1"}),
    };
    svc.execute(&alone, replan, "kernel", None).unwrap();
    answer(&alone, &item, "retry").unwrap();
    let retried = detail(&alone);
    assert_eq!(retried["attention"], Value::Null);
    assert_eq!(retried["tasks"][0]["status"], "running");

    // Skipping needs other work that does not depend on the failed task.
    let chained = fail_first_task(json!([task("T1", json!([])), task("T2", json!(["T1"]))]));
    assert_eq!(failure_item(&chained)["actions"], json!(["retry"]));

    let parallel = fail_first_task(json!([task("T1", json!([])), task("T2", json!([]))]));
    let item = failure_item(&parallel);
    assert_eq!(item["actions"], json!(["retry", "skip"]));
    answer(&parallel, &item, "skip").unwrap();
    let after = detail(&parallel);
    assert_eq!(after["tasks"][0]["status"], "stale");
    assert_eq!(after["tasks"][1]["status"], "running");
    assert_eq!(after["attention"], Value::Null);
}
