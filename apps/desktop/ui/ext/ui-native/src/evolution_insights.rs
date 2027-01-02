//! AI historical-task analysis for the Evolution Center.
//!
//! Aggregates recent runs (cost/waste metrics), recent Mission executions
//! (tasks/attempts/verification/failure reasons) and existing waste observations
//! into a compact payload, asks the configured model for structured improvement
//! suggestions (performance, workflow, context, tools, verification), and turns
//! selected findings into human-reviewable evolution proposals. Proposals are
//! never auto-promoted: promotion stays behind the existing human approval gate.

use crate::{model_once, now_ms, truncate_chars};
use crate::host_runtime::forge_for;
use forge_application::Forge;
use serde_json::{Value, json};
use std::sync::Arc;
use forge_application::evolution::proposal_project_id;
use forge_application::{EvolutionService, workflow_policy_from_config};
use forge_domain::evolution::EvolutionProposal;
use forge_domain::OpportunityStatus;
use forge_mission::service::MissionService;
use std::collections::BTreeMap;
use std::path::Path;

const MAX_FINDINGS: usize = 8;
const MAX_MISSIONS: usize = 8;
const MAX_PROMPT_CHARS: usize = 36_000;

const INSIGHTS_SYSTEM_PROMPT: &str = r#"You are Forge's evolution analyst. You receive aggregated data from a local coding agent's historical tasks: recent chat runs with cost/waste metrics, recent Mission (multi-agent team) executions, and existing improvement observations. Identify concrete, evidence-backed improvement opportunities for performance, workflow/process, context usage, tool usage, or verification quality.

Reply with ONLY a JSON object (no prose, no code fences):
{
  "summary": "<2-4 sentence Chinese summary of the main patterns>",
  "findings": [
    {
      "area": "performance" | "workflow" | "context" | "tools" | "verification" | "quality",
      "priority": "high" | "medium" | "low",
      "title": "<short Chinese title, <= 60 chars>",
      "evidence": "<cite concrete numbers/facts from the provided data>",
      "suggestion": "<specific actionable Chinese suggestion>",
      "target_kind": "knowledge" | "skill" | "context_policy" | "workflow" | "agent" | "team",
      "target_id": "<optional; required for workflow/agent/team, e.g. global, builtin:general>",
      "scope": "project" | "global",
      "rule": "<optional; knowledge rule or skill body>",
      "config": <optional object>
    }
  ]
}
Rules:
- At most 6 findings, most impactful first. Only cite numbers present in the input; never invent data.
- Set "scope" to "project" for lessons/budgets/workflows specific to the analyzed project (default), or "global" only for cross-project / Forge-wide practices that benefit every project. team is always global.
- target_kind must be one of the allowed values: knowledge for reusable rules/lessons, skill for repeatable procedures/SOPs, context_policy for prompt budget/context bloat, workflow for pipeline/verification policy, agent for agent instruction changes, team for team concurrency/coordination.
- context_policy config must be {"max_total_tokens": N} with N between 3000 and 6000.
- workflow config may contain {"pipeline": "quick|standard|full|bugfix|refactor", "min_verify_level": 1-5, "instructions": "..."} and target_id "global".
- agent uses target_id like "builtin:general" and rule (or config {"kind":"set_instructions","instructions":"..."}).
- team requires an existing target_id and config {"kind":"set_max_concurrency","max_active_agents": N} or {"kind":"set_coordination","mode":"..."}.
- Never propose weakening approvals, sandbox tiers, permissions, allowlists or bypassing ToolGateway."#;

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn get_str<'a>(item: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(text) = item
            .get(*key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(text);
        }
    }
    None
}

fn clean_text(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if let Some(rest) = text.strip_prefix("```") {
        text = match rest.find('\n') {
            Some(nl) => rest[nl + 1..].to_string(),
            None => rest.to_string(),
        };
        text = text.trim_end_matches("```").trim().to_string();
    }
    text.trim().to_string()
}

fn extract_json_object(text: &str) -> Option<String> {
    let cleaned = clean_text(text);
    if cleaned.starts_with('{') && cleaned.ends_with('}') {
        return Some(cleaned);
    }
    let start = cleaned.find('{')?;
    let end = cleaned.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(cleaned[start..=end].to_string())
}

