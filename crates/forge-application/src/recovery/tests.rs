    use super::*;
    use forge_domain::now_millis;
    use forge_store::EditJournalRecord;

    fn setup() -> (Arc<Storage>, RecoveryService) {
        let dir = std::env::temp_dir().join(format!(
            "forge-recovery-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = RecoveryService::new(storage.clone(), dir);
        (storage, service)
    }

    #[test]
    fn classifies_intents_without_replaying_writes() {
        let dir = std::env::temp_dir().join(format!(
            "forge-recover-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "new").unwrap();
        std::fs::write(dir.join("b.txt"), "old").unwrap();
        let storage = Storage::open_in_memory().unwrap();
        for (name, before, after) in [("a.txt", "old", "new"), ("b.txt", "old", "new")] {
            storage
                .insert_edit_intent(&EditJournalRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    run_id: None,
                    session_id: None,
                    tool: "edit_file".into(),
                    path: name.into(),
                    workspace_root: Some(dir.to_string_lossy().into_owned()),
                    before_hash: Some(hash_text(before)),
                    after_hash: hash_text(after),
                    status: "intent".into(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                })
                .unwrap();
        }
        let report = reconcile_edits(&storage, &dir).unwrap();
        assert_eq!(report.checked, 2);
        assert_eq!(report.applied, 1);
        assert_eq!(report.not_applied, 1);
        assert_eq!(report.conflicts, 0);
        assert!(storage
            .list_edit_journal(Some("intent"))
            .unwrap()
            .is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn checkpoints_and_resume_bump_generation_and_fence_stale_writers() {
        let (storage, service) = setup();
        let dir = service.data_dir.canonicalize().unwrap().join("ws");
        std::fs::create_dir(&dir).unwrap();
        let project = forge_domain::Project {
            id: forge_domain::ProjectId::new(),
            name: "demo".into(),
            root: dir.to_string_lossy().into_owned(),
            created_at: 1,
            updated_at: 1,
        };
        storage.register_project(&project, None).unwrap();
        let run = forge_domain::Run {
            id: forge_domain::RunId::new(),
            project_id: project.id.clone(),
            request: "fix bug".into(),
            strategy: forge_domain::ExecutionStrategy::Focused,
            status: forge_domain::RunStatus::Executing,
            risk: forge_domain::RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: 1,
            updated_at: 1,
        };
        storage.insert_run(&run).unwrap();
        let run_id = run.id.as_str().to_string();
        service
            .start_run(
                &run_id,
                "run",
                Some("session-1"),
                &project.root,
                Some("snap-1"),
                0,
                &serde_json::json!({"prompt":"fix"}),
            )
            .unwrap();
        let cp = service
            .checkpoint(
                &run_id,
                Some(1),
                "tool_started",
                None,
                Some("session-1"),
                None,
                &serde_json::json!({"tool":"read_file"}),
            )
            .unwrap();
        assert_eq!(cp.sequence, 2);

        let moved = dir.with_file_name("moved");
        std::fs::rename(&dir, &moved).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert!(service.begin_resume(&run_id, "owner-a", None, 60_000).is_err());
        assert!(storage.get_run_lease(&run_id).unwrap().is_none());
        assert_eq!(service.get_state(&run_id).unwrap().unwrap().generation, 1);
        std::fs::remove_dir(&dir).unwrap();
        std::fs::rename(&moved, &dir).unwrap();

        let mut guard = service
            .acquire_lease(&run_id, "owner-a", Some(1), 60_000)
            .unwrap();
        assert_eq!(guard.generation(), 1);
        assert!(service
            .acquire_lease(&run_id, "owner-b", Some(2), 60_000)
            .is_err());

        // The same owner may resume; the generation bump fences its old guard.
        let (plan, resumed_guard) = service
            .begin_resume(&run_id, "owner-a", Some(1), 60_000)
            .unwrap();
        assert_eq!(plan.generation, 2);
        assert_eq!(plan.checkpoint_count, 2);
        assert_eq!(resumed_guard.generation(), 2);
        assert_eq!(
            service.get_state(&run_id).unwrap().unwrap().status,
            "resuming"
        );
        // The old generation can no longer write checkpoints or release the new lease.
        assert!(service
            .checkpoint(
                &run_id,
                Some(1),
                "stale",
                None,
                None,
                None,
                &serde_json::json!({})
            )
            .is_err());
        guard.release();
        assert!(storage.get_run_lease(&run_id).unwrap().is_some());

        service
            .finish(
                &run_id,
                Some(2),
                "completed",
                "completed",
                &serde_json::json!({"exit_code": 0}),
            )
            .unwrap();
        let state = service.get_state(&run_id).unwrap().unwrap();
        assert_eq!(state.status, "completed");
        assert_eq!(state.phase, "completed");
        let mut resumed_guard = resumed_guard;
        resumed_guard.release();
        assert!(storage.get_run_lease(&run_id).unwrap().is_none());
        let _ = std::fs::remove_dir_all(service.data_dir.clone());
    }

    #[test]
    fn resume_reconciles_edits_and_reports_completed_and_pending_tasks() {
        let (storage, service) = setup();
        let dir = service.data_dir.canonicalize().unwrap().join("ws");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "new").unwrap();
        let project = forge_domain::Project {
            id: forge_domain::ProjectId::new(),
            name: "demo".into(),
            root: dir.to_string_lossy().into_owned(),
            created_at: 1,
            updated_at: 1,
        };
        storage.register_project(&project, None).unwrap();
        let run = forge_domain::Run {
            id: forge_domain::RunId::new(),
            project_id: project.id.clone(),
            request: "team".into(),
            strategy: forge_domain::ExecutionStrategy::Parallel,
            status: forge_domain::RunStatus::Executing,
            risk: forge_domain::RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: 1,
            updated_at: 1,
        };
        storage.insert_run(&run).unwrap();
        let run_id = run.id.as_str().to_string();
        let mut task_a = forge_domain::Task {
            id: forge_domain::TaskId::from("a"),
            run_id: run.id.clone(),
            objective: "a".into(),
            kind: forge_domain::TaskKind::Implement,
            status: forge_domain::TaskStatus::Succeeded,
            dependencies: vec![],
            profile: "worker".into(),
            skills: vec![],
            scope: forge_domain::FileScope::default(),
            isolation: "shared".into(),
            risk: forge_domain::RiskLevel::Low,
            acceptance: vec![],
            resources: vec![],
            revision: 1,
        };
        storage.save_task(&task_a).unwrap();
        task_a.id = forge_domain::TaskId::from("b");
        task_a.status = forge_domain::TaskStatus::Running;
        storage.save_task(&task_a).unwrap();
        storage
            .insert_edit_intent(&EditJournalRecord {
                id: uuid::Uuid::new_v4().to_string(),
                run_id: Some(run_id.clone()),
                session_id: None,
                tool: "write_file".into(),
                path: "a.txt".into(),
                workspace_root: Some(dir.to_string_lossy().into_owned()),
                before_hash: Some(hash_text("old")),
                after_hash: hash_text("new"),
                status: "intent".into(),
                created_at: now_millis(),
                updated_at: now_millis(),
            })
            .unwrap();
        service
            .start_run(
                &run_id,
                "team",
                None,
                &dir.to_string_lossy(),
                None,
                0,
                &serde_json::json!({"plan":"p"}),
            )
            .unwrap();
        let (plan, guard) = service
            .begin_resume(&run_id, "owner", None, 60_000)
            .unwrap();
        assert_eq!(plan.kind, "team");
        assert_eq!(plan.completed_tasks, vec!["a".to_string()]);
        assert_eq!(plan.pending_tasks, vec!["b".to_string()]);
        assert_eq!(plan.edit_reconciliation.applied, 1);
        assert_eq!(plan.edit_reconciliation.conflicts, 0);
        drop(guard);
        let _ = std::fs::remove_dir_all(service.data_dir.clone());
    }

    #[test]
    fn reconcile_edits_for_run_never_touches_another_workspace() {
        let dir = std::env::temp_dir().join(format!(
            "forge-recover-isolation-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("main.rs"), "new-a").unwrap();
        std::fs::write(b.join("main.rs"), "old-b").unwrap();
        let storage = Storage::open_in_memory().unwrap();
        for (run_id, root, before, after) in [
            ("run-a", &a, "old-a", "new-a"),
            ("run-b", &b, "old-b", "new-b"),
        ] {
            storage
                .insert_edit_intent(&EditJournalRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    run_id: Some(run_id.into()),
                    session_id: None,
                    tool: "write_file".into(),
                    path: "main.rs".into(),
                    workspace_root: Some(root.to_string_lossy().into_owned()),
                    before_hash: Some(hash_text(before)),
                    after_hash: hash_text(after),
                    status: "intent".into(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                })
                .unwrap();
        }
        let report_a = reconcile_edits_for_run(&storage, "run-a", &a).unwrap();
        assert_eq!(report_a.checked, 1);
        assert_eq!(report_a.applied, 1);
        let b_pending = storage
            .list_edit_journal_for_run("run-b", Some("intent"))
            .unwrap();
        assert_eq!(b_pending.len(), 1);
        let report_b = reconcile_edits_for_run(&storage, "run-b", &b).unwrap();
        assert_eq!(report_b.checked, 1);
        assert_eq!(report_b.not_applied, 1);
        assert_eq!(std::fs::read_to_string(a.join("main.rs")).unwrap(), "new-a");
        assert_eq!(std::fs::read_to_string(b.join("main.rs")).unwrap(), "old-b");
        let _ = std::fs::remove_dir_all(dir);
    }
