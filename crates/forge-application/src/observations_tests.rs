use super::*;
use forge_observability::record_model_span;
use forge_store::Storage;

fn sample_run(storage: &Storage) -> String {
    let now = now_millis();
    let project = Project {
        id: ProjectId::from("p1"),
        name: "demo".into(),
        root: "/tmp/demo".into(),
        created_at: now,
        updated_at: now,
    };
    storage.upsert_project(&project).unwrap();
    let run = Run {
        id: RunId::from("r1"),
        project_id: project.id,
        request: "observe".into(),
        strategy: ExecutionStrategy::Focused,
        status: RunStatus::Executing,
        risk: RiskLevel::Low,
        base_revision: None,
        plan_revision: 0,
        created_at: now,
        updated_at: now,
    };
    storage.insert_run(&run).unwrap();
    let call =
        |id: &str, name: &str, args: Value, result: Value, success: bool, duration_ms: i64| {
            ToolCallRecord {
                id: id.into(),
                session_id: "task-t1".into(),
                run_id: Some("r1".into()),
                invocation_id: None,
                tool_call_id: None,
                name: name.into(),
                arguments_json: args.to_string(),
                result_json: result.to_string(),
                success,
                duration_ms,
                created_at: now,
            }
        };
    for i in 0..2 {
        storage
            .insert_tool_call(&call(
                &format!("r{i}"),
                "read_file",
                json!({"path": "a.json"}),
                json!({"metadata": {"sha256": "h1"}}),
                true,
                20,
            ))
            .unwrap();
    }
    for i in 0..3 {
        storage
            .insert_tool_call(&call(
                &format!("f{i}"),
                "run_command",
                json!({"program": "nsh", "args": ["test", "baye"]}),
                json!({"error": {"code": "FAILED"}, "metadata": {"resource_wait_ms": 400}}),
                false,
                50,
            ))
            .unwrap();
    }
    for i in 0..2 {
        storage
            .insert_tool_call(&call(
                &format!("e{i}"),
                "run_command",
                json!({"program": "echo", "args": ["ok"]}),
                json!({"success": true}),
                true,
                10,
            ))
            .unwrap();
    }
    for i in 0..3 {
        record_model_span(
            storage,
            "r1",
            Some("t1"),
            1_000 + i * 100,
            100,
            json!({"requestId": format!("req-{i}"), "inputTokens": 100, "outputTokens": 20}),
        );
    }
    "r1".to_string()
}

#[test]
fn detectors_produce_expected_observation_kinds_and_are_idempotent() {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let run_id = sample_run(&storage);
    let service = ObservationService::new(storage.clone()).with_policy(ObservationPolicy {
        max_model_requests: 2,
        ..Default::default()
    });
    let drafts = service.analyze(&run_id).unwrap();
    let kinds: Vec<ObservationKind> = drafts.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&ObservationKind::RepeatedFileRead),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&ObservationKind::RepeatedCommand),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&ObservationKind::RepeatedDiagnostic),
        "{kinds:?}"
    );
    assert!(kinds.contains(&ObservationKind::ResourceWait), "{kinds:?}");
    assert!(
        kinds.contains(&ObservationKind::ExcessiveModelRequests),
        "{kinds:?}"
    );

    let stored = service.collect_run(&run_id).unwrap();
    assert!(!stored.is_empty());
    let count = stored.len();
    let again = service.collect_run(&run_id).unwrap();
    assert_eq!(again.len(), count);
    let reads = service
        .list(Some(&run_id), Some(ObservationKind::RepeatedFileRead), 10)
        .unwrap();
    assert_eq!(reads.len(), 1);
    assert!(reads[0].subject["message"]
        .as_str()
        .unwrap()
        .contains("a.json"));
    assert_eq!(reads[0].metrics["count"], 1);
    assert!(service.collect_run("missing-run").is_err());
}

#[test]
fn subject_key_normalization_and_fingerprints_are_stable_across_counts() {
    assert_eq!(
        normalize_subject_key("run_command: nsh test 12"),
        "run_command: nsh test #"
    );
    assert_eq!(
        observation_fingerprint(ObservationKind::RepeatedFileRead, "src/a.json"),
        observation_fingerprint(ObservationKind::RepeatedFileRead, "src/a.json")
    );
    assert_ne!(
        observation_fingerprint(ObservationKind::RepeatedFileRead, "src/a.json"),
        observation_fingerprint(ObservationKind::RepeatedFileRead, "src/b.json")
    );
}

