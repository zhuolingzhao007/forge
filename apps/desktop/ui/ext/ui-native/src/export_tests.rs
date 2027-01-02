use forge_domain::{ExecutionStrategy, RiskLevel, RunStatus};
use forge_store::NewEvent;
use super::*;

#[test]
fn export_route_outputs_markdown_json_and_saved_file() {
    let base = std::env::temp_dir().join(format!("forge-export-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let mut run = forge
        .runs
        .create_run(&project.id, "explain greeting", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    let run_id = run.id.as_str().to_string();
    forge.storage.set_run_thread_id(&run_id, &run_id).unwrap();
    forge
        .runs
        .transition(&mut run, RunStatus::Completed)
        .unwrap();
    forge
        .storage
        .append_event(NewEvent {
            project_id: Some(project.id.to_string()),
            run_id: Some(run_id.clone()),
            task_id: None,
            attempt_id: None,
            event_type: "agent.transcript".into(),
            payload_json: json!({
                "text": "Hello from Forge",
                "segments": [
                    {"type": "thinking", "text": "Consider greeting"},
                    {"type": "text", "text": "Hello from Forge"},
                    {"type": "tool", "tool": {"name": "read_file", "arg": "src/lib.rs", "state": "done"}}
                ],
                "model": "test/model",
                "modelRef": {"provider": "test", "id": "model"},
                "thinkingLevel": "medium",
                "approvalPolicy": "ask",
                "skills": ["review-changes"],
                "usage": {"input": 10, "output": 5, "cacheRead": 2, "cacheWrite": 0, "costUsd": 0.01},
                "durationMs": 1234,
                "attachments": []
            })
            .to_string(),
        })
        .unwrap();

    let raw = export_route(&data_dir, &json!({"taskId": run_id})).unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    let content = value["content"].as_str().unwrap();
    assert!(value["filename"].as_str().unwrap().ends_with(".md"));
    assert!(content.contains("# Forge 任务导出"));
    assert!(content.contains("## 第 1 轮"));
    assert!(content.contains("explain greeting"));
    assert!(content.contains("Hello from Forge"));
    assert!(content.contains("Consider greeting"));
    assert!(content.contains("`read_file`"));
    assert!(content.contains("review-changes"));

    let raw_json = export_route(&data_dir, &json!({"taskId": run_id, "format": "json"})).unwrap();
    let value_json: Value = serde_json::from_str(&raw_json).unwrap();
    let parsed: Value = serde_json::from_str(value_json["content"].as_str().unwrap()).unwrap();
    assert_eq!(parsed["runs"][0]["runId"], run_id);
    assert_eq!(parsed["runs"][0]["status"], "completed");

    let saved_raw =
        export_route(&data_dir, &json!({"taskId": run_id, "save": true})).unwrap();
    let saved: Value = serde_json::from_str(&saved_raw).unwrap();
    let path = saved["path"].as_str().unwrap();
    assert!(std::path::Path::new(path).exists());
    assert!(std::fs::read_to_string(path).unwrap().contains("Hello from Forge"));

    assert!(export_route(&data_dir, &json!({"taskId": "../escape"})).is_err());
    assert!(export_route(&data_dir, &json!({"taskId": "missing"})).is_err());
    assert!(export_route(&data_dir, &json!({"taskId": run_id, "format": "pdf"})).is_err());
    let _ = std::fs::remove_dir_all(&base);
}