fn snippet(text: &str) -> String {
    let cleaned = clean_text(text);
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= 400 {
        cleaned
    } else {
        chars[..400].iter().collect::<String>() + "…"
    }
}

fn normalize_area(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "performance" | "perf" => "performance",
        "workflow" | "process" => "workflow",
        "context" | "tokens" | "budget" => "context",
        "tools" | "tool" => "tools",
        "verification" | "verify" => "verification",
        _ => "quality",
    }
}

fn normalize_priority(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" | "p0" | "critical" => "high",
        "low" | "p2" | "minor" => "low",
        _ => "medium",
    }
}

fn normalize_target_kind(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "knowledge" | "experience" => "knowledge",
        "skill" => "skill",
        "context_policy" => "context_policy",
        "workflow" => "workflow",
        "agent" => "agent",
        "team" => "team",
        _ => "knowledge",
    }
}

/// Parses and normalizes the model's JSON analysis reply.
pub(crate) fn parse_insights_reply(text: &str) -> Result<Value, String> {
    let json_text = extract_json_object(text)
        .ok_or_else(|| format!("模型回复不是 JSON 对象：{}", snippet(text)))?;
    let value: Value = serde_json::from_str(&json_text)
        .map_err(|e| format!("解析 AI 分析结果失败: {e}；片段：{}", snippet(&json_text)))?;
    let summary = value
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mut findings: Vec<Value> = Vec::new();
    if let Some(list) = value.get("findings").and_then(|v| v.as_array()) {
        for item in list.iter().take(MAX_FINDINGS) {
            let area = normalize_area(get_str(item, &["area"]).unwrap_or(""));
            let priority = normalize_priority(get_str(item, &["priority"]).unwrap_or(""));
            let title = truncate_chars(get_str(item, &["title"]).unwrap_or(""), 80);
            let evidence = truncate_chars(get_str(item, &["evidence"]).unwrap_or(""), 500);
            let suggestion = truncate_chars(get_str(item, &["suggestion"]).unwrap_or(""), 600);
            if title.is_empty() && suggestion.is_empty() {
                continue;
            }
            let target_kind =
                normalize_target_kind(get_str(item, &["target_kind", "targetKind"]).unwrap_or(""));
            let target_id =
                get_str(item, &["target_id", "targetId"]).map(|s| truncate_chars(s, 80));
            let rule = get_str(item, &["rule"]).map(|s| truncate_chars(s, 2000));
            let config = item.get("config").filter(|v| v.is_object()).cloned();
            let scope = match get_str(item, &["scope"]).map(|s| s.to_ascii_lowercase()) {
                Some(s) if s == "global" => "global",
                _ => "project",
            };
            findings.push(json!({
                "area": area,
                "priority": priority,
                "title": title,
                "evidence": evidence,
                "suggestion": suggestion,
                "targetKind": target_kind,
                "targetId": target_id,
                "rule": rule,
                "config": config,
                "scope": scope,
            }));
        }
    }
    Ok(json!({"summary": summary, "findings": findings}))
}

