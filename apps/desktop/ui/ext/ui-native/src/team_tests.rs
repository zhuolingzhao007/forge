    use super::*;

    #[test]
    fn team_run_ignores_source_conversation_thread() {
        assert_eq!(team_thread_id(&json!({}), "run-1"), "run-1");
        assert_eq!(team_thread_id(&json!({"threadId": "thread-42"}), "run-1"), "run-1");
        assert_eq!(team_thread_id(&json!({"threadId": "../escape"}), "run-1"), "run-1");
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
        assert_eq!(spec.tasks[0].isolation, "layerfs");
        assert_eq!(spec.tasks[1].isolation, "layerfs");
        let round = plan_to_value(&spec);
        assert_eq!(round["tasks"][0]["isolation"], "layerfs");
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

        let legacy = json!({"tasks": [
            {"id": "a", "objective": "A", "isolation": "worktree"},
            {"id": "b", "objective": "B", "isolation": "shared"}
        ]});
        let legacy_spec = parse_plan(&legacy).unwrap();
        assert_eq!(legacy_spec.tasks[0].isolation, "layerfs");
        assert_eq!(legacy_spec.tasks[1].isolation, "shared");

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

    #[test]
    fn plan_rejects_unknown_or_uncovered_acceptance_criteria() {
        let unknown = json!({
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [{"id": "a", "objective": "A", "acceptanceIds": ["ac2"]}]
        });
        assert!(parse_plan(&unknown).unwrap_err().contains("不存在的验收标准"));

        let uncovered = json!({
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [{"id": "a", "objective": "A"}]
        });
        assert!(parse_plan(&uncovered).unwrap_err().contains("没有分配给任何任务"));

        let covered = json!({
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [{"id": "a", "objective": "A", "acceptanceIds": ["ac1"]}]
        });
        let spec = parse_plan(&covered).unwrap();
        assert_eq!(acceptance_for_task(&spec, &spec.tasks[0]), vec!["ac1: works"]);
    }

    fn team_test_task(kind: TaskKind, write: Vec<&str>) -> Task {
        Task {
            id: TaskId::from("t1"),
            run_id: RunId::from("r1"),
            objective: "x".into(),
            kind,
            status: TaskStatus::Pending,
            dependencies: vec![],
            profile: "worker".into(),
            skills: vec![],
            scope: FileScope {
                read: vec!["**".into()],
                write: write.into_iter().map(String::from).collect(),
                exclude: vec![],
                protected: vec![".agent/**".into()],
            },
            isolation: "shared".into(),
            risk: RiskLevel::Low,
            acceptance: vec![],
            resources: vec![],
            revision: 0,
        }
    }

    #[test]
    fn desktop_enforces_edit_and_submit_result_constraints() {
        let implement = team_test_task(TaskKind::Implement, vec!["src/**"]);
        assert!(completed_without_edits(&implement, 0));
        assert!(!completed_without_edits(&implement, 1));
        // Read-only / verify tasks and empty write scopes do not require edits.
        assert!(!completed_without_edits(&team_test_task(TaskKind::Implement, vec![]), 0));
        assert!(!completed_without_edits(&team_test_task(TaskKind::Verify, vec!["src/**"]), 0));

        assert_eq!(apply_submitted_outcome(TaskStatus::Succeeded, Some("blocked")), TaskStatus::Blocked);
        assert_eq!(apply_submitted_outcome(TaskStatus::Succeeded, Some("failed")), TaskStatus::Failed);
        assert_eq!(apply_submitted_outcome(TaskStatus::Succeeded, Some("completed")), TaskStatus::Succeeded);
        assert_eq!(apply_submitted_outcome(TaskStatus::Failed, Some("blocked")), TaskStatus::Failed);
    }

    fn git_cmd(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git").args(args).current_dir(dir).status().unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn change_set_captures_delta_and_dirty_start() {
        let base = std::env::temp_dir().join(format!("forge-team-changeset-{}", now_ms()));
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("a.txt"), "v1").unwrap();
        git_cmd(&repo, &["init", "-q"]);
        git_cmd(&repo, &["add", "."]);
        git_cmd(
            &repo,
            &["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"],
        );
        // Pre-existing dirty + untracked files must be reported, not attributed to the run.
        std::fs::write(repo.join("a.txt"), "v1-dirty").unwrap();
        std::fs::write(repo.join("pre.txt"), "pre").unwrap();
        let storage = Arc::new(forge_store::Storage::open_in_memory().unwrap());
        let store = forge_artifacts::ObjectStore::new(&base, storage.clone());
        let project_id = forge_domain::ProjectId::from("p1");
        let start = store
            .capture_snapshot(&project_id, &repo, &forge_artifacts::CaptureOptions::default())
            .unwrap();
        let dirty = dirty_paths_at_start(&start);
        assert!(dirty.contains(&"a.txt".to_string()), "dirty: {dirty:?}");
        assert!(dirty.contains(&"pre.txt".to_string()), "dirty: {dirty:?}");
        std::fs::write(repo.join("a.txt"), "v2").unwrap();
        std::fs::write(repo.join("b.txt"), "new").unwrap();
        let payload = capture_team_change_set(&storage, &store, "p1", "r1", &start, &repo).expect("change set");
        let changes = payload["changes"].as_array().unwrap();
        assert!(changes.iter().any(|c| c["path"] == "a.txt"), "changes: {changes:?}");
        assert!(changes.iter().any(|c| c["path"] == "b.txt"), "changes: {changes:?}");
        assert!(!changes.iter().any(|c| c["path"] == "pre.txt"), "pre-existing file must not be a change: {changes:?}");
        let events = storage.list_events(Some("r1"), 0, 100).unwrap();
        assert!(events.iter().any(|e| e.event_type == "run.change_set"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_task_agent_and_resolves_model_priority() {
        let plan = json!({"tasks": [
            {"id": "a", "objective": "A", "agent": "nsh-engineer"},
            {"id": "b", "objective": "B", "agent": "auto"}
        ]});
        let spec = parse_plan(&plan).unwrap();
        assert_eq!(spec.tasks[0].agent.as_deref(), Some("nsh-engineer"));
        assert_eq!(spec.tasks[1].agent, None);
        assert_eq!(plan_to_value(&spec)["tasks"][0]["agent"], "nsh-engineer");

        let dir = std::env::temp_dir().join(format!("forge-team-agent-{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let forge = forge_for(&dir).unwrap();
        let resolved = resolve_plan_agents(&forge, &spec).unwrap();
        assert!(resolved.contains_key("a"));
        assert_eq!(resolved["a"].agent_id.as_str(), "builtin:nsh-engineer");

        let explicit = ("p".to_string(), "m".to_string());
        let router = build_team_model_router(&forge_environment::ProjectConfig::default(), None, &dir);
        assert_eq!(resolve_task_model(Some(&explicit), None, "implement", &router), Some(explicit.clone()));
        let mut rev = resolved["a"].clone();
        rev.model_policy.provider = Some("agent-provider".into());
        rev.model_policy.model = Some("agent-model".into());
        assert_eq!(
            resolve_task_model(None, Some(&rev), "implement", &router),
            Some(("agent-provider".into(), "agent-model".into()))
        );
        let mut config = forge_environment::ProjectConfig::default();
        config.models.push(forge_environment::ModelConfig {
            tier: "fast".into(),
            provider: "fast-p".into(),
            model: "fast-m".into(),
        });
        config.models.push(forge_environment::ModelConfig {
            tier: "standard".into(),
            provider: "std-p".into(),
            model: "std-m".into(),
        });
        config.models.push(forge_environment::ModelConfig {
            tier: "strong".into(),
            provider: "strong-p".into(),
            model: "strong-m".into(),
        });
        let router = build_team_model_router(&config, None, &dir);
        assert_eq!(
            resolve_task_model(None, None, "verify", &router),
            Some(("fast-p".into(), "fast-m".into()))
        );
        assert_eq!(
            resolve_task_model(None, None, "implement", &router),
            Some(("std-p".into(), "std-m".into()))
        );
        assert_eq!(
            resolve_task_model(None, None, "design", &router),
            Some(("strong-p".into(), "strong-m".into()))
        );
        let empty = build_team_model_router(&forge_environment::ProjectConfig::default(), None, &dir);
        assert_eq!(resolve_task_model(None, None, "implement", &empty), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn maps_task_status_to_attempt_status() {
        assert_eq!(attempt_status_for(TaskStatus::Succeeded), forge_domain::AttemptStatus::Succeeded);
        assert_eq!(attempt_status_for(TaskStatus::Failed), forge_domain::AttemptStatus::Failed);
        assert_eq!(attempt_status_for(TaskStatus::Blocked), forge_domain::AttemptStatus::Failed);
        assert_eq!(attempt_status_for(TaskStatus::Cancelled), forge_domain::AttemptStatus::Cancelled);
    }

    #[test]
    fn worker_affinity_separates_worktrees_agents_and_models() {
        assert_eq!(worker_affinity(true, "t1", None, "p/m"), "layerfs:t1");
        assert_eq!(worker_affinity(false, "t1", Some("nsh-engineer"), "p/m"), "agent:nsh-engineer:p/m");
        assert_eq!(worker_affinity(false, "t1", None, "p/m"), "shared:p/m");
    }

    #[test]
    fn contracts_add_implicit_owner_dependencies_and_validate() {
        let plan = json!({
            "contracts": [
                {"id": "api", "owner": "contract", "version": "v1", "paths": ["src/types.ts"], "frozen": false},
                {"id": "frozen-api", "owner": "contract", "paths": ["src/frozen.ts"], "frozen": true}
            ],
            "tasks": [
                {"id": "contract", "objective": "Define types", "writeScope": ["src/types.ts"]},
                {"id": "impl", "objective": "Use types", "consumes": ["api"], "writeScope": ["src/service.ts"]},
                {"id": "frozen-impl", "objective": "Use frozen", "consumes": ["frozen-api"]}
            ]
        });
        let spec = parse_plan(&plan).unwrap();
        assert_eq!(spec.tasks[1].consumes, vec!["api"]);
        let registry = prepare_contracts(&spec).unwrap();
        let deps = task_dependencies_with_contracts(&spec.tasks[1], &registry).unwrap();
        assert!(deps.contains(&"contract".to_string()), "deps: {deps:?}");
        let frozen_deps = task_dependencies_with_contracts(&spec.tasks[2], &registry).unwrap();
        assert!(frozen_deps.is_empty(), "frozen deps: {frozen_deps:?}");
        let lines = contract_lines_for_task(&registry, "impl");
        assert!(lines.iter().any(|l| l.contains("api v1")), "lines: {lines:?}");
        assert_eq!(
            owned_contract_ids(&registry, "contract"),
            vec!["api".to_string(), "frozen-api".to_string()]
        );

        let unknown = json!({"tasks": [{"id": "a", "objective": "A", "consumes": ["nope"]}]});
        assert!(parse_plan(&unknown).unwrap_err().contains("不存在的契约"));
        let self_consume = json!({
            "contracts": [{"id": "api", "owner": "a"}],
            "tasks": [{"id": "a", "objective": "A", "consumes": ["api"]}]
        });
        let spec = parse_plan(&self_consume).unwrap();
        let registry = prepare_contracts(&spec).unwrap();
        assert!(task_dependencies_with_contracts(&spec.tasks[0], &registry)
            .unwrap_err()
            .contains("自己"));
        let bad_owner = json!({
            "contracts": [{"id": "api", "owner": "missing"}],
            "tasks": [{"id": "a", "objective": "A"}]
        });
        let spec = parse_plan(&bad_owner).unwrap();
        assert!(prepare_contracts(&spec).unwrap_err().contains("owner"));
    }
