    use super::*;

    fn create_agent(storage: &Storage, id: &str) -> AgentDefinition {
        let now = now_millis();
        let agent_id = AgentId::from(id);
        let definition = AgentDefinition {
            id: agent_id.clone(),
            name: format!("Agent {id}"),
            description: String::new(),
            active_revision: 1,
            status: AgentDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let revision = AgentRevision {
            role_write: None, output_kind: None, thinking_level: None,
            agent_id,
            revision: 1,
            identity: AgentIdentity { name: format!("Agent {id}"), ..Default::default() },
            instructions: "work".into(),
            instructions_source: None,
            capabilities: vec![],
            model_policy: ModelPolicy::default(),
            skills: SkillBinding::default(),
            tools: ToolRequirement::default(),
            knowledge: KnowledgeRequirement::default(),
            behavior: AgentBehavior::default(),
            collaboration: CollaborationPolicy::default(),
            context_policy: ContextPolicy::default(),
            evolution: EvolutionPolicy::default(),
            content_hash: format!("hash-{id}"),
            created_at: now,
            parent_revision: None,
            source: "test".into(),
        };
        let json = serde_json::to_string(&revision).unwrap();
        storage.insert_agent_with_revision(&definition, &revision, &json).unwrap();
        definition
    }

    #[test]
    fn team_template_instance_and_membership_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        create_agent(&storage, "rust");
        create_agent(&storage, "ui");
        let now = now_millis();
        let team_id = TeamId::from("game-team");
        let def = TeamDefinition {
            id: team_id.clone(),
            name: "Game Team".into(),
            description: "desc".into(),
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let revision = TeamRevision {
            claim_gate: false, landing: None,
            org_edges: Vec::new(), approver_title: None,
            team_id: team_id.clone(),
            revision: 1,
            identity: TeamIdentity { name: "Game Team".into(), version: "1.0.0".into(), description: "desc".into() },
            members: vec![
                TeamMemberDefinition {
                    slot_id: None, parent_slot: None, max_swarm: None, overrides: None, agent_id: AgentId::from("rust"), revision: None, responsibility: Some("core".into()), required: true },
                TeamMemberDefinition {
                    slot_id: None, parent_slot: None, max_swarm: None, overrides: None, agent_id: AgentId::from("ui"), revision: None, responsibility: Some("ui".into()), required: true },
            ],
            coordination: CoordinationMode::Adaptive,
            membership_policy: MembershipPolicy::default(),
            selection_policy: SelectionPolicy::default(),
            communication_policy: CommunicationPolicy::default(),
            execution_policy: TeamExecutionPolicy::default(),
            evolution_policy: EvolutionPolicy::default(),
            content_hash: "team-hash".into(),
            created_at: now,
        };
        let json = serde_json::to_string(&revision).unwrap();
        storage.insert_team_with_revision(&def, &revision, &json).unwrap();
        assert_eq!(storage.get_team_definition("game-team").unwrap().unwrap().active_revision, 1);
        assert_eq!(storage.get_team_revision("game-team", 1).unwrap().unwrap().members.len(), 2);

        let instance_id = TeamInstanceId::from("team-inst-1");
        let rust_instance = AgentInstance {
            id: AgentInstanceId::from("ai-rust"),
            agent_id: AgentId::from("rust"),
            agent_revision: 1,
            team_instance_id: Some(instance_id.clone()),
            conversation_id: None,
            display_name: "Agent rust".into(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let ui_instance = AgentInstance {
            id: AgentInstanceId::from("ai-ui"),
            agent_id: AgentId::from("ui"),
            agent_revision: 1,
            team_instance_id: Some(instance_id.clone()),
            conversation_id: None,
            display_name: "Agent ui".into(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let members = vec![
            MemberBinding { instance_id: AgentInstanceId::from("ai-rust"), agent_id: AgentId::from("rust"), agent_revision: 1, joined_at: now, origin: MembershipOrigin::TeamTemplate, pinned: false, responsibility: Some("core".into()) },
            MemberBinding { instance_id: AgentInstanceId::from("ai-ui"), agent_id: AgentId::from("ui"), agent_revision: 1, joined_at: now, origin: MembershipOrigin::TeamTemplate, pinned: false, responsibility: Some("ui".into()) },
        ];
        let instance = TeamInstance {
            id: instance_id.clone(),
            team_id: Some(team_id),
            team_revision: Some(1),
            conversation_id: None,
            project_id: None,
            status: TeamStatus::Active,
            revision: 1,
            members: vec![],
            coordination: CoordinationMode::Adaptive,
            created_at: now,
            updated_at: now,
        };
        storage.create_team_instance(&instance, &[rust_instance, ui_instance], &members).unwrap();
        let loaded = storage.get_team_instance("team-inst-1").unwrap().unwrap();
        assert_eq!(loaded.members.len(), 2);
        assert_eq!(storage.list_agent_instances("team-inst-1").unwrap().len(), 2);

        let new_agent_instance = AgentInstance {
            id: AgentInstanceId::from("ai-reviewer"),
            agent_id: AgentId::from("rust"),
            agent_revision: 1,
            team_instance_id: Some(instance_id.clone()),
            conversation_id: None,
            display_name: "Agent rust".into(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let new_member = MemberBinding {
            instance_id: AgentInstanceId::from("ai-reviewer"),
            agent_id: AgentId::from("rust"),
            agent_revision: 1,
            joined_at: now,
            origin: MembershipOrigin::UserSelected,
            pinned: false,
            responsibility: Some("review".into()),
        };
        storage.add_team_member_with_instance("team-inst-1", &new_agent_instance, &new_member, now).unwrap();
        assert_eq!(storage.get_team_instance("team-inst-1").unwrap().unwrap().members.len(), 3);
        assert_eq!(storage.get_team_instance("team-inst-1").unwrap().unwrap().revision, 2);

        storage
            .remove_team_member_with_status("team-inst-1", "ai-reviewer", now, AgentInstanceStatus::Disposed, now)
            .unwrap();
        assert_eq!(storage.get_team_instance("team-inst-1").unwrap().unwrap().members.len(), 2);
        assert_eq!(storage.list_team_members("team-inst-1", false).unwrap().len(), 3);
        assert_eq!(storage.get_agent_instance("ai-reviewer").unwrap().unwrap().status, AgentInstanceStatus::Disposed);
    }
