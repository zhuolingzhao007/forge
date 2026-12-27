use super::*;

fn sample_project() -> Project {
    Project {
        id: ProjectId::new(),
        name: "demo".into(),
        root: "/tmp/demo".into(),
        created_at: now_millis(),
        updated_at: now_millis(),
    }
}

#[test]
fn migrations_apply_once_and_roundtrip_run_and_events() {
    let storage = Storage::open_in_memory().unwrap();
    assert_eq!(
        storage.applied_migrations().unwrap().len(),
        MIGRATIONS.len()
    );
    let project = sample_project();
    storage.upsert_project(&project).unwrap();
    let run = Run {
        id: RunId::new(),
        project_id: project.id.clone(),
        request: "fix bug".into(),
        strategy: ExecutionStrategy::Focused,
        status: RunStatus::Executing,
        risk: RiskLevel::Low,
        base_revision: Some("abc".into()),
        plan_revision: 0,
        created_at: now_millis(),
        updated_at: now_millis(),
    };
    storage.insert_run(&run).unwrap();
    let seq = storage
        .append_event(NewEvent {
            project_id: Some(project.id.to_string()),
            run_id: Some(run.id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "run.created".into(),
            payload_json: "{}".into(),
        })
        .unwrap();
    assert!(seq > 0);
    let loaded = storage.get_run(run.id.as_str()).unwrap().unwrap();
    assert_eq!(loaded.status, RunStatus::Executing);
    let events = storage.list_events(Some(run.id.as_str()), 0, 10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "run.created");
}

#[test]
fn migration_0034_marks_only_legacy_running_missions_for_takeover() {
    let storage = Storage::open_in_memory().unwrap();
    storage.conn.lock().unwrap().execute_batch(
        "DROP TABLE mission_leases;
         DELETE FROM schema_migrations WHERE version = '0034_mission_leases';
         INSERT INTO missions (id, project_id, title, objective, pipeline, status, created_at, updated_at)
         VALUES ('live', 'p', 't', 'o', 'standard', 'running', 1, 1),
                ('idle', 'p', 't', 'o', 'standard', 'paused', 1, 1);",
    ).unwrap();
    storage.migrate().unwrap();
    assert_eq!(storage.mission_recovery_ids(true).unwrap(), ["live"]);
    let lease = storage
        .acquire_mission_lease("live", 30_000)
        .unwrap()
        .unwrap();
    assert!(lease.interrupted);
    storage.migrate().unwrap();
    assert!(storage.mission_recovery_ids(true).unwrap().is_empty());
    assert!(storage.release_mission_lease(&lease).unwrap());
    assert!(storage.mission_recovery_ids(false).unwrap().is_empty());
    let next = storage
        .acquire_mission_lease("live", 30_000)
        .unwrap()
        .unwrap();
    assert!(!next.interrupted);
    assert!(next.generation > lease.generation);
}

#[test]
fn migration_0032_repairs_legacy_single_column_projection_pk() {
    let storage = Storage::open_in_memory().unwrap();
    storage
        .conn
        .lock()
        .unwrap()
        .execute_batch(
            "DROP TABLE p_stages;
             DROP TABLE p_tasks;
             DROP TABLE p_attempts;
             DROP TABLE p_gates;
             DROP TABLE p_inbox;
             CREATE TABLE p_stages (id TEXT PRIMARY KEY, mission_id TEXT NOT NULL, kind TEXT NOT NULL, seq INTEGER NOT NULL, status TEXT NOT NULL, iteration INTEGER NOT NULL DEFAULT 0, checkpoint TEXT);
             CREATE TABLE p_tasks (id TEXT PRIMARY KEY, mission_id TEXT NOT NULL, plan_version INTEGER NOT NULL, card TEXT NOT NULL, status TEXT NOT NULL, risk TEXT NOT NULL, verify_level INTEGER NOT NULL DEFAULT 2, attempts INTEGER NOT NULL DEFAULT 0, branch TEXT, est TEXT);
             CREATE TABLE p_attempts (id TEXT PRIMARY KEY, mission_id TEXT NOT NULL, task_id TEXT, stage_id TEXT, role TEXT NOT NULL, profile TEXT NOT NULL, model TEXT, variant TEXT, status TEXT NOT NULL, run_id TEXT, snap_start TEXT, snap_end TEXT, tokens INTEGER NOT NULL DEFAULT 0, cost REAL NOT NULL DEFAULT 0, started_at INTEGER, ended_at INTEGER);
             CREATE TABLE p_gates (id TEXT PRIMARY KEY, mission_id TEXT NOT NULL, stage_id TEXT NOT NULL, seq INTEGER NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, status TEXT NOT NULL, attempt INTEGER NOT NULL DEFAULT 0, result TEXT, decided_by TEXT);
             CREATE TABLE p_inbox (id TEXT PRIMARY KEY, mission_id TEXT NOT NULL, kind TEXT NOT NULL, blocking INTEGER NOT NULL, payload TEXT NOT NULL, status TEXT NOT NULL, answer TEXT, created_at INTEGER NOT NULL, answered_at INTEGER);
             INSERT INTO p_stages (id, mission_id, kind, seq, status) VALUES ('standard:plan', 'm-old', 'plan', 0, 'passed');
             DELETE FROM schema_migrations WHERE version = '0032_mission_projection_pk';",
        )
        .unwrap();
    storage.migrate().unwrap();

    let make_mission = |id: &str| crate::mission_store::MissionRow {
        id: id.into(),
        project_id: "p1".into(),
        parent_id: None,
        fork_seq: None,
        title: "t".into(),
        objective: "o".into(),
        pipeline: "standard".into(),
        autonomy: 1,
        status: "draft".into(),
        pause_reason: None,
        priority: 0,
        policy_json: "{}".into(),
        budget_json: "{}".into(),
        playbook_id: None,
        trigger_id: None,
        created_at: 1,
        updated_at: 1,
        finished_at: None,
        archived_at: None,
    };
    for id in ["m-old", "m-new"] {
        let projections = crate::mission_store::MissionProjections {
            stages: vec![crate::mission_store::StageRow {
                id: "standard:plan".into(),
                mission_id: id.into(),
                kind: "plan".into(),
                seq: 0,
                status: "pending".into(),
                iteration: 0,
                checkpoint: None,
            }],
            ..Default::default()
        };
        storage
            .mission_commit(&make_mission(id), &[], &projections)
            .unwrap();
    }
    let count: i64 = storage
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM p_stages WHERE id = 'standard:plan'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn agent_session_roundtrip() {
    let storage = Storage::open_in_memory().unwrap();
    let record = AgentSessionRecord {
        id: "sess-1".into(),
        project_id: Some("p".into()),
        run_id: Some("r".into()),
        workspace_root: "/tmp/p".into(),
        session_file: Some("/tmp/p/sessions/sess-1/0.jsonl".into()),
        model_provider: Some("magpie".into()),
        model_id: Some("free".into()),
        created_at: 1,
        updated_at: 1,
    };
    storage.upsert_agent_session(&record).unwrap();
    let loaded = storage.get_agent_session("sess-1").unwrap().unwrap();
    assert_eq!(loaded.workspace_root, "/tmp/p");
    assert_eq!(storage.list_agent_sessions(5).unwrap().len(), 1);
}

#[test]
fn foreign_keys_reject_unknown_project() {
    let storage = Storage::open_in_memory().unwrap();
    let run = Run {
        id: RunId::new(),
        project_id: ProjectId::from("missing"),
        request: "x".into(),
        strategy: ExecutionStrategy::Direct,
        status: RunStatus::Created,
        risk: RiskLevel::Low,
        base_revision: None,
        plan_revision: 0,
        created_at: 0,
        updated_at: 0,
    };
    assert!(storage.insert_run(&run).is_err());
}

#[test]
fn migration_detaches_team_runs_from_conversation_threads() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project();
    storage.upsert_project(&project).unwrap();
    let make_run = |request: &str, strategy: ExecutionStrategy| {
        let run = Run {
            id: RunId::new(),
            project_id: project.id.clone(),
            request: request.into(),
            strategy,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.insert_run(&run).unwrap();
        run
    };
    let chat = make_run("chat", ExecutionStrategy::Focused);
    let team = make_run("团队任务：ship", ExecutionStrategy::Parallel);
    let planned = make_run("planned follow-up", ExecutionStrategy::Planned);
    for run in [&chat, &team, &planned] {
        storage
            .set_run_thread_id(run.id.as_str(), chat.id.as_str())
            .unwrap();
    }
    storage
        .append_event(NewEvent {
            project_id: Some(project.id.to_string()),
            run_id: Some(team.id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "team.plan".into(),
            payload_json: "{}".into(),
        })
        .unwrap();
    // Re-apply only the team-task migration to the seeded state.
    storage
        .conn
        .lock()
        .unwrap()
        .execute(
            "DELETE FROM schema_migrations WHERE version = '0024_team_tasks'",
            [],
        )
        .unwrap();
    storage.migrate().unwrap();
    assert_eq!(
        storage
            .get_run_thread_id(team.id.as_str())
            .unwrap()
            .as_deref(),
        Some(team.id.as_str())
    );
    assert_eq!(
        storage
            .get_run_thread_id(chat.id.as_str())
            .unwrap()
            .as_deref(),
        Some(chat.id.as_str())
    );
    assert_eq!(
        storage
            .get_run_thread_id(planned.id.as_str())
            .unwrap()
            .as_deref(),
        Some(chat.id.as_str())
    );
}

#[test]
fn mission_delete_removes_mission_projections_and_events_only_for_target() {
    let storage = Storage::open_in_memory().unwrap();
    let make_mission = |id: &str| crate::mission_store::MissionRow {
        id: id.into(), project_id: "p1".into(), parent_id: None, fork_seq: None,
        title: "t".into(), objective: "o".into(), pipeline: "quick".into(), autonomy: 1,
        status: "completed".into(), pause_reason: None, priority: 0, policy_json: "{}".into(),
        budget_json: "{}".into(), playbook_id: None, trigger_id: None, created_at: 1, updated_at: 1,
        finished_at: Some(2), archived_at: None,
    };
    for id in ["md-1", "md-2"] {
        let projections = crate::mission_store::MissionProjections {
            stages: vec![crate::mission_store::StageRow {
                id: "quick:plan".into(), mission_id: id.into(), kind: "plan".into(), seq: 0,
                status: "passed".into(), iteration: 0, checkpoint: None,
            }],
            ..Default::default()
        };
        storage.mission_commit(&make_mission(id), &[], &projections).unwrap();
        storage.mission_trace_append(id, "T1-a1", 10, "text", None, "hi").unwrap();
    }
    assert!(storage.mission_delete("md-1").unwrap());
    assert!(!storage.mission_delete("md-1").unwrap());
    assert!(storage.mission_get("md-1").unwrap().is_none());
    assert!(storage.mission_get("md-2").unwrap().is_some());
    assert_eq!(storage.mission_trace_list("md-2", 0, 10).unwrap().len(), 1);
}
