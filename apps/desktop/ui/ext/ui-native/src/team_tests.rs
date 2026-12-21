    use super::*;

    #[test]
    fn team_run_can_join_the_source_conversation_thread() {
        assert_eq!(team_thread_id(&json!({}), "run-1").unwrap(), "run-1");
        assert_eq!(
            team_thread_id(&json!({"threadId": "thread-42"}), "run-1").unwrap(),
            "thread-42"
        );
        assert!(team_thread_id(&json!({"threadId": "../escape"}), "run-1").is_err());
    }

    #[test]
    fn plan_route_rejects_bad_thinking_level_and_too_many_attachments() {
        let dir = std::env::temp_dir().join(format!("forge-team-plan-input-{}", now_ms()));
        let err = plan_team_route(
            &dir,
            &json!({"workspace": "/tmp", "prompt": "do it", "thinkingLevel": "max"}),
        )
        .unwrap_err();
        assert!(err.contains("思考程度"), "unexpected error: {err}");

        let many: Vec<Value> = (0..6)
            .map(|i| json!({"name": format!("f{i}.txt"), "dataBase64": "YQ=="}))
            .collect();
        let err = plan_team_route(
            &dir,
            &json!({"workspace": "/tmp", "prompt": "do it", "attachments": many}),
        )
        .unwrap_err();
        assert!(err.contains("最多"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_team_plan_and_proposed_plan_shapes() {
        let team_plan = json!({
            "objective": "Ship feature",
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [
                {"id": "api", "objective": "Build API", "dependsOn": [], "kind": "implement", "writeScope": ["src/api/**"], "resources": ["heavy_build"], "isolation": "worktree", "acceptanceIds": ["ac1"]},
                {"id": "ui", "objective": "Build UI", "dependsOn": ["api"], "kind": "implement", "writeScope": ["src/ui/**"], "resources": [], "acceptanceIds": []}
            ]
        });
        let spec = parse_plan(&team_plan).unwrap();
        assert_eq!(spec.objective, "Ship feature");
        assert_eq!(spec.tasks.len(), 2);
        assert_eq!(spec.tasks[1].depends_on, vec!["api"]);
        assert_eq!(spec.tasks[0].isolation, "worktree");
        assert_eq!(spec.tasks[1].isolation, "shared");
        let round = plan_to_value(&spec);
        assert_eq!(round["tasks"][0]["isolation"], "worktree");
        assert_eq!(round["tasks"][0]["id"], "api");
        assert_eq!(round["acceptanceCriteria"][0]["id"], "ac1");

        let proposed = json!({
            "objective": "Ship feature",
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [
                {"localId": "api", "objective": "Build API", "dependsOn": [], "skills": [], "writeScope": ["src/api/**"], "acceptanceIds": ["ac1"]}
            ]
        });
        let normalized = parse_plan(&proposed).unwrap();
        assert_eq!(normalized.tasks[0].local_id, "api");
        assert_eq!(normalized.tasks[0].kind, "implement");
        assert_eq!(normalized.tasks[0].write_scope, vec!["src/api/**"]);
    }

    #[test]
    fn rejects_bad_plans() {
        let cycle = json!({"tasks": [
            {"id": "a", "objective": "A", "dependsOn": ["b"]},
            {"id": "b", "objective": "B", "dependsOn": ["a"]}
        ]});
        assert!(parse_plan(&cycle).unwrap_err().contains("循环"));

        let missing = json!({"tasks": [{"id": "a", "objective": "A", "dependsOn": ["nope"]}]});
        assert!(parse_plan(&missing).unwrap_err().contains("不存在"));

        let duplicate = json!({"tasks": [
            {"id": "a", "objective": "A"},
            {"id": "a", "objective": "B"}
        ]});
        assert!(parse_plan(&duplicate).unwrap_err().contains("重复"));

        let unsafe_scope = json!({"tasks": [{"id": "a", "objective": "A", "writeScope": ["../etc"]}]});
        assert!(parse_plan(&unsafe_scope).unwrap_err().contains("不安全"));

        let bad_isolation = json!({"tasks": [{"id": "a", "objective": "A", "isolation": "container"}]});
        assert!(parse_plan(&bad_isolation).unwrap_err().contains("isolation"));

        assert!(parse_plan(&json!({"tasks": []})).is_err());
    }

    #[test]
    fn internal_task_ids_are_namespaced_and_unique() {
        let mut used = HashSet::new();
        let first = internal_task_id("aaaa1111-run", "api", 0, &mut used);
        let second = internal_task_id("bbbb2222-run", "api", 0, &mut used);
        assert_ne!(first, second);
        assert!(first.contains("aaaa1111"));
        let dup = internal_task_id("aaaa1111-run", "api", 1, &mut used);
        assert_ne!(dup, first);
        assert_eq!(internal_task_id("cccc3333-run", "任务 一", 0, &mut used), "team-cccc3333-task0");
    }
