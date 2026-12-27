use super::*;

fn state(run_id: &str) -> RunResumeState {
    RunResumeState {
        run_id: run_id.into(),
        kind: "run".into(),
        generation: 1,
        runtime_bundle_id: None,
        phase: "created".into(),
        session_id: None,
        workspace_root: "/tmp/ws".into(),
        workspace_snapshot_id: None,
        plan_revision: 0,
        last_event_seq: 0,
        resume_payload_json: "{}".into(),
        status: "active".into(),
        created_at: 10,
        updated_at: 10,
    }
}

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
        status: RunStatus::Executing,
        risk: RiskLevel::Low,
        base_revision: None,
        plan_revision: 0,
        created_at: 10,
        updated_at: 20,
    }
}

#[test]
fn resume_state_and_checkpoints_roundtrip_with_monotonic_sequences() {
    let storage = Storage::open_in_memory().unwrap();
    let mut st = state("r1");
    storage.upsert_run_resume_state(&st).unwrap();
    let loaded = storage.get_run_resume_state("r1").unwrap().unwrap();
    assert_eq!(loaded, st);

    let first = storage
        .append_run_checkpoint(
            "r1",
            "session_created",
            None,
            Some("session-r1"),
            Some("snap-1"),
            r#"{"restore":true}"#,
        )
        .unwrap();
    let second = storage
        .append_run_checkpoint(
            "r1",
            "tool_started",
            None,
            Some("session-r1"),
            None,
            r#"{"tool":"read_file"}"#,
        )
        .unwrap();
    assert_eq!(first.sequence, 1);
    assert_eq!(second.sequence, 2);
    assert_eq!(storage.list_run_checkpoints("r1", 10).unwrap().len(), 2);
    let latest = storage.latest_run_checkpoint("r1").unwrap().unwrap();
    assert_eq!(latest.phase, "tool_started");
    assert_eq!(latest.sequence, 2);

    st.phase = "executing".into();
    st.generation = 2;
    st.updated_at = 20;
    storage.upsert_run_resume_state(&st).unwrap();
    assert_eq!(
        storage
            .get_run_resume_state("r1")
            .unwrap()
            .unwrap()
            .generation,
        2
    );
    assert_eq!(storage.list_run_resume_states(10).unwrap().len(), 1);

    storage.delete_run_resume_state("r1").unwrap();
    assert!(storage.get_run_resume_state("r1").unwrap().is_none());
}

#[test]
fn lease_contention_expiry_renew_and_generation_fencing() {
    let storage = Storage::open_in_memory().unwrap();
    let lease = storage
        .acquire_run_lease("r1", "owner-a", Some(42), 1, 60_000)
        .unwrap()
        .unwrap();
    assert_eq!(lease.owner, "owner-a");
    assert_eq!(lease.generation, 1);

    // A different live owner cannot steal the lease.
    assert!(storage
        .acquire_run_lease("r1", "owner-b", Some(43), 1, 60_000)
        .unwrap()
        .is_none());
    // The same owner can renew/re-acquire.
    assert!(storage
        .acquire_run_lease("r1", "owner-a", Some(42), 1, 60_000)
        .unwrap()
        .is_some());

    assert!(storage.renew_run_lease("r1", "owner-a", 1, 60_000).unwrap());
    assert!(!storage.renew_run_lease("r1", "owner-a", 2, 60_000).unwrap());

    // A generation bump fences stale checkpoint writers through lease generation.
    assert!(storage
        .update_run_lease_generation("r1", "owner-a", 2)
        .unwrap());
    assert_eq!(storage.get_run_lease("r1").unwrap().unwrap().generation, 2);
    assert!(!storage.renew_run_lease("r1", "owner-a", 1, 60_000).unwrap());
    assert!(!storage.release_run_lease("r1", "owner-a", 1).unwrap());
    assert!(storage.release_run_lease("r1", "owner-a", 2).unwrap());
    assert!(storage.get_run_lease("r1").unwrap().is_none());

    // An expired lease is reclaimable by another owner.
    storage
        .acquire_run_lease("r1", "owner-a", Some(42), 1, 1)
        .unwrap()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let reclaimed = storage
        .acquire_run_lease("r1", "owner-b", Some(43), 2, 60_000)
        .unwrap()
        .unwrap();
    assert_eq!(reclaimed.owner, "owner-b");
    assert_eq!(reclaimed.generation, 2);
    assert!(storage.release_run_lease_any("r1").unwrap());
    assert!(storage.get_run_lease("r1").unwrap().is_none());
}

#[test]
fn deleting_runs_cleans_resume_state_checkpoints_and_leases() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    let run = sample_run("r1", "p1");
    storage.insert_run(&run).unwrap();
    storage.upsert_run_resume_state(&state("r1")).unwrap();
    storage
        .append_run_checkpoint("r1", "created", None, None, None, "{}")
        .unwrap();
    storage
        .acquire_run_lease("r1", "owner-a", None, 1, 60_000)
        .unwrap()
        .unwrap();

    assert_eq!(storage.delete_runs(&["r1".into()]).unwrap(), 1);
    assert!(storage.get_run_resume_state("r1").unwrap().is_none());
    assert!(storage.list_run_checkpoints("r1", 10).unwrap().is_empty());
    assert!(storage.get_run_lease("r1").unwrap().is_none());
}

