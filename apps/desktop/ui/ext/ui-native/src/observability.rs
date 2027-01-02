//! Cost and observability aggregation: per-run token/cache/waste summary from
//! `RunReport` + transcript usage, plus per-request model spans for the selected run.

use crate::truncate_chars;
use crate::host_runtime::forge_for;
use forge_application::Forge;
use serde_json::{Value, json};
use std::path::Path;

fn num(v: Option<&Value>) -> u64 {
    v.and_then(|x| x.as_u64()).unwrap_or(0)
}

fn fnum(v: Option<&Value>) -> f64 {
    v.and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn transcript_meta(forge: &Forge, run_id: &str) -> (Value, String, Value, Option<String>) {
    let mut usage = json!({"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0, "costUsd": 0.0});
    let mut model = String::new();
    let mut model_ref = Value::Null;
    let mut agent_id: Option<String> = None;
    if let Ok(events) = forge.runs.events(run_id, 0, 1000) {
        for event in events.iter().rev() {
            if event.event_type != "agent.transcript" {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                if let Some(u) = v.get("usage") {
                    usage = u.clone();
                }
                if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
                    model = m.to_string();
                }
                if let Some(mr) = v.get("modelRef") {
                    model_ref = mr.clone();
                }
                if let Some(a) = v
                    .get("agentId")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                {
                    agent_id = Some(a.to_string());
                }
            }
            break;
        }
    }
    (usage, model, model_ref, agent_id)
}

/// Per-run cost/waste metrics for the most recent runs. Shared by the Cost page
/// (`/observability`) and the Evolution Center's historical-task analysis.
pub(crate) fn collect_runs(forge: &Forge, limit: usize) -> Result<Vec<Value>, String> {
    let entries = forge
        .storage
        .list_recent_runs_with_project(limit)
        .map_err(|e| e.to_string())?;
    let mut runs: Vec<Value> = Vec::new();
    for (run, _thread_id, project) in &entries {
        let run_id = run.id.as_str();
        let report = match forge_observability::build_run_report(&forge.storage, run_id) {
            Ok(report) => report,
            Err(_) => continue,
        };
        let (usage, model, model_ref, agent_id) = transcript_meta(forge, run_id);
        let input = if report.total_input_tokens > 0 {
            report.total_input_tokens
        } else {
            num(usage.get("input"))
        };
        let output = if report.total_output_tokens > 0 {
            report.total_output_tokens
        } else {
            num(usage.get("output"))
        };
        let cache_read = if report.cache_read_tokens > 0 {
            report.cache_read_tokens
        } else {
            num(usage.get("cacheRead"))
        };
        let cache_write = if report.cache_write_tokens > 0 {
            report.cache_write_tokens
        } else {
            num(usage.get("cacheWrite"))
        };
        let cost = fnum(usage.get("costUsd"));
        let hit_denom = input + cache_read;
        let cache_hit_rate = if hit_denom > 0 {
            cache_read as f64 / hit_denom as f64
        } else {
            0.0
        };
        let reasoning = report.reasoning_tokens;
        runs.push(json!({
            "runId": run_id,
            "projectId": run.project_id,
            "project": project,
            "request": truncate_chars(&run.request, 90),
            "status": run.status.as_str(),
            "createdAt": run.created_at,
            "updatedAt": run.updated_at,
            "model": model,
            "modelRef": model_ref,
            "agentId": agent_id,
            "wallMs": report.wall_time_ms,
            "modelRequests": report.model_requests,
            "modelInferenceWallMs": report.model_inference_wall_ms,
            "inputTokens": input,
            "outputTokens": output,
            "cacheReadTokens": cache_read,
            "cacheWriteTokens": cache_write,
            "reasoningTokens": reasoning,
            "cacheHitRate": cache_hit_rate,
            "costUsd": cost,
            "toolCalls": report.tool_calls,
            "failedToolCalls": report.failed_tool_calls,
            "duplicateFileReads": report.duplicate_file_reads,
            "duplicateCommands": report.duplicate_commands,
            "editConflicts": report.edit_conflicts,
            "filesChanged": report.files_changed,
            "resourceWaitMs": report.resource_wait_ms,
            "verificationOutcomes": report.verification_outcomes,
            "outputBreakdown": {
                "toolCallTokens": report.output_breakdown.tool_call_tokens,
                "codeTokens": report.output_breakdown.code_tokens,
                "explanationTokens": report.output_breakdown.explanation_tokens,
                "otherTokens": report.output_breakdown.other_tokens,
            },
        }));
    }
    Ok(runs)
}

/// `/observability { limit?, run_id? }` → aggregate summary, per-run metrics and
/// per-request model spans for the selected run.
pub(crate) fn route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(20)
        .clamp(1, 100);
    let forge = forge_for(data_dir)?;
    let param_run = params
        .get("run_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let runs = collect_runs(&forge, limit)?;

    let mut total_cost = 0.0f64;
    let mut total_input = 0u64;
    let mut total_output = 0u64;
    let mut total_cache_read = 0u64;
    let mut total_cache_write = 0u64;
    let mut total_reasoning = 0u64;
    let mut total_requests = 0u64;
    let mut total_inference_ms = 0u64;
    let mut total_tool_calls = 0u64;
    let mut total_failed_tools = 0u64;
    let mut total_dup_reads = 0u64;
    let mut total_dup_cmds = 0u64;
    let mut total_conflicts = 0u64;
    let mut total_files_changed = 0u64;
    let mut total_resource_wait = 0u64;
    for row in &runs {
        total_cost += fnum(row.get("costUsd"));
        total_input += num(row.get("inputTokens"));
        total_output += num(row.get("outputTokens"));
        total_cache_read += num(row.get("cacheReadTokens"));
        total_cache_write += num(row.get("cacheWriteTokens"));
        total_reasoning += num(row.get("reasoningTokens"));
        total_requests += num(row.get("modelRequests"));
        total_inference_ms += num(row.get("modelInferenceWallMs"));
        total_tool_calls += num(row.get("toolCalls"));
        total_failed_tools += num(row.get("failedToolCalls"));
        total_dup_reads += num(row.get("duplicateFileReads"));
        total_dup_cmds += num(row.get("duplicateCommands"));
        total_conflicts += num(row.get("editConflicts"));
        total_files_changed += num(row.get("filesChanged"));
        total_resource_wait += num(row.get("resourceWaitMs"));
    }

    let selected_run_id = param_run.or_else(|| {
        runs.first()
            .and_then(|r| r["runId"].as_str())
            .map(str::to_string)
    });
    let mut requests: Vec<Value> = Vec::new();
    if let Some(run_id) = &selected_run_id {
        if let Ok(mut spans) = forge.storage.list_spans(run_id) {
            spans.retain(|s| s.kind == "model_inference");
            spans.sort_by_key(|s| s.started_at_ms);
            for span in spans {
                let attrs: Value =
                    serde_json::from_str(&span.attributes_json).unwrap_or(Value::Null);
                let elapsed = span
                    .finished_at_ms
                    .unwrap_or(span.started_at_ms)
                    .saturating_sub(span.started_at_ms);
                requests.push(json!({
                    "requestId": attrs.get("requestId").cloned().unwrap_or(Value::Null),
                    "model": attrs.get("model").cloned().unwrap_or(Value::Null),
                    "startedAtMs": span.started_at_ms,
                    "totalMs": attrs.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(elapsed),
                    "firstTokenMs": attrs.get("firstTokenMs").cloned().unwrap_or(Value::Null),
                    "generationMs": attrs.get("generationMs").cloned().unwrap_or(Value::Null),
                    "inputTokens": attrs.get("inputTokens").cloned().unwrap_or(Value::Null),
                    "outputTokens": attrs.get("outputTokens").cloned().unwrap_or(Value::Null),
                    "cacheReadTokens": attrs.get("cacheReadTokens").cloned().unwrap_or(Value::Null),
                    "cacheWriteTokens": attrs.get("cacheWriteTokens").cloned().unwrap_or(Value::Null),
                    "reasoningTokens": attrs.get("reasoningTokens").cloned().unwrap_or(Value::Null),
                    "toolCallCount": attrs.get("toolCallCount").cloned().unwrap_or(Value::Null),
                    "stopReason": attrs.get("stopReason").cloned().unwrap_or(Value::Null),
                    "outputBreakdown": attrs.get("outputBreakdown").cloned().unwrap_or(Value::Null),
                }));
            }
        }
    }
    let total_hit_denom = total_input + total_cache_read;
    let summary = json!({
        "runs": runs.len(),
        "costUsd": total_cost,
        "inputTokens": total_input,
        "outputTokens": total_output,
        "cacheReadTokens": total_cache_read,
        "cacheWriteTokens": total_cache_write,
        "reasoningTokens": total_reasoning,
        "totalTokens": total_input + total_output + total_cache_read + total_cache_write,
        "cacheHitRate": if total_hit_denom > 0 { total_cache_read as f64 / total_hit_denom as f64 } else { 0.0 },
        "modelRequests": total_requests,
        "modelInferenceWallMs": total_inference_ms,
        "toolCalls": total_tool_calls,
        "failedToolCalls": total_failed_tools,
        "duplicateFileReads": total_dup_reads,
        "duplicateCommands": total_dup_cmds,
        "editConflicts": total_conflicts,
        "filesChanged": total_files_changed,
        "resourceWaitMs": total_resource_wait,
    });
    Ok(json!({
        "summary": summary,
        "runs": runs,
        "selectedRunId": selected_run_id,
        "requests": requests,
    })
    .to_string())
}

#[cfg(test)]
#[path = "observability_tests.rs"]
mod tests;