fn mission_history(forge: &Arc<Forge>, project_id: Option<&str>, limit: usize) -> Vec<Value> {
    let service = MissionService::new(forge);
    let rows = match service.list(project_id, limit) {
        Ok(rows) => rows,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<Value> = Vec::new();
    for row in rows.iter().take(limit) {
        let mut item = json!({
            "title": truncate_chars(&row.title, 80),
            "status": row.status,
            "pipeline": row.pipeline,
            "autonomy": row.autonomy,
            "pauseReason": row.pause_reason.as_deref().map(|s| truncate_chars(s, 120)),
            "createdAt": row.created_at,
        });
        if let Ok(state) = service.load_state(row.id.as_str()) {
            let mut task_status: BTreeMap<String, u32> = BTreeMap::new();
            for task in &state.tasks {
                *task_status.entry(task.status.clone()).or_insert(0) += 1;
            }
            let mut verify_passed = 0u32;
            let mut verify_failed = 0u32;
            let mut verify_skipped = 0u32;
            let mut failed_attempts = 0u32;
            let mut reasons: Vec<String> = Vec::new();
            let mut tokens = 0i64;
            let mut cost = 0.0f64;
            for attempt in &state.attempts {
                tokens += attempt.tokens;
                cost += attempt.cost;
                if attempt.status == "failed" {
                    failed_attempts += 1;
                    if let Some(reason) = attempt
                        .reason
                        .as_deref()
                        .map(str::trim)
                        .filter(|r| !r.is_empty())
                    {
                        if reasons.len() < 4 {
                            reasons.push(truncate_chars(reason, 120));
                        }
                    }
                }
                if let Some(verification) = &attempt.verification {
                    if verification.skipped {
                        verify_skipped += 1;
                    } else if verification.passed {
                        verify_passed += 1;
                    } else {
                        verify_failed += 1;
                    }
                }
            }
            item["tasks"] = json!(state.tasks.len());
            item["taskStatus"] = json!(task_status);
            item["attempts"] = json!(state.attempts.len());
            item["failedAttempts"] = json!(failed_attempts);
            item["tokens"] = json!(tokens);
            item["costUsd"] = json!(cost);
            item["verification"] = json!({
                "passed": verify_passed,
                "failed": verify_failed,
                "skipped": verify_skipped,
            });
            item["failureReasons"] = json!(reasons);
            item["findings"] = json!(state.findings.len());
            item["triage"] = json!(state.triage.len());
            item["gatesWaiting"] = json!(state
                .gates
                .iter()
                .filter(|gate| gate.status == "waiting_human")
                .count());
        }
        out.push(item);
    }
    out
}

fn observation_summary(forge: &Arc<Forge>, project_id: Option<&str>) -> Vec<Value> {
    let opportunities = forge
        .evolution()
        .list_opportunities(1000)
        .unwrap_or_default();
    let mut groups: BTreeMap<String, (u32, u32, f32, String, f64)> = BTreeMap::new();
    for opp in &opportunities {
        if let Some(pid) = project_id {
            if opp.project_id != pid {
                continue;
            }
        }
        let avoided = opp
            .estimated_benefit
            .get("avoided_ms")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let entry = groups.entry(opp.observation_kind.clone()).or_insert((
            0,
            0,
            0.0,
            opp.status.as_str().to_string(),
            0.0,
        ));
        entry.0 += opp.occurrence_count;
        entry.1 = entry.1.max(opp.distinct_runs);
        entry.2 = entry.2.max(opp.confidence);
        entry.4 += avoided;
        if opp.status == OpportunityStatus::Open {
            entry.3 = "open".to_string();
        }
    }
    groups
        .into_iter()
        .map(
            |(kind, (occurrences, runs, confidence, status, avoided_ms))| {
                json!({
                    "kind": kind,
                    "occurrences": occurrences,
                    "distinctRuns": runs,
                    "confidence": confidence,
                    "status": status,
                    "estimatedAvoidedMs": avoided_ms,
                })
            },
        )
        .collect()
}

fn run_aggregate(runs: &[Value]) -> Value {
    let mut status_counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut total_cost = 0.0f64;
    let mut total_wall = 0u64;
    let mut failed_tools = 0u64;
    let mut dup_reads = 0u64;
    let mut dup_cmds = 0u64;
    let mut conflicts = 0u64;
    let mut verification_passed = 0u32;
    let mut verification_failed = 0u32;
    for row in runs {
        let status = row
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        *status_counts.entry(status).or_insert(0) += 1;
        total_cost += row.get("costUsd").and_then(|v| v.as_f64()).unwrap_or(0.0);
        total_wall += row.get("wallMs").and_then(|v| v.as_u64()).unwrap_or(0);
        failed_tools += row
            .get("failedToolCalls")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        dup_reads += row
            .get("duplicateFileReads")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        dup_cmds += row
            .get("duplicateCommands")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        conflicts += row
            .get("editConflicts")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if let Some(outcomes) = row.get("verificationOutcomes").and_then(|v| v.as_array()) {
            for outcome in outcomes {
                match outcome.as_str().unwrap_or("") {
                    "passed" => verification_passed += 1,
                    "failed" => verification_failed += 1,
                    _ => {}
                }
            }
        }
    }
    json!({
        "runs": runs.len(),
        "statusCounts": status_counts,
        "totalCostUsd": total_cost,
        "totalWallMs": total_wall,
        "failedToolCalls": failed_tools,
        "duplicateFileReads": dup_reads,
        "duplicateCommands": dup_cmds,
        "editConflicts": conflicts,
        "verification": {"passed": verification_passed, "failed": verification_failed},
    })
}

/// Builds the compact historical-task payload sent to the model.
pub(crate) fn build_analysis_payload(
    forge: &Arc<Forge>,
    limit: usize,
    project_id: Option<&str>,
) -> Result<Value, String> {
    let fetch_limit = if project_id.is_some() {
        (limit * 6).min(300)
    } else {
        limit
    };
    let all_runs = crate::observability::collect_runs(forge, fetch_limit)?;
    let runs: Vec<Value> = match project_id {
        Some(pid) => all_runs
            .into_iter()
            .filter(|r| r.get("projectId").and_then(|v| v.as_str()) == Some(pid))
            .take(limit)
            .collect(),
        None => all_runs.into_iter().take(limit).collect(),
    };
    let missions = mission_history(forge, project_id, MAX_MISSIONS);
    let observations = observation_summary(forge, project_id);
    Ok(json!({
        "scope": if project_id.is_some() { "project" } else { "global" },
        "projectId": project_id,
        "runs": runs,
        "runAggregate": run_aggregate(&runs),
        "missions": missions,
        "observations": observations,
    }))
}

/// `/evolution/insights/analyze { limit?, projectId?, model?, thinkingLevel? }`
pub(crate) fn analyze_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(20)
        .clamp(5, 60);
    let project_id = str_param(params, "projectId");
    let forge = forge_for(data_dir)?;
    let payload = build_analysis_payload(&forge, limit, project_id)?;
    let payload_text = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let truncated = payload_text.chars().count() > MAX_PROMPT_CHARS;
    let user_prompt = format!(
        "Historical task data (JSON):\n{}{}",
        truncate_chars(&payload_text, MAX_PROMPT_CHARS),
        if truncated {
            "\n(payload truncated)"
        } else {
            ""
        }
    );
    let model = model_once::resolve_action_model(data_dir, params);
    let thinking = model_once::resolve_action_thinking(data_dir, params, "medium");
    let raw = model_once::prompt_once_blocking(
        data_dir,
        INSIGHTS_SYSTEM_PROMPT,
        &user_prompt,
        model,
        thinking,
        120,
    )?;
    let mut result = parse_insights_reply(&raw)?;
    if let Some(obj) = result.as_object_mut() {
        obj.insert(
            "analyzed".into(),
            json!({
                "runs": payload["runAggregate"]["runs"],
                "missions": payload["missions"].as_array().map(|a| a.len()).unwrap_or(0),
                "observations": payload["observations"].as_array().map(|a| a.len()).unwrap_or(0),
                "truncated": truncated,
                "projectId": project_id,
                "scope": if project_id.is_some() { "project" } else { "global" },
            }),
        );
        obj.insert("generatedAt".into(), json!(now_ms()));
    }
    Ok(result.to_string())
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "ai-insight".into()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn finding_title(finding: &Value) -> String {
    truncate_chars(
        get_str(finding, &["title", "proposalTitle", "proposal_title"]).unwrap_or("AI 建议"),
        80,
    )
}

fn duplicate_proposal(
    existing: &[EvolutionProposal],
    kind: &str,
    title: &str,
    hypothesis: &str,
    scope_pid: Option<&str>,
) -> Option<String> {
    existing.iter().find_map(|p| {
        if p.target_kind.as_str() != kind || proposal_project_id(p, None).as_deref() != scope_pid {
            return None;
        }
        if p.hypothesis == hypothesis {
            return Some(format!("已有相同建议的提案：{title}"));
        }
        if p.proposed_change.get("title").and_then(|v| v.as_str()) == Some(title) {
            return Some(format!("已有同名提案：{title}"));
        }
        None
    })
}

fn apply_one(
    service: &EvolutionService,
    storage: &Arc<forge_store::Storage>,
    existing: &[EvolutionProposal],
    finding: &Value,
    project_id: Option<&str>,
    index: usize,
) -> Result<EvolutionProposal, String> {
    let title = finding_title(finding);
    let area = get_str(finding, &["area"]).unwrap_or("quality");
    let evidence = get_str(finding, &["evidence"]).unwrap_or("");
    let suggestion = get_str(finding, &["suggestion"]).unwrap_or("");
    let rule = get_str(finding, &["rule"]).unwrap_or("");
    let hypothesis = truncate_chars(
        format!(
            "{}{}",
            if evidence.is_empty() {
                String::new()
            } else {
                format!("证据：{evidence}。")
            },
            if suggestion.is_empty() {
                format!("建议：{title}")
            } else {
                format!("建议：{suggestion}")
            }
        )
        .trim(),
        1200,
    );
    let kind = normalize_target_kind(
        get_str(finding, &["targetKind", "target_kind"]).unwrap_or("knowledge"),
    );
    let wants_project = kind != "team" && get_str(finding, &["scope"]) != Some("global");
    if wants_project
        && project_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
    {
        return Err(
            "当前未选择项目，无法生成「本项目」提案；请先选择项目或将作用域改为「全局」".into(),
        );
    }
    let scope_pid: Option<String> = if wants_project {
        project_id.map(str::to_string)
    } else {
        None
    };
    let scope_pref = if scope_pid.is_some() {
        "project"
    } else {
        "global"
    };
    let mut proposal = match kind {
        "skill" => {
            let skill_id = match get_str(finding, &["skillId", "skill_id"]) {
                Some(id)
                    if id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
                {
                    id.to_string()
                }
                _ => {
                    let slug = slugify(&title);
                    if slug == "ai-insight" {
                        format!("ai-insight-{}", index + 1)
                    } else {
                        slug
                    }
                }
            };
            if existing.iter().any(|p| {
                p.target_kind.as_str() == "skill"
                    && proposal_project_id(p, None).as_deref() == scope_pid.as_deref()
                    && p.proposed_change.get("skill_id").and_then(|v| v.as_str())
                        == Some(skill_id.as_str())
            }) {
                return Err(format!("已有同名技能提案：{skill_id}"));
            }
            let content = if rule.is_empty() { suggestion } else { rule };
            if content.trim().is_empty() {
                return Err("缺少技能内容（rule/suggestion）".into());
            }
            service
                .create_skill_candidate_in_scope(
                    None,
                    &skill_id,
                    content,
                    None,
                    &hypothesis,
                    scope_pid.as_deref(),
                )
                .map_err(|e| e.to_string())
        }
        "context_policy" => {
            if let Some(reason) = duplicate_proposal(
                existing,
                "context_policy",
                &title,
                &hypothesis,
                scope_pid.as_deref(),
            ) {
                return Err(reason);
            }
            let raw = finding
                .get("config")
                .and_then(|c| c.get("max_total_tokens"))
                .and_then(|v| v.as_u64())
                .unwrap_or(4_500);
            let config = json!({"max_total_tokens": raw.clamp(3_000, 6_000)});
            service
                .create_config_candidate(
                    None,
                    "context_policy",
                    "global",
                    config,
                    &hypothesis,
                    Some("low"),
                )
                .map_err(|e| e.to_string())
        }
        "workflow" => {
            if let Some(reason) = duplicate_proposal(
                existing,
                "workflow",
                &title,
                &hypothesis,
                scope_pid.as_deref(),
            ) {
                return Err(reason);
            }
            let mut config = finding.get("config").cloned().unwrap_or(Value::Null);
            let policy = workflow_policy_from_config(config.clone());
            if policy.pipeline.is_none()
                && policy.min_verify_level.is_none()
                && policy.instructions.is_empty()
            {
                let instructions = if rule.is_empty() { suggestion } else { rule };
                if instructions.trim().is_empty() {
                    return Err("workflow 配置为空".into());
                }
                config = json!({"instructions": instructions});
            }
            service
                .create_config_candidate(
                    None,
                    "workflow",
                    "global",
                    config,
                    &hypothesis,
                    Some("medium"),
                )
                .map_err(|e| e.to_string())
        }
        "agent" => {
            if let Some(reason) =
                duplicate_proposal(existing, "agent", &title, &hypothesis, scope_pid.as_deref())
            {
                return Err(reason);
            }
            let target_id =
                get_str(finding, &["targetId", "target_id"]).unwrap_or("builtin:general");
            let mutation = match finding
                .get("config")
                .filter(|v| v.is_object() && v.get("kind").is_some())
            {
                Some(cfg) => cfg.clone(),
                None => {
                    let instructions = if rule.is_empty() { suggestion } else { rule };
                    if instructions.trim().is_empty() {
                        return Err("agent 缺少 instructions".into());
                    }
                    json!({"kind": "set_instructions", "instructions": instructions})
                }
            };
            service
                .create_agent_candidate(None, target_id, &hypothesis, &mutation)
                .map_err(|e| e.to_string())
        }
        "team" => {
            if let Some(reason) = duplicate_proposal(existing, "team", &title, &hypothesis, None) {
                return Err(reason);
            }
            let target_id =
                get_str(finding, &["targetId", "target_id"]).ok_or("team 需要 targetId")?;
            let mutation = finding
                .get("config")
                .filter(|v| v.is_object() && v.get("kind").is_some())
                .cloned()
                .ok_or("team 需要 config（set_max_concurrency / set_coordination）")?;
            service
                .create_team_candidate(None, target_id, &hypothesis, &mutation)
                .map_err(|e| e.to_string())
        }
        _ => {
            let rule_text = if rule.is_empty() { suggestion } else { rule };
            if rule_text.trim().is_empty() {
                return Err("缺少规则内容（rule/suggestion）".into());
            }
            if existing.iter().any(|p| {
                p.target_kind.as_str() == "knowledge"
                    && proposal_project_id(p, None).as_deref() == scope_pid.as_deref()
                    && p.proposed_change.get("title").and_then(|v| v.as_str())
                        == Some(title.as_str())
            }) {
                return Err(format!("已有同名知识提案：{title}"));
            }
            let mut scope = json!({"category": area, "source": "ai_insight"});
            if let Some(pid) = &scope_pid {
                scope["projectId"] = json!(pid);
            } else {
                scope["projectId"] = json!("global");
            }
            service
                .create_knowledge_candidate(None, &title, rule_text, scope, &hypothesis)
                .map_err(|e| e.to_string())
        }
    }?;
    let mut change = proposal.proposed_change.clone();
    if let Some(obj) = change.as_object_mut() {
        obj.insert("scope_preference".into(), json!(scope_pref));
        obj.insert(
            "project_scope_id".into(),
            json!(scope_pid.as_deref().unwrap_or("global")),
        );
    }
    storage
        .set_evolution_proposal_change(
            proposal.id.as_str(),
            &change.to_string(),
            forge_domain::now_millis(),
        )
        .map_err(|e| e.to_string())?;
    proposal.proposed_change = change;
    Ok(proposal)
}

/// `/evolution/insights/apply { findings: [...], projectId? }` → creates
/// human-reviewable candidate proposals for the selected findings.
pub(crate) fn apply_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let findings = params
        .get("findings")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if findings.is_empty() {
        return Err("findings is required".into());
    }
    let project_id = str_param(params, "projectId").map(str::to_string);
    let forge = forge_for(data_dir)?;
    let service = forge.evolution();
    let mut existing = service.list_proposals(1000).map_err(|e| e.to_string())?;
    let mut created: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for (index, finding) in findings.iter().enumerate() {
        match apply_one(
            &service,
            &forge.storage,
            &existing,
            finding,
            project_id.as_deref(),
            index,
        ) {
            Ok(proposal) => {
                created.push(json!({
                    "index": index,
                    "id": proposal.id.as_str(),
                    "targetKind": proposal.target_kind.as_str(),
                    "targetId": proposal.target_id,
                    "title": finding_title(finding),
                }));
                existing.push(proposal);
            }
            Err(reason) => skipped.push(json!({
                "index": index,
                "title": finding_title(finding),
                "reason": reason,
            })),
        }
    }
    Ok(json!({"created": created, "skipped": skipped}).to_string())
}

#[cfg(test)]
#[path = "evolution_insights_tests.rs"]
mod tests;
