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
fn concurrent_first_open_rebind_and_replacement_keep_history_separate() {
    let base = std::env::temp_dir().join(format!("forge-register-{}", uuid::Uuid::new_v4()));
    let root = base.join("workspace");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let db = base.join("forge.db");
    let barrier = std::sync::Barrier::new(4);
    let open = || {
        let mut candidate = sample_project();
        candidate.root = root.to_str().unwrap().to_owned();
        barrier.wait();
        Storage::open(&db)
            .unwrap()
            .register_project(&candidate, None)
            .unwrap()
    };
    let opened = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(open)).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
    });
    let store = Storage::open(&db).unwrap();
    let projects = store.list_projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert!(opened.iter().all(|p| p.id == projects[0].id));
    let id = projects[0].id.as_str();
    store
        .insert_context_source(&projects[0].root, "old", "file", 4, 0, &[(1, "demo".into())])
        .unwrap();
    let search = |store: &Storage, root: &str| {
        store.search_context_chunks(root, &["demo".into()], None, None, 1).unwrap()
    };
    let moved = root.with_file_name("renamed");
    std::fs::rename(&root, &moved).unwrap();
    assert!(store.project_for_workspace(id).is_err());
    std::fs::create_dir(&root).unwrap();
    let mut replacement = sample_project();
    replacement.root = root.to_str().unwrap().into();
    assert!(matches!(
        store.register_project(&replacement, None),
        Err(StorageError::ProjectReplaced)
    ));
    assert!(store.rebind_project(id, &replacement.root).is_err());
    let new = store.register_project(&replacement, Some(id)).unwrap();
    assert_ne!(new.id.as_str(), id);
    assert_eq!(store.context_stats(&new.root).unwrap().source_count, 0);
    assert!(search(&store, &new.root).is_empty());
    drop(store);
    let store = Storage::open(&db).unwrap();
    assert!(store.project_for_workspace(id).is_err());
    let detached = store
        .list_projects()
        .unwrap()
        .into_iter()
        .find(|p| p.id.as_str() == id)
        .unwrap();
    assert_eq!(detached.root, format!("forge:detached:{id}"));
    assert!(store.find_project_by_root(&detached.root).unwrap().is_none());
    let old = store.rebind_project(id, moved.to_str().unwrap()).unwrap();
    assert_eq!(old.id.as_str(), id);
    assert_eq!(store.context_stats(&old.root).unwrap().source_count, 1);
    assert_eq!(search(&store, &old.root).len(), 1);
    assert_eq!(store.project_for_workspace(id).unwrap().root, old.root);
    assert_eq!(store.find_project_by_root(&new.root).unwrap().unwrap().id, new.id);
    drop(store);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn legacy_projects_get_stamped_and_detect_replaced_git_metadata() {
    let root = std::env::temp_dir().join(format!("forge-legacy-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let mut project = sample_project();
    project.root = root.to_str().unwrap().to_owned();
    let id = project.id.as_str();
    let store = Storage::open_in_memory().unwrap();
    store.upsert_project(&project).unwrap();
    assert_eq!(store.project_for_workspace(id).unwrap().root, project.root);
    std::fs::create_dir(root.join(".git")).unwrap();
    assert_eq!(store.register_project(&project, None).unwrap().id, project.id);
    std::fs::rename(root.join(".git"), root.join("old_git")).unwrap();
    std::fs::create_dir(root.join(".git")).unwrap();
    assert!(matches!(
        store.project_for_workspace(id),
        Err(StorageError::ProjectReplaced)
    ));
    assert!(matches!(
        store.find_project_by_root(&project.root),
        Err(StorageError::ProjectReplaced)
    ));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn migration_recovery_rejects_a_different_default_even_when_it_only_adds_a_space() {
    let store = Storage::open_in_memory().unwrap();
    store
        .conn
        .lock()
        .unwrap()
        .execute_batch(
            "DELETE FROM schema_migrations WHERE version='0033_opportunity_project_scope';
         DROP INDEX idx_improvement_opportunities_project;
         ALTER TABLE improvement_opportunities DROP COLUMN project_id;
         ALTER TABLE improvement_opportunities ADD COLUMN project_id TEXT NOT NULL DEFAULT ' ';",
        )
        .unwrap();
    assert!(
        matches!(store.migrate(), Err(StorageError::InvalidValue(e)) if e.contains("improvement_opportunities.project_id"))
    );
}

#[test]
fn recover_interrupted_migrations_only_when_schema_matches() {
    let base = std::env::temp_dir().join(format!("forge-migrate-{}", uuid::Uuid::new_v4()));
    let db = base.join("forge.db");
    let storage = Storage::open(&db).unwrap();
    storage.conn.lock().unwrap().execute_batch(
        "DELETE FROM schema_migrations WHERE version BETWEEN '0021' AND '0034' OR version='0036_project_workspaces';
         DROP INDEX idx_improvement_opportunities_project;
         CREATE INDEX idx_improvement_opportunities_project ON improvement_opportunities(status);",
    ).unwrap();
    drop(storage);
    assert!(
        matches!(Storage::open(&db), Err(StorageError::InvalidValue(e)) if e.contains("idx_improvement_opportunities_project"))
    );
    let conn = Connection::open(&db).unwrap();
    let migrated: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version BETWEEN '0021' AND '0034')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!migrated);
    conn.execute_batch("DROP INDEX idx_improvement_opportunities_project;")
        .unwrap();
    drop(conn);
    for _ in 0..2 {
        let store = Storage::open(&db).unwrap();
        assert_eq!(store.applied_migrations().unwrap().len(), MIGRATIONS.len());
        let conn = store.conn.lock().unwrap();
        let integrity: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0)).unwrap();
        assert_eq!(integrity, "ok");
        assert!(conn
            .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .optional()
            .unwrap()
            .is_none());
        assert_eq!(
            conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
    }
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn failed_symbol_replacement_rolls_back_entire_snapshot_and_can_be_retried() {
    let base = std::env::temp_dir().join(format!("forge-publish-{}", uuid::Uuid::new_v4()));
    let db = base.join("forge.db");
    let storage = Storage::open(&db).unwrap();
    let update = |name: &str, generation| IndexUpdate {
        project_id: "p".into(),
        root: "/tmp/p".into(),
        base_generation: generation,
        components: vec![],
        removed: vec![],
        fingerprint: name.into(),
        changed: vec![(
            IndexedFileRecord {
                project_id: "p".into(),
                relative_path: "a.rs".into(),
                content_hash: name.into(),
                size_bytes: 10,
                language: Some("rust".into()),
                component_id: None,
                indexed_at: now_millis(),
            },
            vec![SymbolRecord {
                project_id: "p".into(),
                path: "a.rs".into(),
                line: 1,
                name: name.into(),
                kind: "fn".into(),
                container: None,
            }],
        )],
    };
    storage.publish_index(&update("old", 0)).unwrap();
    storage.conn.lock().unwrap().execute_batch(
        "CREATE TEMP TRIGGER stop_insert BEFORE INSERT ON project_symbols BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    ).unwrap();
    assert!(storage.publish_index(&update("new", 1)).is_err());
    drop(storage);
    let storage = Storage::open(&db).unwrap();
    assert_eq!(storage.index_generation("p").unwrap(), 1);
    assert_eq!(storage.list_indexed_files("p").unwrap()[0].content_hash, "old");
    assert_eq!(storage.search_symbols("p", "old", 10).unwrap().len(), 1);
    storage.publish_index(&update("new", 1)).unwrap();
    assert!(storage.publish_index(&update("late", 1)).is_err());
    assert!(storage.search_symbols("p", "old", 10).unwrap().is_empty());
    assert_eq!(storage.search_symbols("p", "new", 10).unwrap().len(), 1);
    drop(storage);
    std::fs::remove_dir_all(base).unwrap();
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
