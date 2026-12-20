    use super::*;
    use serde_json::json;

    fn team_instance(storage: &Storage) -> TeamInstance {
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
        instance
    }

    #[test]
    fn mailbox_delivery_is_idempotent_and_sequences_per_recipient() {
        let storage = Storage::open_in_memory().unwrap();
        let payload = AgentMessagePayload::Question {
            question_id: "q1".into(),
            subject: "api".into(),
            question: "does it exist?".into(),
            references: vec![],
            depth: 0,
        };
        let first = storage
            .deliver_mailbox_message("agent-b", "m1", "agent-a", 0, &payload)
            .unwrap();
        let duplicate = storage
            .deliver_mailbox_message("agent-b", "m1", "agent-a", 0, &payload)
            .unwrap();
        assert_eq!(first.sequence, 1);
        assert_eq!(duplicate.sequence, 1);
        let second = storage
            .deliver_mailbox_message(
                "agent-b",
                "m2",
                "agent-a",
                1,
                &AgentMessagePayload::DependencyReady { task_id: "t1".into() },
            )
            .unwrap();
        assert_eq!(second.sequence, 2);
        assert_eq!(storage.list_mailbox("agent-b", false, 10).unwrap().len(), 2);
        assert!(storage.consume_mailbox_message("agent-b", "m1", now_millis()).unwrap());
        assert!(!storage.consume_mailbox_message("agent-b", "m1", now_millis()).unwrap());
        assert_eq!(storage.list_mailbox("agent-b", false, 10).unwrap().len(), 1);
        assert_eq!(storage.list_mailbox("agent-b", true, 10).unwrap().len(), 2);
        assert_eq!(storage.get_mailbox_message("agent-b", "m1").unwrap().unwrap().delivery_status, "consumed");
    }

    #[test]
    fn blackboard_keeps_latest_revision_and_prefix_filter() {
        let storage = Storage::open_in_memory().unwrap();
        let instance = team_instance(&storage);
        let e1 = storage
            .put_blackboard_entry(instance.id.as_str(), "contract.api", BlackboardEntryKind::Contract, &json!({"v": 1}), Some("planner"))
            .unwrap();
        let e2 = storage
            .put_blackboard_entry(instance.id.as_str(), "contract.api", BlackboardEntryKind::Contract, &json!({"v": 2}), Some("planner"))
            .unwrap();
        storage
            .put_blackboard_entry(instance.id.as_str(), "fact.ui", BlackboardEntryKind::Fact, &json!({"ok": true}), None)
            .unwrap();
        assert_eq!(e1.revision, 1);
        assert_eq!(e2.revision, 2);
        let latest = storage.get_blackboard_entry(instance.id.as_str(), "contract.api").unwrap().unwrap();
        assert_eq!(latest.payload["v"], 2);
        let contracts = storage.list_blackboard_entries(instance.id.as_str(), "contract.", 10).unwrap();
        assert_eq!(contracts.len(), 1);
        assert_eq!(contracts[0].revision, 2);
        assert_eq!(storage.list_blackboard_entries(instance.id.as_str(), "", 10).unwrap().len(), 2);
    }

    #[test]
    fn structured_handoff_roundtrips() {
        let storage = Storage::open_in_memory().unwrap();
        let instance = team_instance(&storage);
        let handoff = Handoff {
            source_instance: AgentInstanceId::new(),
            objective: "finish UI".into(),
            completed_items: vec!["panel".into()],
            remaining_items: vec!["tests".into()],
            decisions: vec![],
            contracts: vec![],
            changes: vec!["src/ui.tsx".into()],
            evidence: vec![],
            diagnostics: vec![],
            unresolved_questions: vec![],
            workspace_snapshot: Some("snap".into()),
            created_at: now_millis(),
        };
        let stored = storage.insert_team_handoff(instance.id.as_str(), &handoff).unwrap();
        assert!(!stored.id.is_empty());
        let latest = storage.latest_team_handoff(instance.id.as_str()).unwrap().unwrap();
        assert_eq!(latest.handoff, handoff);
        assert_eq!(storage.list_team_handoffs(instance.id.as_str(), 5).unwrap().len(), 1);
    }
