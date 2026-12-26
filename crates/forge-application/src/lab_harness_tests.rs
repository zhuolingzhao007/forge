    use super::*;
    use forge_evaluation::{load_independent_fixture, prepare_fixture_workspace};

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-harness-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fixture() -> IndependentFixture {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/fixtures/foundation/symbol-exploration");
        load_independent_fixture(&dir).unwrap()
    }

    #[tokio::test]
    async fn mock_execution_success_is_distinct_from_independent_acceptance() {
        let dir = temp_dir("mock");
        let fixture = fixture();
        let workspace = dir.join("ws");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        let harness = LabHarness;
        let evaluation = harness
            .evaluate(&MockSubject::new("mock-ok", true), &fixture, &workspace, "find OrdersSheet")
            .await
            .unwrap();
        assert!(evaluation.outcome.execution_success);
        assert!(!evaluation.outcome.checks_passed);
        assert!(!evaluation.outcome.task_success);
        assert_eq!(evaluation.subject_kind, SubjectKind::Mock);
        // workspace inside fixture dir is refused
        let unsafe_result = harness.evaluate(&MockSubject::new("bad", true), &fixture, &fixture.dir, "").await;
        assert!(unsafe_result.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn command_candidate_passes_and_replay_reproduces_failure() {
        let dir = temp_dir("command");
        let fixture = fixture();
        let workspace = dir.join("ws");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        let harness = LabHarness;
        let script = r#"printf '%s' '{"symbol":"OrdersSheet","consumers":["src/screen.ts"],"tests":["src/orders.test.ts"]}' > "{workspace}/context.json""#;
        let subject = CandidateForgeSubject::new("sh", vec!["-c".into(), script.into()])
            .with_id("candidate-v1");
        let evaluation = harness
            .evaluate(&subject, &fixture, &workspace, "find OrdersSheet")
            .await
            .unwrap();
        assert!(evaluation.outcome.execution_success);
        assert!(evaluation.outcome.checks_passed, "checks: {:?}", evaluation.outcome.checks);
        assert!(evaluation.outcome.task_success);
        assert_eq!(evaluation.subject_kind, SubjectKind::Candidate);
        assert!(evaluation.wall_duration_ms < 10_000);

        // replay of a recorded failed execution leaves the workspace failing acceptance
        let ws2 = dir.join("ws2");
        prepare_fixture_workspace(&fixture, &ws2).unwrap();
        let recorded = SubjectExecution {
            success: true,
            exit_code: Some(0),
            duration_ms: 12,
            stdout_tail: "recorded".into(),
            stderr_tail: String::new(),
            self_reported: BTreeMap::from([("model_requests".to_string(), 3.0)]),
        };
        let replay = ReplaySubject::from_json("replay-1", &serde_json::to_string(&recorded).unwrap()).unwrap();
        let replayed = harness.evaluate(&replay, &fixture, &ws2, "").await.unwrap();
        assert!(replayed.execution.success);
        assert!(!replayed.outcome.task_success);
        assert_eq!(replay.kind(), SubjectKind::Replay);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn sandboxed_subject_can_write_workspace_but_not_outside() {
        let dir = temp_dir("sandbox");
        let fixture = fixture();
        let workspace = dir.join("ws");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        let outside = dir.join("outside.txt");
        let evaluator_file = fixture.evaluator_dir.join("check.py");
        let script = format!(
            "cat '{}' >/dev/null 2>&1 && exit 9; echo bad > '{}' 2>/dev/null || exit 7",
            evaluator_file.display(),
            outside.display()
        );
        let subject = CommandSubject::new("sbx", SubjectKind::Candidate, "sh", vec!["-c".into(), script])
            .with_sandbox(true);
        let harness = LabHarness;
        let evaluation = harness.evaluate(&subject, &fixture, &workspace, "").await.unwrap();
        assert!(!evaluation.execution.success);
        assert_eq!(evaluation.execution.exit_code, Some(7));
        assert!(!outside.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
