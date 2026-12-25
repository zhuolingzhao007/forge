    use super::*;
    use forge_domain::{ExperienceStatus, Project, ProjectId};
    use forge_knowledge::KnowledgeService;

    fn setup() -> (Arc<Storage>, ToolGateway, String, std::path::PathBuf) {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!(
            "forge-memory-tools-{}-{}-{}",
            std::process::id(),
            floor_now(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let now = forge_domain::now_millis();
        let project = Project {
            id: ProjectId::from("proj-mem"),
            name: "Memory Project".into(),
            root: root.to_string_lossy().into_owned(),
            created_at: now,
            updated_at: now,
        };
        storage.upsert_project(&project).unwrap();
        let knowledge = KnowledgeService::new(storage.clone());
        knowledge
            .add_knowledge(Some("proj-mem"), "fact", "响应字段 camelCase", "所有 API 响应字段使用 camelCase。", Some("ui"))
            .unwrap();
        knowledge
            .add_knowledge(None, "convention", "全局约定", "所有项目都要写测试。", None)
            .unwrap();
        let (exp, _) = knowledge
            .add_experience_candidate(
                "复用重复命令",
                "相同命令直接复用上一次输出。",
                json!({"projectId": "proj-mem"}),
                json!({}),
            )
            .unwrap();
        knowledge.set_experience_status(&exp.id, ExperienceStatus::Active).unwrap();
        let (muted, _) = knowledge
            .add_experience_candidate(
                "被停用的命令经验",
                "相同命令直接复用上一次输出（已停用）。",
                json!({"projectId": "proj-mem"}),
                json!({}),
            )
            .unwrap();
        knowledge.set_experience_status(&muted.id, ExperienceStatus::Active).unwrap();
        knowledge.set_experience_policy(&muted.id, "muted").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_storage(storage.clone(), Some(RunId::from("run-mem")));
        (storage, gateway, "proj-mem".into(), dir)
    }

    fn floor_now() -> i64 {
        forge_domain::now_millis()
    }

    #[tokio::test]
    async fn memory_search_and_get_return_entries_and_record_citations() {
        let (storage, gateway, _project, dir) = setup();
        let result = gateway
            .execute_direct("memory_search", json!({"query": "camelCase"}), "session-1")
            .await;
        assert!(result.success, "{:?}", result.error);
        let text = &result.content[0].text;
        assert!(text.contains("[memory #"), "{text}");
        assert!(text.contains("响应字段 camelCase"), "{text}");
        let hits = result.metadata["hits"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        let knowledge_id = hits[0]["id"].as_str().unwrap().to_string();
        let prefix = &knowledge_id[..8];

        // Read it back by 8-char prefix.
        let got = gateway
            .execute_direct("memory_get", json!({"id": prefix}), "session-1")
            .await;
        assert!(got.success, "{:?}", got.error);
        assert!(got.content[0].text.contains("所有 API 响应字段使用 camelCase"));
        assert_eq!(got.metadata["item"]["kind"], json!("knowledge"));

        // Both calls recorded citations for the run.
        let events = storage.list_events(Some("run-mem"), 0, 50).unwrap();
        let cited: Vec<_> = events.iter().filter(|e| e.event_type == "memory.cited").collect();
        assert_eq!(cited.len(), 2);
        assert!(cited[1].payload_json.contains(&knowledge_id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn memory_search_skips_muted_experiences_and_handles_bad_args() {
        let (_storage, gateway, _project, dir) = setup();
        let result = gateway
            .execute_direct("memory_search", json!({"query": "相同命令直接复用"}), "session-1")
            .await;
        assert!(result.success);
        let hits = result.metadata["hits"].as_array().unwrap();
        assert!(hits.iter().any(|hit| hit["kind"] == json!("experience") && hit["policy"] == json!("auto")));
        assert!(
            !hits.iter().any(|hit| hit["policy"] == json!("muted")),
            "muted experiences must not be searchable"
        );

        let empty = gateway
            .execute_direct("memory_search", json!({"query": "   "}), "session-1")
            .await;
        assert!(!empty.success);
        assert_eq!(empty.error.unwrap().code, "INVALID_ARGS");

        let missing = gateway
            .execute_direct("memory_get", json!({"id": "deadbeef"}), "session-1")
            .await;
        assert!(!missing.success);
        assert_eq!(missing.error.unwrap().code, "NOT_FOUND");

        let too_short = gateway
            .execute_direct("memory_get", json!({"id": "abc"}), "session-1")
            .await;
        assert!(!too_short.success);
        let _ = std::fs::remove_dir_all(&dir);
    }