#[test]
fn observe_run_collects_observations_and_refreshes_opportunities() {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let run_id = sample_run(&storage);
    let forge = crate::Forge::with_storage(storage.clone());
    let (observations, opportunities) = forge.observe_run(&run_id).unwrap();
    assert!(observations > 0);
    assert!(opportunities > 0);
    assert!(!forge.evolution().list_opportunities(10).unwrap().is_empty());
    assert!(
        !forge.evolution().list_proposals(20).unwrap().is_empty(),
        "rule-based proposals are drafted automatically on run completion"
    );
    let proposal_count = forge.evolution().list_proposals(20).unwrap().len();
    let (again_observations, again_opportunities) = forge.observe_run(&run_id).unwrap();
    assert_eq!(again_observations, observations);
    assert_eq!(again_opportunities, opportunities);
    assert_eq!(
        forge.evolution().list_proposals(20).unwrap().len(),
        proposal_count,
        "repeated observation collection never duplicates auto proposals"
    );
}

#[test]
fn scan_opportunities_backfills_missing_observations_for_historical_runs() {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let run_id = sample_run(&storage);
    let mut run = storage.get_run(&run_id).unwrap().unwrap();
    run.status = RunStatus::Completed;
    storage.update_run(&run).unwrap();
    assert!(storage
        .list_observations(Some(&run_id), None, 10)
        .unwrap()
        .is_empty());
    let service = crate::EvolutionService::new(storage.clone(), std::env::temp_dir());
    let opportunities = service.scan_opportunities().unwrap();
    assert!(!opportunities.is_empty());
    assert!(!storage
        .list_observations(Some(&run_id), None, 10)
        .unwrap()
        .is_empty());
}

#[test]
fn new_detectors_cover_rejections_conflicts_regressions_and_verified_delivery_with_manifest() {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let now = now_millis();
    let project = Project {
        id: ProjectId::from("p2"),
        name: "detectors".into(),
        root: "/tmp/detectors".into(),
        created_at: now,
        updated_at: now,
    };
    storage.upsert_project(&project).unwrap();
    let run = Run {
        id: RunId::from("r2"),
        project_id: project.id.clone(),
        request: "edit".into(),
        strategy: ExecutionStrategy::Focused,
        status: RunStatus::Completed,
        risk: RiskLevel::Low,
        base_revision: None,
        plan_revision: 0,
        created_at: now,
        updated_at: now,
    };
    storage.insert_run(&run).unwrap();
    let call = |id: &str, name: &str, result: Value, success: bool| ToolCallRecord {
        id: id.into(),
        session_id: "s".into(),
        run_id: Some("r2".into()),
        invocation_id: None,
        tool_call_id: None,
        name: name.into(),
        arguments_json: "{}".into(),
        result_json: result.to_string(),
        success,
        duration_ms: 30,
        created_at: now,
    };
    storage
        .insert_tool_call(&call("w1", "write_file", json!({"success": true}), true))
        .unwrap();
    storage
        .insert_tool_call(&call(
            "e1",
            "edit_file",
            json!({"success": false, "error": {"code": "EDIT_CONFLICT"}}),
            false,
        ))
        .unwrap();
    storage
        .insert_tool_call(&call(
            "c1",
            "run_command",
            json!({"success": false, "error": {"code": "APPROVAL_DENIED"}}),
            false,
        ))
        .unwrap();
    for (outcome, created_at) in [("passed", now + 1), ("failed", now + 2)] {
        storage
            .insert_verification_result(&forge_store::VerificationResultRecord {
                id: format!("v-{outcome}"),
                project_id: Some("p2".into()),
                run_id: Some("r2".into()),
                outcome: outcome.into(),
                executed_level: "L2".into(),
                plan_json: "{}".into(),
                result_json: "{}".into(),
                created_at,
            })
            .unwrap();
    }
    let manifest = forge_domain::ExecutionManifest {
        run_id: RunId::from("r2"),
        agent: Some(forge_domain::AgentRevisionRef {
            agent_id: forge_domain::AgentId::from("builtin:general"),
            revision: 3,
            content_hash: "h".into(),
        }),
        agents: vec![],
        model: Some(forge_domain::ModelIdentity {
            provider: "magpie".into(),
            id: "test-model".into(),
        }),
        skills: vec![],
        knowledge: vec![],
        tools: vec![],
        providers: vec![],
        project_snapshot: None,
        policy_fingerprint: "p".into(),
        context_manifest: None,
        pi_sdk_version: None,
        forge_version: "test".into(),
        environment: json!({}),
        unavailable: vec![],
        created_at: now,
        fingerprint: "fp-test".into(),
    };
    storage.upsert_execution_manifest(&manifest).unwrap();

    let service = ObservationService::new(storage.clone());
    let stored = service.collect_run("r2").unwrap();
    let kinds: Vec<ObservationKind> = stored.iter().map(|o| o.kind).collect();
    assert!(
        kinds.contains(&ObservationKind::UserRejectedChange),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&ObservationKind::FailedCorrection),
        "{kinds:?}"
    );
    assert!(kinds.contains(&ObservationKind::Regression), "{kinds:?}");
    assert!(
        kinds.contains(&ObservationKind::SuccessfulStrategy),
        "{kinds:?}"
    );
    let genome = stored[0]
        .agent_genome
        .as_deref()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .expect("manifest attribution attached");
    assert_eq!(genome["model"]["id"], json!("test-model"));
    assert_eq!(genome["agent"]["revision"], json!(3));
    let rejected = stored
        .iter()
        .find(|o| o.kind == ObservationKind::UserRejectedChange)
        .unwrap();
    assert!(rejected.subject["message"]
        .as_str()
        .unwrap()
        .contains("run_command"));
    let strategy = stored
        .iter()
        .find(|o| o.kind == ObservationKind::SuccessfulStrategy)
        .unwrap();
    assert_eq!(strategy.severity, forge_domain::ObservationSeverity::Low);
    assert!(strategy.metrics.get("estimated_ms").is_none());
}

