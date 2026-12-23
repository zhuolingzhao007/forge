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
    let find = |id: &str| {
        rows.iter()
            .find(|(run, _)| run.id.as_str() == id)
            .map(|(_, tid)| tid.clone())
    };
    assert_eq!(find("r1").as_deref(), Some("r1"));
    assert_eq!(find("r2").as_deref(), Some("r1"));
    assert_eq!(find("r3").as_deref(), Some("r3"));
}

#[test]
fn recent_runs_and_task_queries_scope_in_sql() {
    let storage = Storage::open_in_memory().unwrap();
    let mut p1 = sample_project("p1");
    p1.name = "Alpha".into();
    let mut p2 = sample_project("p2");
    p2.name = "Beta".into();
    storage.upsert_project(&p1).unwrap();
    storage.upsert_project(&p2).unwrap();
    let mut r1 = sample_run("r1", "p1");
    r1.created_at = 10;
    let mut r2 = sample_run("r2", "p1");
    r2.created_at = 20;
    let mut r3 = sample_run("r3", "p2");
    r3.created_at = 30;
    let mut noise = sample_run("noise", "p2");
    noise.created_at = 40;
    for run in [&r1, &r2, &r3, &noise] {
        storage.insert_run(run).unwrap();
    }
    storage.set_run_thread_id("r1", "r1").unwrap();
    storage.set_run_thread_id("r2", "r1").unwrap();
    storage.set_run_thread_id("r3", "r3").unwrap();
    storage.set_run_thread_id("noise", "noise").unwrap();

    let recent = storage.list_recent_runs_with_project(3).unwrap();
    assert_eq!(
        recent
            .iter()
            .map(|(run, _, _)| run.id.as_str())
            .collect::<Vec<_>>(),
        vec!["noise", "r3", "r2"]
    );
    assert_eq!(recent[0].2, "Beta");
    assert_eq!(recent[2].2, "Alpha");

    let task = storage.list_runs_for_task("r1", 10).unwrap();
    assert_eq!(
        task.iter()
            .map(|(run, tid)| (run.id.as_str(), tid.as_str()))
            .collect::<Vec<_>>(),
        vec![("r2", "r1"), ("r1", "r1")]
    );
    assert_eq!(storage.list_runs_for_task("r3", 10).unwrap().len(), 1);
}

#[test]
fn task_and_recent_queries_fall_back_to_run_id_for_threadless_runs() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    storage.insert_run(&sample_run("solo", "p1")).unwrap();

    let recent = storage.list_recent_runs_with_project(10).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].0.id.as_str(), "solo");
    assert_eq!(recent[0].1, "solo");
    assert_eq!(recent[0].2, "demo");

    let task = storage.list_runs_for_task("solo", 10).unwrap();
    assert_eq!(task.len(), 1);
    assert_eq!(task[0].0.id.as_str(), "solo");
    assert_eq!(task[0].1, "solo");

    assert!(storage
        .list_runs_for_task("missing", 10)
        .unwrap()
        .is_empty());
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
    assert_eq!(
        count("SELECT COUNT(*) FROM runs WHERE id IN ('r1','r2')"),
        0
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM tasks WHERE run_id IN ('r1','r2')"),
        0
    );
    assert_eq!(count("SELECT COUNT(*) FROM attempts"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM task_dependencies"), 0);
    assert_eq!(
        count("SELECT COUNT(*) FROM tool_calls WHERE run_id IN ('r1','r2')"),
        0
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM events WHERE run_id IN ('r1','r2')"),
        0
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM observations WHERE run_id IN ('r1','r2')"),
        0
    );
    assert_eq!(count("SELECT COUNT(*) FROM opportunity_observations"), 0);
    assert_eq!(
        count("SELECT COUNT(*) FROM execution_manifests WHERE run_id IN ('r1','r2')"),
        0
    );
    assert_eq!(count("SELECT COUNT(*) FROM runs WHERE id='keep'"), 1);
    assert_eq!(count("SELECT COUNT(*) FROM events WHERE run_id='keep'"), 1);
}

#[test]
fn run_detail_transcript_survives_more_than_500_events_and_interleaved_runs() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    let run = sample_run("r1", "p1");
    let other = sample_run("r2", "p1");
    storage.insert_run(&run).unwrap();
    storage.insert_run(&other).unwrap();
    let event = |run_id: &str, kind: &str, payload: &str| NewEvent {
        project_id: Some("p1".into()),
        run_id: Some(run_id.into()),
        task_id: None,
        attempt_id: None,
        event_type: kind.into(),
        payload_json: payload.into(),
    };
    for i in 0..600 {
        storage
            .append_event(event("r1", "agent.toolStarted", &format!(r#"{{"i":{i}}}"#)))
            .unwrap();
    }
    storage
        .append_event(event(
            "r1",
            "agent.transcript",
            r#"{"text":"answer-r1","segments":[{"type":"text","text":"answer-r1"}]}"#,
        ))
        .unwrap();
    storage
        .append_event(event(
            "r2",
            "agent.transcript",
            r#"{"text":"answer-r2","segments":[{"type":"text","text":"answer-r2"}]}"#,
        ))
        .unwrap();
    storage
        .append_event(event("r1", "thread.compacted", r#"{"segment":{"type":"compaction","reason":"manual","summary":"one"},"contextUsage":{"used":10}}"#))
        .unwrap();
    storage
        .append_event(event("r1", "thread.compacted", r#"{"segment":{"type":"compaction","reason":"manual","summary":"two"},"contextUsage":{"used":20}}"#))
        .unwrap();
    for i in 0..600 {
        storage
            .append_event(event(
                "r1",
                "agent.toolFinished",
                &format!(r#"{{"i":{i}}}"#),
            ))
            .unwrap();
    }

    let (run_row, transcript, compactions) = storage.run_detail_transcript("r1").unwrap();
    assert_eq!(run_row.unwrap().id.as_str(), "r1");
    let transcript = transcript.unwrap();
    let payload: serde_json::Value = serde_json::from_str(&transcript.payload_json).unwrap();
    assert_eq!(payload["text"], "answer-r1");
    assert_eq!(compactions.len(), 2);
    assert!(compactions[0].seq < compactions[1].seq);

    let (_, other_transcript, other_compactions) = storage.run_detail_transcript("r2").unwrap();
    let other_payload: serde_json::Value =
        serde_json::from_str(&other_transcript.unwrap().payload_json).unwrap();
    assert_eq!(other_payload["text"], "answer-r2");
    assert!(other_compactions.is_empty());
}
