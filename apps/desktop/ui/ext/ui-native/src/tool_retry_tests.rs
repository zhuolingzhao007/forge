use crate::now_ms;
use crate::ui_settings::{UiSettings, save_thread_policy, save_ui_settings};
use forge_domain::{ExecutionStrategy, RiskLevel};
use super::*;
use forge_store::ToolCallRecord;

#[tokio::test]
async fn retry_reexecutes_failed_tool_and_updates_record_and_event() {
    let base = std::env::temp_dir().join(format!("forge-retry-test-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(root.join("note.txt"), "retry-ok-content").unwrap();
    let forge = Arc::new(Forge::open(&data_dir).unwrap());
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(&project.id, "retry test", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    let call = ToolCallRecord {
        id: "call-retry-1".into(),
        session_id: "session-1".into(),
        run_id: Some(run.id.to_string()),
        invocation_id: Some("inv-1".into()),
        tool_call_id: Some("tool-1".into()),
        name: "read_file".into(),
        arguments_json: json!({"path": "note.txt"}).to_string(),
        result_json: json!({"success": false, "content": [], "error": {"code": "NOT_FOUND", "message": "old failure"}}).to_string(),
        success: false,
        duration_ms: 3,
        created_at: now_ms(),
    };
    forge.storage.insert_tool_call(&call).unwrap();
    save_ui_settings(&data_dir, &UiSettings::default()).unwrap();

    let response = retry_tool_with_forge(forge.clone(), &data_dir, &json!({"runId": run.id.as_str(), "callId": call.id}))
        .await
        .unwrap();
    let parsed: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["toolCall"]["success"], true);
    assert!(parsed["toolCall"]["output"].as_str().unwrap().contains("retry-ok-content"));

    let saved = forge.storage.list_tool_calls(run.id.as_str()).unwrap();
    assert_eq!(saved.len(), 1, "retry must update the existing call, not append a duplicate");
    assert!(saved[0].success);
    assert!(saved[0].result_json.contains("retry-ok-content"));
    let events = forge.storage.list_events(Some(run.id.as_str()), 0, 50).unwrap();
    assert!(events.iter().any(|event| event.event_type == "tool.retry"));

    // A successful call cannot be retried again.
    let again = retry_tool_with_forge(forge.clone(), &data_dir, &json!({"runId": run.id.as_str(), "callId": call.id})).await;
    assert!(again.is_err());

    // Invalid ids fail cleanly.
    let missing = retry_tool_with_forge(forge.clone(), &data_dir, &json!({"runId": run.id.as_str(), "callId": "nope"})).await;
    assert!(missing.is_err());
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn retry_respects_readonly_policy_without_overwriting_error() {
    let base = std::env::temp_dir().join(format!("forge-retry-ro-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    let forge = Arc::new(Forge::open(&data_dir).unwrap());
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(&project.id, "retry readonly", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    let call = ToolCallRecord {
        id: "call-retry-write".into(),
        session_id: "session-1".into(),
        run_id: Some(run.id.to_string()),
        invocation_id: Some("inv-1".into()),
        tool_call_id: Some("tool-1".into()),
        name: "write_file".into(),
        arguments_json: json!({"path": "out.txt", "content": "x"}).to_string(),
        result_json: json!({"success": false, "content": [], "error": {"code": "WRITE_FAILED", "message": "disk full"}}).to_string(),
        success: false,
        duration_ms: 3,
        created_at: now_ms(),
    };
    forge.storage.insert_tool_call(&call).unwrap();
    save_thread_policy(&data_dir, run.id.as_str(), "readonly").unwrap();

    let result = retry_tool_with_forge(forge.clone(), &data_dir, &json!({"runId": run.id.as_str(), "callId": call.id})).await;
    assert!(result.is_err());
    let saved = forge.storage.list_tool_calls(run.id.as_str()).unwrap();
    assert!(!saved[0].success);
    assert!(saved[0].result_json.contains("disk full"));
    let _ = std::fs::remove_dir_all(&base);
}
