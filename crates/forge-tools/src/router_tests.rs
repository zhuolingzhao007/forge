    use super::*;
    #[tokio::test]
    async fn unregistered_session_is_denied() {
        let router = SessionToolRouter::new();
        let result = router
            .execute(forge_protocol::tools::ToolExecuteParams {
                session_id: "missing".into(),
                invocation_id: "i".into(),
                tool_call_id: "c".into(),
                name: "read_file".into(),
                arguments: serde_json::json!({"path":"x"}),
            })
            .await;
        assert_eq!(result.error.unwrap().code, "SESSION_NOT_FOUND");
    }