#[test]
fn execution_start_and_finish_roll_back_if_the_resume_write_fails() {
    let storage = Storage::open_in_memory().unwrap();
    storage.upsert_project(&sample_project("p")).unwrap();
    let run = sample_run("r", "p");
    let start = || {
        storage.start_run_execution(
            &run,
            "thread",
            "session",
            "/tmp/ws",
            &serde_json::json!({}),
            "owner",
            60_000,
        )
    };
    storage
        .conn
        .lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_start BEFORE INSERT ON run_resume_state
         BEGIN SELECT RAISE(ABORT, 'reject start'); END;",
        )
        .unwrap();
    assert!(start().is_err());
    assert!(storage.get_run("r").unwrap().is_none());
    assert!(storage.get_run_lease("r").unwrap().is_none());
    assert!(storage.list_events(Some("r"), 0, 10).unwrap().is_empty());
    assert!(storage.list_run_checkpoints("r", 10).unwrap().is_empty());
    storage
        .conn
        .lock()
        .unwrap()
        .execute_batch(
            "DROP TRIGGER reject_start;
         CREATE TRIGGER reject_finish BEFORE UPDATE ON run_resume_state
         WHEN NEW.status='completed' BEGIN SELECT RAISE(ABORT, 'reject finish'); END;",
        )
        .unwrap();
    start().unwrap();
    let cursor = storage.latest_event_seq().unwrap();
    let finish = || {
        storage.commit_run_completion_fenced(
            "r",
            "owner",
            1,
            "completed",
            "completed",
            "{}",
            "run.completed",
            "{}",
            "{}",
        )
    };
    assert!(finish().is_err());
    assert_eq!(
        storage.get_run("r").unwrap().unwrap().status,
        RunStatus::Executing
    );
    assert_eq!(
        storage.get_run_resume_state("r").unwrap().unwrap().status,
        "active"
    );
    assert_eq!(storage.latest_event_seq().unwrap(), cursor);
    assert_eq!(storage.list_run_checkpoints("r", 10).unwrap().len(), 1);
    storage
        .conn
        .lock()
        .unwrap()
        .execute_batch("DROP TRIGGER reject_finish")
        .unwrap();
    finish().unwrap();
    assert_eq!(
        storage.get_run("r").unwrap().unwrap().status,
        RunStatus::Completed
    );
    assert_eq!(
        storage.get_run_resume_state("r").unwrap().unwrap().status,
        "completed"
    );
}

#[test]
fn completion_and_pause_are_fenced_by_lease_owner() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    let run = sample_run("r1", "p1");
    storage.insert_run(&run).unwrap();
    storage.upsert_run_resume_state(&state("r1")).unwrap();
    storage
        .acquire_run_lease("r1", "owner-a", Some(1), 1, 60_000)
        .unwrap()
        .unwrap();

    // A live lease protects the run from manual pause.
    let paused = storage.pause_run_atomic("r1").unwrap();
    assert_eq!(paused.outcome, RunPauseOutcome::Running);
    assert_eq!(
        storage.get_run("r1").unwrap().unwrap().status,
        RunStatus::Executing
    );
    assert!(storage.get_run_lease("r1").unwrap().is_some());

    // Another owner cannot write checkpoints or complete the run.
    assert!(storage
        .checkpoint_run_fenced("r1", "owner-b", 1, "x", None, None, None, "{}")
        .is_err());
    assert!(storage
        .checkpoint_run_fenced("r1", "owner-a", 1, "x", None, None, None, "{}")
        .is_ok());
    let transcript = r#"{"text":"answer","segments":[]}"#;
    storage
        .commit_run_completion_fenced(
            "r1",
            "owner-a",
            1,
            "completed",
            "completed",
            transcript,
            "run.completed",
            r#"{"status":"completed"}"#,
            r#"{"source":"test"}"#,
        )
        .unwrap();
    // Repeating the same terminal commit is idempotent; a conflicting status errors.
    storage
        .commit_run_completion_fenced(
            "r1",
            "owner-a",
            1,
            "completed",
            "completed",
            transcript,
            "run.completed",
            r#"{"status":"completed"}"#,
            r#"{"source":"test"}"#,
        )
        .unwrap();
    assert!(storage
        .commit_run_completion_fenced(
            "r1",
            "owner-a",
            1,
            "failed",
            "failed",
            transcript,
            "run.failed",
            r#"{"status":"failed"}"#,
            "{}",
        )
        .is_err());
    let events = storage.list_events(Some("r1"), 0, 100).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.event_type == "agent.transcript")
            .count(),
        1
    );
    assert_eq!(
        storage.get_run("r1").unwrap().unwrap().status,
        RunStatus::Completed
    );
}

#[test]
fn expired_lease_is_released_by_atomic_pause_and_cannot_be_renewed() {
    let storage = Storage::open_in_memory().unwrap();
    let project = sample_project("p1");
    storage.upsert_project(&project).unwrap();
    let run = sample_run("r1", "p1");
    storage.insert_run(&run).unwrap();
    storage.upsert_run_resume_state(&state("r1")).unwrap();
    storage
        .acquire_run_lease("r1", "owner-a", Some(1), 1, 1)
        .unwrap()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(!storage.renew_run_lease("r1", "owner-a", 1, 60_000).unwrap());
    let paused = storage.pause_run_atomic("r1").unwrap();
    assert_eq!(paused.outcome, RunPauseOutcome::Paused);
    assert_eq!(
        storage.get_run("r1").unwrap().unwrap().status,
        RunStatus::Paused
    );
    assert!(storage.get_run_lease("r1").unwrap().is_none());
}
