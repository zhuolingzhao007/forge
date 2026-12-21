use super::*;

fn sample_project(id: &str) -> Project {
    Project {
        id: ProjectId::from(id),
        name: "demo".into(),
        root: format!("/tmp/{id}"),
        created_at: 1,
        updated_at: 1,
    }
}

fn sample_run(id: &str, project_id: &str) -> Run {
    Run {
        id: RunId::from(id),
        project_id: ProjectId::from(project_id),
        request: format!("task {id}"),
        strategy: ExecutionStrategy::Focused,
        status: RunStatus::Completed,
        risk: RiskLevel::Low,
        base_revision: None,
        plan_revision: 0,
        created_at: 10,
        updated_at: 20,
    }
}

#[test]
fn thread_ids_group_runs_and_fall_back_to_run_id() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    let first = sample_run("r1", "p1");
    let second = sample_run("r2", "p1");
    let solo = sample_run("r3", "p1");
    storage.insert_run(&first).unwrap();
    storage.insert_run(&second).unwrap();
    storage.insert_run(&solo).unwrap();
    storage.set_run_thread_id("r1", "r1").unwrap();
    storage.set_run_thread_id("r2", "r1").unwrap();

    let rows = storage.list_runs_with_thread(Some("p1"), 10).unwrap();
    let find = |id: &str| rows.iter().find(|(run, _)| run.id.as_str() == id).map(|(_, tid)| tid.clone());
    assert_eq!(find("r1").as_deref(), Some("r1"));
    assert_eq!(find("r2").as_deref(), Some("r1"));
    assert_eq!(find("r3").as_deref(), Some("r3"));
}

#[test]
fn delete_runs_removes_owned_rows_and_keeps_other_runs() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    storage.insert_run(&sample_run("r1", "p1")).unwrap();
    storage.insert_run(&sample_run("r2", "p1")).unwrap();
    storage.insert_run(&sample_run("keep", "p1")).unwrap();
    storage.set_run_thread_id("r1", "r1").unwrap();
    storage.set_run_thread_id("r2", "r1").unwrap();
    storage.set_run_thread_id("keep", "other").unwrap();

    let conn = storage.conn.lock().unwrap();
    for run_id in ["r1", "r2"] {
        conn.execute(
            "INSERT INTO tasks(id, run_id, objective, kind, status, profile, config_json, created_at, updated_at) VALUES (?1, ?2, 'x', 'implement', 'pending', 'p', '{}', 1, 1)",
            params![format!("task-{run_id}"), run_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO attempts(id, task_id, attempt_number, status, started_at) VALUES (?1, ?2, 1, 'completed', 1)",
            params![format!("attempt-{run_id}"), format!("task-{run_id}")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tool_calls(id, session_id, run_id, name, arguments_json, success, duration_ms, created_at) VALUES (?1, 's', ?2, 'read_file', '{}', 1, 5, 1)",
            params![format!("call-{run_id}"), run_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO events(event_id, project_id, run_id, event_type, payload_json, created_at) VALUES (?1, 'p1', ?2, 'run.completed', '{}', 1)",
            params![format!("evt-{run_id}"), run_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO observations(id, run_id, kind, fingerprint, severity, created_at) VALUES (?1, ?2, 'failure', 'fp', 2, 1)",
            params![format!("obs-{run_id}"), run_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO execution_manifests(run_id, manifest_json, fingerprint, created_at) VALUES (?1, '{}', 'fp', 1)",
            params![run_id],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO task_dependencies(task_id, dependency_id) VALUES ('task-r1', 'task-r2')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO improvement_opportunities(id, opportunity_key, category, observation_kind, fingerprint, occurrence_count, distinct_runs, confidence, estimated_benefit_json, status, revision, created_at, updated_at) VALUES ('op1', 'k', 'reliability', 'failure', 'fp', 1, 2, 0.5, '{}', 'open', 0, 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO opportunity_observations(opportunity_id, observation_id) VALUES ('op1', 'obs-r1')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO events(event_id, project_id, run_id, event_type, payload_json, created_at) VALUES ('evt-keep', 'p1', 'keep', 'run.completed', '{}', 1)",
        [],
    )
    .unwrap();
    drop(conn);

    let deleted = storage.delete_runs(&["r1".into(), "r2".into()]).unwrap();
    assert_eq!(deleted, 2);

    let conn = storage.conn.lock().unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(count("SELECT COUNT(*) FROM runs WHERE id IN ('r1','r2')"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM tasks WHERE run_id IN ('r1','r2')"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM attempts"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM task_dependencies"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM tool_calls WHERE run_id IN ('r1','r2')"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM events WHERE run_id IN ('r1','r2')"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM observations WHERE run_id IN ('r1','r2')"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM opportunity_observations"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM execution_manifests WHERE run_id IN ('r1','r2')"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM runs WHERE id='keep'"), 1);
    assert_eq!(count("SELECT COUNT(*) FROM events WHERE run_id='keep'"), 1);
}
