use super::*;
use forge_domain::{ExecutionStrategy, RiskLevel};
use forge_store::NewEvent;

#[test]
fn parse_insights_reply_normalizes_findings_and_caps_count() {
    let reply = r#"```json
{
  "summary": "历史任务整体稳定，但上下文与重复读取偏高。",
  "findings": [
    {"area": "PERF", "priority": "HIGH", "title": "减少重复读文件", "evidence": "重复读取 12 次", "suggestion": "先索引再读", "target_kind": "knowledge", "rule": "同一文件避免重复读取"},
    {"area": "context", "priority": "low", "title": "收紧上下文预算", "evidence": "平均 token 超 9000", "suggestion": "把预算降到 4500", "target_kind": "context-policy", "config": {"max_total_tokens": 4500}},
    {"area": "workflow", "priority": "weird", "title": "提高验证等级", "evidence": "失败 3 次", "suggestion": "要求 L3", "target_kind": "workflow", "target_id": "global", "config": {"min_verify_level": 3}},
    {"title": "", "suggestion": ""}
  ]
}
```"#;
    let parsed = parse_insights_reply(reply).unwrap();
    assert_eq!(
        parsed["summary"],
        "历史任务整体稳定，但上下文与重复读取偏高。"
    );
    let findings = parsed["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 3);
    assert_eq!(findings[0]["area"], "performance");
    assert_eq!(findings[0]["priority"], "high");
    assert_eq!(findings[0]["targetKind"], "knowledge");
    assert_eq!(findings[0]["rule"], "同一文件避免重复读取");
    assert_eq!(findings[1]["area"], "context");
    assert_eq!(findings[1]["targetKind"], "context_policy");
    assert_eq!(findings[1]["config"]["max_total_tokens"], 4500);
    assert_eq!(findings[2]["priority"], "medium");
    assert_eq!(findings[2]["targetKind"], "workflow");
    assert_eq!(findings[2]["targetId"], "global");

    // More than MAX_FINDINGS are truncated.
    let mut many = Vec::new();
    for i in 0..12 {
        many.push(json!({"title": format!("f{i}"), "suggestion": "s", "target_kind": "knowledge"}));
    }
    let parsed_many =
        parse_insights_reply(&json!({"summary": "s", "findings": many}).to_string()).unwrap();
    assert_eq!(
        parsed_many["findings"].as_array().unwrap().len(),
        MAX_FINDINGS
    );
}

#[test]
fn parse_insights_reply_extracts_json_from_prose_and_rejects_garbage() {
    let prose = "分析结果如下：\n{\"summary\":\"ok\",\"findings\":[]}\n希望有帮助。";
    let parsed = parse_insights_reply(prose).unwrap();
    assert_eq!(parsed["summary"], "ok");
    assert_eq!(parsed["findings"].as_array().unwrap().len(), 0);
    let err = parse_insights_reply("not json").unwrap_err();
    assert!(err.contains("JSON"));
}

#[test]
fn build_analysis_payload_includes_runs_and_missions() {
    let base = std::env::temp_dir().join(format!("forge-insights-payload-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(
            &project.id,
            "optimize build",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    forge
        .storage
        .append_event(NewEvent {
            project_id: Some(project.id.to_string()),
            run_id: Some(run.id.as_str().to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "agent.transcript".into(),
            payload_json: json!({
                "text": "done",
                "model": "test/model",
                "usage": {"input": 100, "output": 50, "cacheRead": 200, "cacheWrite": 0, "total": 350, "costUsd": 0.02}
            })
            .to_string(),
        })
        .unwrap();
    let mission_service = forge_mission::service::MissionService::new(&forge);
    mission_service
        .create(
            project.id.to_string(),
            "历史任务".into(),
            "优化流程".into(),
            Some("standard".into()),
            Some(2),
            json!({}),
            json!({}),
            "user",
            None,
        )
        .unwrap();

    let payload = build_analysis_payload(&forge, 10, None).unwrap();
    assert_eq!(payload["runAggregate"]["runs"], 1);
    assert_eq!(payload["runs"][0]["request"], "optimize build");
    assert!((payload["runAggregate"]["totalCostUsd"].as_f64().unwrap() - 0.02).abs() < 1e-9);
    let missions = payload["missions"].as_array().unwrap();
    assert_eq!(missions.len(), 1);
    assert_eq!(missions[0]["title"], "历史任务");
    assert_eq!(missions[0]["pipeline"], "standard");
    assert_eq!(missions[0]["tasks"], 0);
    assert!(payload["observations"].is_array());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn apply_route_creates_candidate_proposals_and_skips_duplicates() {
    let base = std::env::temp_dir().join(format!("forge-insights-apply-{}", now_ms()));
    let data_dir = base.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let _ = &forge;

    let findings = json!([
        {
            "area": "performance", "priority": "high", "title": "减少重复读取",
            "evidence": "重复读取 12 次", "suggestion": "先索引再读",
            "targetKind": "knowledge", "rule": "同一文件避免重复读取"
        },
        {
            "area": "context", "priority": "medium", "title": "收紧上下文预算",
            "evidence": "平均 9000 token", "suggestion": "降到 4500",
            "targetKind": "context_policy", "config": {"max_total_tokens": 99999}
        },
        {
            "area": "workflow", "priority": "medium", "title": "提高验证等级",
            "evidence": "验证失败 3 次", "suggestion": "要求 L3",
            "targetKind": "workflow", "targetId": "global", "config": {"min_verify_level": 3}
        },
        {
            "area": "quality", "priority": "low", "title": "团队并发优化",
            "evidence": "并发过载", "suggestion": "限制并发",
            "targetKind": "team"
        }
    ]);
    let raw = apply_route(
        &data_dir,
        &json!({"findings": findings, "projectId": "proj-1"}),
    )
    .unwrap();
    let result: Value = serde_json::from_str(&raw).unwrap();
    let created = result["created"].as_array().unwrap();
    assert_eq!(created.len(), 3, "result: {result}");
    let skipped = result["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0]["reason"].as_str().unwrap().contains("targetId"));

    // context_policy config is clamped into the safe range.
    let proposals = forge.evolution().list_proposals(50).unwrap();
    let ctx = proposals
        .iter()
        .find(|p| p.target_kind.as_str() == "context_policy")
        .unwrap();
    assert_eq!(ctx.proposed_change["config"]["max_total_tokens"], 6000);
    assert_eq!(ctx.status, "candidate");

    // Re-applying the same findings skips duplicates instead of creating new ones.
    let again = apply_route(
        &data_dir,
        &json!({"findings": findings, "projectId": "proj-1"}),
    )
    .unwrap();
    let again_value: Value = serde_json::from_str(&again).unwrap();
    assert_eq!(again_value["created"].as_array().unwrap().len(), 0);
    assert_eq!(again_value["skipped"].as_array().unwrap().len(), 4);

    assert!(apply_route(&data_dir, &json!({"findings": []})).is_err());
    let _ = std::fs::remove_dir_all(&base);
}
