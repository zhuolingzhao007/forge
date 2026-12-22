    use super::*;

    #[test]
    fn knowledge_routes_manage_items_experiences_instructions_and_manifest() {
        let base = std::env::temp_dir().join(format!("forge-memory-routes-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(root.join(".agent")).unwrap();
        let mut long_memory = String::from("# 项目记忆\n\n## 规则\n\n");
        let filler = "详细说明".repeat(40);
        for i in 0..45 {
            long_memory.push_str(&format!(
                "- [2026-01-{:02} ×1] 记忆-{:02}：{filler} FULL-BODY-{i:02}。来源：test\n",
                (i % 28) + 1,
                i
            ));
        }
        std::fs::write(root.join(".agent/memory.md"), &long_memory).unwrap();
        std::fs::write(root.join("CLAUDE.md"), "Always run tests.").unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "memory", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();

        let (exp, _) = forge
            .knowledge()
            .add_experience_candidate(
                "Read before edit",
                "Read file before editing.",
                json!({"projectId": project.id.as_str()}),
                json!({}),
            )
            .unwrap();
        forge
            .knowledge()
            .set_experience_status(&exp.id, ExperienceStatus::Active)
            .unwrap();

        // Add project + global knowledge; duplicate title updates in place.
        let added: Value = serde_json::from_str(
            &knowledge_add(
                &data_dir,
                &json!({
                    "project_id": project.id.as_str(),
                    "kind": "fact",
                    "title": "API base",
                    "content": "use camelCase",
                }),
            )
            .unwrap(),
        )
        .unwrap();
        let id = added["item"]["id"].as_str().unwrap().to_string();
        assert_eq!(added["item"]["enabled"], json!(true));
        assert_eq!(added["item"]["appliedCount"], json!(0));
        let global: Value = serde_json::from_str(
            &knowledge_add(
                &data_dir,
                &json!({"kind": "pitfall", "title": "Global rule", "content": "keep it short"}),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(global["item"]["projectId"].is_null());
        let dup: Value = serde_json::from_str(
            &knowledge_add(
                &data_dir,
                &json!({
                    "project_id": project.id.as_str(),
                    "kind": "convention",
                    "title": "API base",
                    "content": "use snake_case",
                }),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(dup["item"]["id"].as_str().unwrap(), id);

        // Manifest + applied events recorded for the run.
        let manifest = vec![("knowledge".to_string(), "project-knowledge".to_string(), 100usize)];
        let dropped = vec![("skill".to_string(), "review-changes".to_string(), 200usize)];
        forge.record_context_manifest(
            run.id.as_str(),
            Some(project.id.as_str()),
            "chat",
            8000,
            900,
            &manifest,
            &dropped,
        );
        forge
            .storage
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "evolution.applied".into(),
                payload_json: json!({"experienceIds": [exp.id.clone()], "knowledgeIds": [id.clone()]})
                    .to_string(),
            })
            .unwrap();

        let listed: Value =
            serde_json::from_str(&knowledge_list(&data_dir, &json!({"project_id": project.id.as_str()})).unwrap()).unwrap();
        let items = listed["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(items
            .iter()
            .any(|item| item["id"] == json!(id) && item["content"] == json!("use snake_case")));
        let experiences = listed["experiences"].as_array().unwrap();
        assert_eq!(experiences.len(), 1);
        assert_eq!(experiences[0]["status"], json!("active"));
        assert_eq!(experiences[0]["scope"], json!("project"));
        assert_eq!(experiences[0]["appliedCount"], json!(1));

        let instructions = listed["instructions"].as_array().unwrap();
        assert_eq!(instructions.len(), 2);
        let memory = instructions
            .iter()
            .find(|file| file["name"] == json!(".agent/memory.md"))
            .unwrap();
        assert_eq!(memory["truncated"], json!(true));
        assert_eq!(memory["mode"], json!("index_recent"));
        assert_eq!(memory["indexedEntries"], json!(45));
        let recent = memory["recentEntries"].as_u64().unwrap();
        assert!(recent >= 1 && recent < 45, "recent entries: {recent}");
        let injected = memory["injectedContent"].as_str().unwrap();
        assert!(injected.contains("### Memory index"));
        assert!(injected.contains("记忆-00") && injected.contains("记忆-44"));
        assert!(injected.contains("read_file") && injected.contains("@.agent/memory.md"));
        assert!(injected.contains("FULL-BODY-44"), "newest entry full");
        assert!(!injected.contains("FULL-BODY-00"), "oldest entry body omitted");
        assert!(memory["totalChars"].as_u64().unwrap() > memory["injectedChars"].as_u64().unwrap());

        let last = &listed["lastManifest"];
        assert_eq!(last["source"], json!("chat"));
        assert_eq!(last["budget"], json!(8000));
        assert_eq!(last["usedTokens"], json!(900));
        assert_eq!(last["items"][0]["id"], json!("project-knowledge"));
        assert_eq!(last["dropped"][0]["id"], json!("review-changes"));
        assert_eq!(last["runId"], json!(run.id.to_string()));

        // Toggle off keeps the item listed (and visible to the UI) but disables it.
        let toggled: Value =
            serde_json::from_str(&knowledge_toggle(&data_dir, &json!({"id": id, "enabled": false})).unwrap())
                .unwrap();
        assert_eq!(toggled["enabled"], json!(false));
        let listed2: Value =
            serde_json::from_str(&knowledge_list(&data_dir, &json!({"project_id": project.id.as_str()})).unwrap()).unwrap();
        assert!(listed2["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == json!(id) && item["enabled"] == json!(false)));

        // Update can move the item to global scope and change its content.
        let updated: Value = serde_json::from_str(
            &knowledge_update(
                &data_dir,
                &json!({"id": id, "kind": "pitfall", "title": "API base", "content": "global now"}),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(updated["item"]["projectId"].is_null());

        // From-experience creates a knowledge proposal for the Evolution Center.
        let proposed: Value = serde_json::from_str(
            &knowledge_from_experience(
                &data_dir,
                &json!({"experience_id": exp.id, "project_id": project.id.as_str()}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(proposed["proposal"]["target_kind"], json!("knowledge"));
        assert_eq!(proposed["proposal"]["status"], json!("candidate"));

        // Experience status can be toggled; unknown statuses are rejected.
        let status: Value = serde_json::from_str(
            &experience_status(&data_dir, &json!({"id": exp.id, "status": "deprecated"})).unwrap(),
        )
        .unwrap();
        assert_eq!(status["status"], json!("deprecated"));
        assert!(experience_status(&data_dir, &json!({"id": exp.id, "status": "bogus"})).is_err());

        // Delete removes the item; deleting again fails.
        let deleted: Value = serde_json::from_str(&knowledge_delete(&data_dir, &json!({"id": id})).unwrap()).unwrap();
        assert_eq!(deleted["ok"], json!(true));
        assert!(knowledge_delete(&data_dir, &json!({"id": id})).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
