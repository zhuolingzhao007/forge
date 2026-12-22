    use super::*;

    fn setup() -> (Arc<Storage>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "forge-team-tools-{}-{}",
            forge_domain::now_millis(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        (storage, root)
    }

    fn text_of(result: &ToolExecuteResult) -> String {
        result.content.iter().map(|part| part.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    fn error_code(result: &ToolExecuteResult) -> String {
        result.error.as_ref().map(|err| err.code.clone()).unwrap_or_default()
    }

    #[tokio::test]
    async fn team_publish_and_inbox_share_notes_on_the_run_channel() {
        let (storage, root) = setup();
        let gateway_a = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_storage(storage.clone(), Some(RunId::from("run-team")))
            .with_team_channel("team:run-team", "api");
        let gateway_b = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_storage(storage.clone(), Some(RunId::from("run-team")))
            .with_team_channel("team:run-team", "ui");

        let published = gateway_a
            .execute_direct(
                "team_publish",
                json!({"message": "API types are in src/types.ts", "key": "contract"}),
                "session-a",
            )
            .await;
        assert!(published.success, "publish failed: {:?}", published.error);
        assert!(text_of(&published).contains("published"));

        // The author does not see its own note in team_inbox.
        let own_inbox = gateway_a.execute_direct("team_inbox", json!({}), "session-a").await;
        assert!(own_inbox.success);
        assert!(text_of(&own_inbox).contains("No team notes"));

        let inbox_b = gateway_b.execute_direct("team_inbox", json!({}), "session-b").await;
        assert!(inbox_b.success, "inbox failed: {:?}", inbox_b.error);
        let inbox_text = text_of(&inbox_b);
        assert!(inbox_text.contains("API types are in src/types.ts"), "inbox: {inbox_text}");
        assert!(inbox_text.contains("api"));
        assert!(inbox_text.contains("contract"));

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn team_tools_require_a_team_channel_and_message() {
        let (storage, root) = setup();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_storage(storage, Some(RunId::from("run-solo")));
        let res = gateway.execute_direct("team_publish", json!({"message": "hi"}), "s").await;
        assert!(!res.success);
        assert_eq!(error_code(&res), "TEAM_UNAVAILABLE");

        let gateway = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_storage(Arc::new(Storage::open_in_memory().unwrap()), Some(RunId::from("run-team")))
            .with_team_channel("team:run-team", "a");
        let res = gateway.execute_direct("team_publish", json!({"message": "   "}), "s").await;
        assert!(!res.success);
        assert_eq!(error_code(&res), "INVALID_ARGS");
        let _ = std::fs::remove_dir_all(root);
    }
