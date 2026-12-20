    use super::*;
    use serde_json::json;

    fn setup() -> (Arc<Storage>, TeamCollaborationService, TeamInstance) {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = TeamCollaborationService::new(storage.clone());
        let now = now_millis();
        let instance = TeamInstance {
            id: TeamInstanceId::new(),
            team_id: None,
            team_revision: None,
            conversation_id: None,
            project_id: None,
            status: TeamStatus::Active,
            revision: 1,
            members: vec![],
            coordination: CoordinationMode::Adaptive,
            created_at: now,
            updated_at: now,
        };
        storage.create_team_instance(&instance, &[], &[]).unwrap();
        (storage, service, instance)
    }

    #[test]
    fn question_resolver_uses_blackboard_then_queues_then_reads_answer() {
        let (_storage, service, instance) = setup();
        service
            .post_entry(
                instance.id.as_str(),
                "contract.game.state",
                BlackboardEntryKind::Contract,
                json!({"answer": "MonthlyReport includes historyEvents: []"}),
                Some("planner"),
            )
            .unwrap();
        let answered = service
            .ask(
                instance.id.as_str(),
                "ui",
                "rust",
                None,
                "monthly report",
                "Does the API include history events?",
                Some("game.state"),
                0,
                &AskOptions::default(),
            )
            .unwrap();
        match answered {
            AskOutcome::Answered { answer, source, .. } => {
                assert!(answer.contains("historyEvents"));
                assert!(source.starts_with("blackboard:contract.game.state"));
            }
            other => panic!("expected answered, got {other:?}"),
        }

        let queued = service
            .ask(
                instance.id.as_str(),
                "ui",
                "rust",
                Some("q-42"),
                "save format",
                "Which save version is current?",
                None,
                0,
                &AskOptions::default(),
            )
            .unwrap();
        let message_id = match queued {
            AskOutcome::Queued { message_id, question_id, recipient } => {
                assert_eq!(question_id, "q-42");
                assert_eq!(recipient, "rust");
                message_id
            }
            other => panic!("expected queued, got {other:?}"),
        };
        let inbox = service.inbox("rust", false, 10).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].message_id, message_id);
        assert!(matches!(inbox[0].payload, AgentMessagePayload::Question { .. }));

        service.answer("rust", "ui", "q-42", "Save version 3 is current", vec!["src/save.rs:10".into()]).unwrap();
        let resolved = service
            .ask(
                instance.id.as_str(),
                "ui",
                "rust",
                Some("q-42"),
                "save format",
                "Which save version is current?",
                None,
                0,
                &AskOptions::default(),
            )
            .unwrap();
        match resolved {
            AskOutcome::Answered { answer, source, .. } => {
                assert_eq!(answer, "Save version 3 is current");
                assert!(source.starts_with("mailbox:rust:"));
            }
            other => panic!("expected mailbox answer, got {other:?}"),
        }
        assert!(service.consume("rust", &message_id).unwrap());
        assert!(!service.consume("rust", &message_id).unwrap());
    }

    #[test]
    fn depth_and_pending_limits_escalate_instead_of_looping() {
        let (_storage, service, instance) = setup();
        let escalated = service
            .ask(
                instance.id.as_str(),
                "a",
                "b",
                None,
                "x",
                "deep question",
                None,
                3,
                &AskOptions { max_depth: Some(3), max_pending: None },
            )
            .unwrap();
        assert!(matches!(escalated, AskOutcome::Escalated { .. }));

        for i in 0..2 {
            let outcome = service
                .ask(
                    instance.id.as_str(),
                    "a",
                    "b",
                    Some(&format!("q-{i}")),
                    "s",
                    "question",
                    None,
                    0,
                    &AskOptions { max_depth: None, max_pending: Some(2) },
                )
                .unwrap();
            assert!(matches!(outcome, AskOutcome::Queued { .. }));
        }
        let blocked = service
            .ask(
                instance.id.as_str(),
                "a",
                "b",
                Some("q-overflow"),
                "s",
                "question",
                None,
                0,
                &AskOptions { max_depth: None, max_pending: Some(2) },
            )
            .unwrap();
        match blocked {
            AskOutcome::Escalated { reason, .. } => assert!(reason.contains("pending questions")),
            other => panic!("expected escalation, got {other:?}"),
        }
    }

    #[test]
    fn handoff_is_persisted_and_latest_is_returned() {
        let (_storage, service, instance) = setup();
        let handoff = Handoff {
            source_instance: AgentInstanceId::new(),
            objective: "continue work".into(),
            completed_items: vec!["done".into()],
            remaining_items: vec!["tests".into()],
            decisions: vec![],
            contracts: vec![],
            changes: vec![],
            evidence: vec![],
            diagnostics: vec![],
            unresolved_questions: vec![],
            workspace_snapshot: Some("workspace-sha".into()),
            created_at: 0,
        };
        let stored = service.record_handoff(instance.id.as_str(), handoff).unwrap();
        assert!(stored.handoff.created_at > 0);
        let latest = service.latest_handoff(instance.id.as_str()).unwrap().unwrap();
        assert_eq!(latest.handoff.objective, "continue work");
        assert_eq!(latest.handoff.workspace_snapshot.as_deref(), Some("workspace-sha"));
        assert!(service.record_handoff("missing-instance", latest.handoff).is_err());
    }
