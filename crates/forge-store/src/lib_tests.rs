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
        assert_eq!(storage.applied_migrations().unwrap().len(), 25);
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
            storage.set_run_thread_id(run.id.as_str(), chat.id.as_str()).unwrap();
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
            .execute("DELETE FROM schema_migrations WHERE version = '0024_team_tasks'", [])
            .unwrap();
        storage.migrate().unwrap();
        assert_eq!(
            storage.get_run_thread_id(team.id.as_str()).unwrap().as_deref(),
            Some(team.id.as_str())
        );
        assert_eq!(
            storage.get_run_thread_id(chat.id.as_str()).unwrap().as_deref(),
            Some(chat.id.as_str())
        );
        assert_eq!(
            storage.get_run_thread_id(planned.id.as_str()).unwrap().as_deref(),
            Some(chat.id.as_str())
        );
    }
