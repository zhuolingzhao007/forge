use crate::now_ms;
use forge_domain::{ExecutionStrategy, RiskLevel};
use forge_store::NewEvent;
use super::*;

#[test]
fn observability_route_aggregates_costs_cache_waste_and_requests() {
    let base = std::env::temp_dir().join(format!("forge-observability-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(&project.id, "optimize cache", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    let run_id = run.id.as_str();
    forge_observability::record_model_span(
        &forge.storage,
        run_id,
        None,
        now_ms().max(0) as u64 - 1000,
        1000,
        json!({
            "requestId": "req-1",
            "model": "test/model",
            "startedAt": now_ms().max(0) as u64 - 1000,
            "totalMs": 900,
            "firstTokenMs": 120,
            "generationMs": 780,
            "inputTokens": 100,
            "outputTokens": 50,
            "cacheReadTokens": 300,
            "cacheWriteTokens": 10,
            "reasoningTokens": 5,
            "toolCallCount": 2,
            "stopReason": "stop",
            "outputBreakdown": {
                "toolCallTokens": 20,
                "codeTokens": 15,
                "explanationTokens": 10,
                "otherTokens": 5
            }
        }),
    );
    forge
        .storage
        .append_event(NewEvent {
            project_id: Some(project.id.to_string()),
            run_id: Some(run_id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "agent.transcript".into(),
            payload_json: json!({
                "text": "done",
                "model": "test/model",
                "usage": {
                    "input": 100, "output": 50, "cacheRead": 300, "cacheWrite": 10,
                    "total": 460, "costUsd": 0.0123
                },
                "modelRef": {"provider": "test", "id": "model"}
            })
            .to_string(),
        })
        .unwrap();

    let raw = route(&data_dir, &json!({"run_id": run_id})).unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["selectedRunId"], run_id);
    assert_eq!(value["summary"]["runs"], 1);
    assert_eq!(value["summary"]["modelRequests"], 1);
    assert_eq!(value["summary"]["inputTokens"], 100);
    assert_eq!(value["summary"]["outputTokens"], 50);
    assert_eq!(value["summary"]["cacheReadTokens"], 300);
    assert_eq!(value["summary"]["reasoningTokens"], 5);
    assert_eq!(value["summary"]["toolCalls"], 0);
    assert!((value["summary"]["costUsd"].as_f64().unwrap() - 0.0123).abs() < 1e-9);
    assert!((value["summary"]["cacheHitRate"].as_f64().unwrap() - 0.75).abs() < 1e-9);
    assert_eq!(value["runs"][0]["request"], "optimize cache");
    assert_eq!(value["runs"][0]["modelRef"]["id"], "model");
    assert_eq!(value["runs"][0]["outputBreakdown"]["codeTokens"], 15);
    let requests = value["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["requestId"], "req-1");
    assert_eq!(requests[0]["inputTokens"], 100);
    assert_eq!(requests[0]["firstTokenMs"], 120);
    assert_eq!(requests[0]["toolCallCount"], 2);
    let _ = std::fs::remove_dir_all(&base);
}
