    use super::*;
    use forge_domain::now_millis;

    #[test]
    fn union_and_duplicate_reads() {
        assert_eq!(union_duration(vec![(0, 10), (5, 15), (14, 20)]), 20);
        let call = |path: &str, hash: &str| ToolCallRecord {
            id: "c".into(), session_id: "s".into(), run_id: Some("r".into()), invocation_id: None,
            tool_call_id: None, name: "read_file".into(),
            arguments_json: serde_json::json!({"path": path}).to_string(),
            result_json: serde_json::json!({"metadata": {"sha256": hash}}).to_string(),
            success: true, duration_ms: 1, created_at: now_millis(),
        };
        let calls = vec![call("a", "h1"), call("a", "h1"), call("b", "h2")];
        let (total, unique, dups) = duplicate_reads(&calls);
        assert_eq!((total, unique, dups), (3, 2, 1));
    }

    #[test]
    fn profile_waste_and_critical_path_aggregate_run_intelligence() {
        use forge_domain::{ExecutionStrategy, FileScope, Project, ProjectId, RiskLevel, Run, RunId, RunStatus, Task, TaskId, TaskKind, TaskStatus};
        let storage = Storage::open_in_memory().unwrap();
        let now = now_millis();
        let project = Project { id: ProjectId::from("p1"), name: "demo".into(), root: "/tmp/demo".into(), created_at: now, updated_at: now };
        storage.upsert_project(&project).unwrap();
        let run = Run {
            id: RunId::from("r1"),
            project_id: project.id.clone(),
            request: "demo".into(),
            strategy: ExecutionStrategy::Parallel,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now - 1000,
            updated_at: now,
        };
        storage.insert_run(&run).unwrap();
        let task = |id: &str, deps: Vec<&str>| Task {
            id: TaskId::from(id),
            run_id: RunId::from("r1"),
            objective: id.into(),
            kind: TaskKind::Implement,
            status: TaskStatus::Succeeded,
            dependencies: deps.into_iter().map(TaskId::from).collect(),
            profile: "worker".into(),
            skills: vec![],
            scope: FileScope { write: vec![format!("src/{id}.rs")], ..Default::default() },
            isolation: "shared".into(),
            risk: RiskLevel::Low,
            acceptance: vec![],
            resources: vec![],
            revision: 0,
        };
        storage.save_task(&task("t1", vec![])).unwrap();
        storage.save_task(&task("t2", vec!["t1"])).unwrap();
        let call = |id: &str, session: &str, name: &str, args: serde_json::Value, result: serde_json::Value, success: bool, duration_ms: i64| ToolCallRecord {
            id: id.into(),
            session_id: session.into(),
            run_id: Some("r1".into()),
            invocation_id: None,
            tool_call_id: None,
            name: name.into(),
            arguments_json: args.to_string(),
            result_json: result.to_string(),
            success,
            duration_ms,
            created_at: now,
        };
        storage
            .insert_tool_call(&call("c1", "task-t1", "read_file", serde_json::json!({"path":"a.json"}), serde_json::json!({"metadata":{"sha256":"h1"}}), true, 20))
            .unwrap();
        storage
            .insert_tool_call(&call("c2", "task-t1", "read_file", serde_json::json!({"path":"a.json"}), serde_json::json!({"metadata":{"sha256":"h1"}}), true, 30))
            .unwrap();
        for i in 0..3 {
            storage
                .insert_tool_call(&call(&format!("f{i}"), "task-t1", "run_command", serde_json::json!({"program":"nsh","args":["test","baye"]}), serde_json::json!({"error":{"code":"FAILED"},"metadata":{"resource_wait_ms": 40}}), false, 50))
                .unwrap();
        }
        let big = "x".repeat(300);
        for (i, path) in ["src/dup_a.ts", "src/dup_b.ts"].iter().enumerate() {
            storage
                .insert_tool_call(&call(&format!("w{i}"), "task-t2", "write_file", serde_json::json!({"path": path, "content": big}), serde_json::json!({"success":true}), true, 10))
                .unwrap();
        }
        for i in 0..3 {
            record_model_span(
                &storage,
                "r1",
                Some("t1"),
                1000 + i * 100,
                100,
                serde_json::json!({"requestId": format!("req-{i}"), "inputTokens": 100, "outputTokens": 20, "cacheReadTokens": 50, "outputBreakdown": {"toolCallTokens": 5, "codeTokens": 2, "explanationTokens": 3, "otherTokens": 0}}),
            );
        }
        record_model_span(&storage, "r1", Some("t2"), 2000, 60, serde_json::json!({"inputTokens": 120, "outputTokens": 30}));

        let profile = build_run_profile(&storage, "r1").unwrap();
        assert_eq!(profile.report.model_requests, 4);
        assert_eq!(profile.report.total_input_tokens, 420);
        assert_eq!(profile.report.total_output_tokens, 90);
        assert_eq!(profile.report.cache_read_tokens, 150);
        assert_eq!(profile.report.resource_wait_ms, 120);
        assert_eq!(profile.report.output_breakdown.tool_call_tokens, 15);
        let kinds: Vec<&str> = profile.waste.findings.iter().map(|f| f.kind.as_str()).collect();
        assert!(kinds.contains(&"duplicate_read"), "{kinds:?}");
        assert!(kinds.contains(&"repeated_failure_loop"), "{kinds:?}");
        assert!(kinds.contains(&"duplicate_code_generation"), "{kinds:?}");
        assert!(kinds.contains(&"no_edit_exploration"), "{kinds:?}");
        assert!(profile.waste.estimated_waste_ms > 0);
        assert_eq!(profile.critical_path.critical_path, vec!["t1", "t2"]);
        assert_eq!(profile.critical_path.depth, 2);
        assert_eq!(profile.critical_path.dag_depth, 2);
        assert_eq!(profile.critical_path.estimated_total_ms, 360);
        let t1 = profile.tasks.iter().find(|t| t.task_id == "t1").unwrap();
        assert_eq!(t1.requests, 3);
        assert_eq!(t1.duplicate_reads, 1);
        assert_eq!(t1.resource_wait_ms, 120);
        let comparison = compare_runs(&storage, "r1", "r1").unwrap();
        assert_eq!(comparison.model_requests_delta, 0);
        assert_eq!(comparison.estimated_waste_delta_ms, 0);
    }