#[test]
fn mission_attempt_observations_capture_real_traces_and_are_idempotent() {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let service = ObservationService::new(storage.clone());
    let input = MissionAttemptObservationInput {
        mission_id: "m-1".into(),
        project_id: "proj-mission-x".into(),
        task_id: "T1".into(),
        attempt_id: "att-1".into(),
        attempt_number: 2,
        status: "failed".into(),
        reason: Some("verification failed after 3 retries".into()),
        summary: String::new(),
        changed_files_count: 1,
        tokens: 1500,
        cost_usd: 0.02,
        started_at: Some(1_000),
        ended_at: Some(7_000),
        verification_passed: Some(false),
        verification_summary: Some("error[E0308] mismatched types in src/lib.rs:42".into()),
        model: Some("p/m".into()),
        profile: "standard".into(),
        tool_events: vec![
            ("run_command".into(), "cargo test -p foo".into()),
            ("run_command".into(), "cargo test -p foo".into()),
            ("read_file".into(), "src/lib.rs".into()),
            ("read_file".into(), "src/lib.rs".into()),
        ],
    };
    let drafts = mission_attempt_drafts(&input);
    assert!(drafts
        .iter()
        .any(|d| d.kind == ObservationKind::RepeatedCommand));
    assert!(drafts
        .iter()
        .any(|d| d.kind == ObservationKind::RepeatedFileRead));
    assert!(drafts
        .iter()
        .any(|d| d.kind == ObservationKind::RepeatedDiagnostic));
    assert!(!drafts
        .iter()
        .any(|d| d.kind == ObservationKind::SuccessfulStrategy));
    assert!(drafts
        .iter()
        .all(|d| d.context["project_id"] == json!("proj-mission-x")));

    let first = service.collect_mission_attempt(&input).unwrap();
    assert!(!first.is_empty());
    let total_after_first = storage.list_observations(None, None, 1_000).unwrap().len();
    let second = service.collect_mission_attempt(&input).unwrap();
    let total_after_second = storage.list_observations(None, None, 1_000).unwrap().len();
    assert_eq!(first.len(), second.len());
    assert_eq!(
        total_after_first, total_after_second,
        "INSERT OR IGNORE dedupes per-attempt fingerprints"
    );
    let stored = storage
        .list_observations(Some("mission-attempt-att-1"), None, 50)
        .unwrap();
    assert!(stored.iter().all(
        |o| o.attempt_id.as_ref().map(|a| a.as_str()) == Some("att-1") && o.task_id.is_some()
    ));

    // Aggregates into real opportunities without any `runs` row for Mission attempts.
    let forge = crate::Forge::with_storage(storage.clone());
    assert!(forge.observations().collect_mission_attempt(&input).is_ok());
    let opportunities = forge.evolution().aggregate_opportunities().unwrap();
    assert!(opportunities
        .iter()
        .any(|o| o.observation_kind == "repeated_command"));

    let positive = MissionAttemptObservationInput {
        status: "merged".into(),
        reason: None,
        verification_passed: Some(true),
        verification_summary: None,
        changed_files_count: 2,
        attempt_id: "att-2".into(),
        ..input
    };
    let pos_drafts = mission_attempt_drafts(&positive);
    let strategy = pos_drafts
        .iter()
        .find(|d| d.kind == ObservationKind::SuccessfulStrategy)
        .expect("positive delivery strategy");
    assert!(strategy.subject["tool_sequence"]
        .as_str()
        .unwrap()
        .contains("run_command"));
}
