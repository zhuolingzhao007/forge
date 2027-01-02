//! Conversation/task export: Markdown or JSON for all runs in a task thread.

use crate::{now_ms, truncate_chars};
use crate::handlers::tool_call_json;
use crate::host_runtime::forge_for;
use crate::tasks::is_safe_id;
use forge_application::Forge;
use serde_json::{Value, json};
use std::path::Path;

fn md_escape(text: &str) -> String {
    text.to_string()
}

fn transcript_payload(forge: &Forge, run_id: &str) -> Option<Value> {
    let events = forge.runs.events(run_id, 0, 1000).ok()?;
    for event in events.iter().rev() {
        if event.event_type == "agent.transcript" {
            if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                return Some(v);
            }
        }
    }
    None
}

fn run_export_json(forge: &Forge, run: &forge_domain::Run) -> Value {
    let run_id = run.id.as_str();
    let payload = transcript_payload(forge, run_id).unwrap_or(Value::Null);
    let calls = forge.storage.list_tool_calls(run_id).unwrap_or_default();
    let verification = forge.storage.list_verification_results(run_id).unwrap_or_default();
    let tools: Vec<Value> = calls
        .iter()
        .map(|call| {
            let item = tool_call_json(call);
            json!({
                "id": call.id,
                "name": call.name,
                "arguments": item.get("args").cloned().unwrap_or(Value::Null),
                "output": item.get("output").cloned().unwrap_or(Value::Null),
                "success": call.success,
                "durationMs": call.duration_ms,
            })
        })
        .collect();
    let verifications: Vec<Value> = verification
        .iter()
        .map(|(outcome, level, result_json)| {
            json!({
                "level": level,
                "outcome": outcome,
                "result": serde_json::from_str::<Value>(result_json).unwrap_or(Value::Null),
            })
        })
        .collect();
    json!({
        "runId": run_id,
        "request": run.request,
        "status": run.status.as_str(),
        "createdAt": run.created_at,
        "updatedAt": run.updated_at,
        "text": payload.get("text").cloned().unwrap_or(Value::String(String::new())),
        "segments": payload.get("segments").cloned().unwrap_or(Value::Null),
        "model": payload.get("model").cloned().unwrap_or(Value::Null),
        "modelRef": payload.get("modelRef").cloned().unwrap_or(Value::Null),
        "thinkingLevel": payload.get("thinkingLevel").cloned().unwrap_or(Value::Null),
        "approvalPolicy": payload.get("approvalPolicy").cloned().unwrap_or(Value::Null),
        "agentId": payload.get("agentId").cloned().unwrap_or(Value::Null),
        "skills": payload.get("skills").cloned().unwrap_or(Value::Null),
        "usage": payload.get("usage").cloned().unwrap_or(Value::Null),
        "durationMs": payload.get("durationMs").cloned().unwrap_or(Value::Null),
        "error": payload.get("error").cloned().unwrap_or(Value::Null),
        "toolCalls": tools,
        "attachments": payload.get("attachments").cloned().unwrap_or(Value::Null),
        "verification": verifications,
    })
}

