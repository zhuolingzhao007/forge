use super::union_duration;
use forge_domain::{ObservabilityStore, ToolCallRecord};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OutputBreakdownSummary {
    pub tool_call_tokens: u64,
    pub code_tokens: u64,
    pub explanation_tokens: u64,
    pub other_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RunReport {
    pub run_id: String,
    pub wall_time_ms: u64,
    pub cumulative_span_ms: u64,
    pub by_kind_wall_ms: BTreeMap<String, u64>,
    pub span_count: usize,
    pub tool_calls: usize,
    pub failed_tool_calls: usize,
    pub files_read: usize,
    pub unique_files_read: usize,
    pub duplicate_file_reads: usize,
    pub files_changed: usize,
    pub commands_executed: usize,
    pub duplicate_commands: usize,
    pub edit_conflicts: usize,
    pub verification_outcomes: Vec<String>,
    #[serde(default)]
    pub model_requests: usize,
    #[serde(default)]
    pub model_inference_wall_ms: u64,
    #[serde(default)]
    pub total_input_tokens: u64,
    #[serde(default)]
    pub total_output_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    #[serde(default)]
    pub resource_wait_ms: u64,
    #[serde(default)]
    pub output_breakdown: OutputBreakdownSummary,
}

pub fn duplicate_reads(calls: &[ToolCallRecord]) -> (usize, usize, usize) {
    let mut files_read = 0usize;
    let mut seen = HashSet::new();
    let mut duplicates = 0usize;
    for call in calls.iter().filter(|c| c.name == "read_file") {
        files_read += 1;
        let path = serde_json::from_str::<serde_json::Value>(&call.arguments_json)
            .ok()
            .and_then(|v| v.get("path").and_then(|p| p.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        // a duplicate read is the same path + same hash metadata if available, else same path
        let hash = serde_json::from_str::<serde_json::Value>(&call.result_json)
            .ok()
            .and_then(|v| v.pointer("/metadata/sha256").and_then(|h| h.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        if !seen.insert(format!("{path}:{hash}")) {
            duplicates += 1;
        }
    }
    (files_read, seen.len(), duplicates)
}

pub fn build_run_report(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<RunReport, String> {
    let run = storage
        .get_run(run_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("run not found: {run_id}"))?;
    let spans = storage.list_spans(run_id).map_err(|e| e.to_string())?;
    let calls = storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let verification = storage.list_verification_results(run_id).map_err(|e| e.to_string())?;

    let mut by_kind_intervals: BTreeMap<String, Vec<(u64, u64)>> = BTreeMap::new();
    let mut cumulative = 0u64;
    let mut min_start = u64::MAX;
    let mut max_end = 0u64;
    for span in &spans {
        let end = span.finished_at_ms.unwrap_or(span.started_at_ms);
        cumulative += end.saturating_sub(span.started_at_ms);
        min_start = min_start.min(span.started_at_ms);
        max_end = max_end.max(end);
        by_kind_intervals
            .entry(span.kind.clone())
            .or_default()
            .push((span.started_at_ms, end));
    }
    let by_kind_wall_ms: BTreeMap<String, u64> = by_kind_intervals.into_iter().map(|(k, v)| (k, union_duration(v))).collect();
    let span_wall = if spans.is_empty() { 0 } else { max_end.saturating_sub(min_start) };
    let wall_time_ms = span_wall.max((run.updated_at.max(run.created_at) - run.created_at).max(0) as u64);
    let (files_read, unique_files_read, duplicate_file_reads) = duplicate_reads(&calls);
    let files_changed = calls
        .iter()
        .filter(|c| matches!(c.name.as_str(), "write_file" | "edit_file") && c.success)
        .count();
    let commands_executed = calls.iter().filter(|c| c.name == "run_command").count();
    let mut seen_cmds = HashSet::new();
    let mut duplicate_commands = 0usize;
    for call in calls.iter().filter(|c| c.name == "run_command") {
        if !seen_cmds.insert(call.arguments_json.clone()) {
            duplicate_commands += 1;
        }
    }
    let edit_conflicts = calls.iter().filter(|c| c.result_json.contains("EDIT_CONFLICT")).count();
    let verification_outcomes = verification.into_iter().map(|(outcome, level, _)| format!("{level}:{outcome}")).collect();
    let mut model_requests = 0usize;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read = 0u64;
    let mut cache_write = 0u64;
    let mut reasoning = 0u64;
    let mut output_breakdown = OutputBreakdownSummary::default();
    for span in &spans {
        if span.kind != "model_inference" {
            continue;
        }
        model_requests += 1;
        let attrs: serde_json::Value = serde_json::from_str(&span.attributes_json).unwrap_or_default();
        input_tokens += attrs.get("inputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        output_tokens += attrs.get("outputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        cache_read += attrs.get("cacheReadTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        cache_write += attrs.get("cacheWriteTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        reasoning += attrs.get("reasoningTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        if let Some(breakdown) = attrs.get("outputBreakdown") {
            output_breakdown.tool_call_tokens += breakdown.get("toolCallTokens").and_then(|v| v.as_u64()).unwrap_or(0);
            output_breakdown.code_tokens += breakdown.get("codeTokens").and_then(|v| v.as_u64()).unwrap_or(0);
            output_breakdown.explanation_tokens += breakdown.get("explanationTokens").and_then(|v| v.as_u64()).unwrap_or(0);
            output_breakdown.other_tokens += breakdown.get("otherTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        }
    }
    let resource_wait_ms: u64 = calls
        .iter()
        .filter(|c| c.name == "run_command")
        .filter_map(|c| {
            serde_json::from_str::<serde_json::Value>(&c.result_json)
                .ok()
                .and_then(|v| v.pointer("/metadata/resource_wait_ms").and_then(|w| w.as_u64()))
        })
        .sum();
    let model_inference_wall_ms = by_kind_wall_ms.get("model_inference").copied().unwrap_or(0);
    Ok(RunReport {
        run_id: run_id.to_string(),
        wall_time_ms,
        cumulative_span_ms: cumulative,
        by_kind_wall_ms,
        span_count: spans.len(),
        tool_calls: calls.len(),
        failed_tool_calls: calls.iter().filter(|c| !c.success).count(),
        files_read,
        unique_files_read,
        duplicate_file_reads,
        files_changed,
        commands_executed,
        duplicate_commands,
        edit_conflicts,
        verification_outcomes,
        model_requests,
        model_inference_wall_ms,
        total_input_tokens: input_tokens,
        total_output_tokens: output_tokens,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        reasoning_tokens: reasoning,
        resource_wait_ms,
        output_breakdown,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineEntry {
    pub kind: String,
    pub label: String,
    pub task_id: Option<String>,
    pub started_at_ms: u64,
    pub duration_ms: u64,
    pub attributes: serde_json::Value,
}

pub fn build_timeline(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<Vec<TimelineEntry>, String> {
    let mut entries: Vec<TimelineEntry> = storage
        .list_spans(run_id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|span| {
            let attrs: serde_json::Value = serde_json::from_str(&span.attributes_json).unwrap_or_default();
            let label = attrs
                .get("tool")
                .and_then(|v| v.as_str())
                .or_else(|| attrs.get("requestId").and_then(|v| v.as_str()))
                .or_else(|| attrs.get("model").and_then(|v| v.as_str()))
                .unwrap_or(span.kind.as_str())
                .to_string();
            TimelineEntry {
                kind: span.kind,
                label,
                task_id: span.task_id,
                started_at_ms: span.started_at_ms,
                duration_ms: span.finished_at_ms.unwrap_or(span.started_at_ms).saturating_sub(span.started_at_ms),
                attributes: attrs,
            }
        })
        .collect();
    entries.sort_by(|a, b| a.started_at_ms.cmp(&b.started_at_ms).then_with(|| a.kind.cmp(&b.kind)));
    Ok(entries)
}