fn render_markdown(task_id: &str, project: Option<&str>, runs: &[Value]) -> String {
    let first_prompt = runs
        .first()
        .and_then(|r| r.get("request").and_then(|v| v.as_str()))
        .unwrap_or(task_id);
    let mut out = String::new();
    out.push_str("# Forge 任务导出\n\n");
    out.push_str(&format!("- 任务 ID: `{task_id}`\n"));
    out.push_str(&format!("- 项目: {}\n", project.unwrap_or("-")));
    out.push_str(&format!("- 轮次: {}\n", runs.len()));
    out.push_str(&format!("- 导出时间: {}\n\n", now_ms()));
    out.push_str(&format!("> {}\n\n", md_escape(&truncate_chars(first_prompt, 300))));

    for (idx, run) in runs.iter().enumerate() {
        out.push_str(&format!("---\n\n## 第 {} 轮\n\n", idx + 1));
        out.push_str(&format!("- 状态: {}\n", run["status"].as_str().unwrap_or("-")));
        if let Some(model) = run["model"].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("- 模型: {model}\n"));
        }
        if let Some(agent) = run["agentId"].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("- Agent: {agent}\n"));
        }
        if let Some(level) = run["thinkingLevel"].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("- 思考程度: {level}\n"));
        }
        if let Some(policy) = run["approvalPolicy"].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("- 审批策略: {policy}\n"));
        }
        if let Some(skills) = run["skills"].as_array().filter(|a| !a.is_empty()) {
            let names: Vec<&str> = skills.iter().filter_map(|s| s.as_str()).collect();
            out.push_str(&format!("- Skills: {}\n", names.join(", ")));
        }
        if let Some(ms) = run["durationMs"].as_u64() {
            out.push_str(&format!("- 耗时: {} ms\n", ms));
        }
        let usage = &run["usage"];
        if usage.is_object() {
            out.push_str(&format!(
                "- 用量: 输入 {} / 输出 {} / 缓存读 {} / 缓存写 {} / 费用 ${:.4}\n",
                usage.get("input").and_then(|v| v.as_u64()).unwrap_or(0),
                usage.get("output").and_then(|v| v.as_u64()).unwrap_or(0),
                usage.get("cacheRead").and_then(|v| v.as_u64()).unwrap_or(0),
                usage.get("cacheWrite").and_then(|v| v.as_u64()).unwrap_or(0),
                usage.get("costUsd").and_then(|v| v.as_f64()).unwrap_or(0.0)
            ));
        }
        if let Some(error) = run["error"].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("- 错误: {error}\n"));
        }
        out.push_str(&format!("\n### 用户\n\n{}\n\n", md_escape(run["request"].as_str().unwrap_or(""))));
        out.push_str("### 助手\n\n");
        let segments = run["segments"].as_array();
        if let Some(segments) = segments.filter(|s| !s.is_empty()) {
            for seg in segments {
                match seg.get("type").and_then(|v| v.as_str()) {
                    Some("text") => {
                        let text = seg.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        if !text.trim().is_empty() {
                            out.push_str(text.trim());
                            out.push_str("\n\n");
                        }
                    }
                    Some("thinking") => {
                        let text = seg.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        if !text.trim().is_empty() {
                            out.push_str("<details><summary>思考过程</summary>\n\n");
                            out.push_str(text.trim());
                            out.push_str("\n\n</details>\n\n");
                        }
                    }
                    Some("tool") => {
                        if let Some(tool) = seg.get("tool") {
                            out.push_str(&format!(
                                "- 工具 `{}` {}: {}\n",
                                tool.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                                tool.get("arg").and_then(|v| v.as_str()).unwrap_or(""),
                                tool.get("state").and_then(|v| v.as_str()).unwrap_or("")
                            ));
                        }
                    }
                    Some("compaction") => {
                        let summary = seg.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                        out.push_str("<details><summary>上下文压缩</summary>\n\n");
                        out.push_str(summary.trim());
                        out.push_str("\n\n</details>\n\n");
                    }
                    _ => {}
                }
            }
            out.push('\n');
        } else {
            let text = run["text"].as_str().unwrap_or("");
            out.push_str(text.trim());
            out.push_str("\n\n");
        }
        let tools = run["toolCalls"].as_array();
        if let Some(tools) = tools.filter(|t| !t.is_empty()) {
            out.push_str("### 工具调用\n\n");
            for tool in tools {
                out.push_str(&format!(
                    "- `{}` ({}) {} ms\n",
                    tool["name"].as_str().unwrap_or(""),
                    if tool["success"].as_bool().unwrap_or(true) { "成功" } else { "失败" },
                    tool["durationMs"].as_i64().unwrap_or(0)
                ));
            }
            out.push('\n');
        }
        let verification = run["verification"].as_array();
        if let Some(verification) = verification.filter(|v| !v.is_empty()) {
            out.push_str("### 验证\n\n");
            for v in verification {
                out.push_str(&format!(
                    "- {}: {}\n",
                    v["level"].as_str().unwrap_or(""),
                    v["outcome"].as_str().unwrap_or("")
                ));
            }
            out.push('\n');
        }
    }
    out
}

/// `/task/export { taskId, format?, save? }` → `{ taskId, format, filename, content, path? }`.
pub(crate) fn export_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let task_id = params
        .get("taskId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing taskId")?;
    if !is_safe_id(task_id) {
        return Err("invalid taskId".into());
    }
    let format = params.get("format").and_then(|v| v.as_str()).unwrap_or("markdown");
    if !matches!(format, "markdown" | "json") {
        return Err("format must be markdown or json".into());
    }
    let save = params.get("save").and_then(|v| v.as_bool()).unwrap_or(false);
    let forge = forge_for(data_dir)?;
    let mut entries = forge
        .storage
        .list_runs_for_task(task_id, 100_000)
        .map_err(|e| e.to_string())?;
    if entries.is_empty() {
        return Err("任务不存在或没有可导出的轮次".into());
    }
    entries.sort_by_key(|(run, _)| run.created_at);
    let project_name = entries
        .first()
        .and_then(|(run, _)| {
            forge
                .projects
                .list()
                .ok()
                .and_then(|list| list.into_iter().find(|p| p.id == run.project_id).map(|p| p.name))
        });
    let runs: Vec<Value> = entries
        .iter()
        .map(|(run, _)| run_export_json(&forge, run))
        .collect();
    let content = if format == "json" {
        serde_json::to_string_pretty(&json!({
            "taskId": task_id,
            "project": project_name,
            "exportedAt": now_ms(),
            "runs": runs,
        }))
        .map_err(|e| e.to_string())?
    } else {
        render_markdown(task_id, project_name.as_deref(), &runs)
    };
    let ext = if format == "json" { "json" } else { "md" };
    let short_id: String = task_id.chars().take(8).collect();
    let filename = format!("forge-task-{short_id}-{}.{ext}", now_ms());
    let path_out = if save {
        let dir = data_dir.join("exports");
        std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建导出目录: {e}"))?;
        let target = dir.join(&filename);
        std::fs::write(&target, &content).map_err(|e| format!("写入导出文件失败: {e}"))?;
        Some(target.to_string_lossy().into_owned())
    } else {
        None
    };
    Ok(json!({
        "taskId": task_id,
        "format": format,
        "filename": filename,
        "content": content,
        "path": path_out,
    })
    .to_string())
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
