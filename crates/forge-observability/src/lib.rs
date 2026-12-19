use forge_domain::{now_millis, RunId, TaskId, AttemptId};
use forge_store::{Storage, SpanRecord, ToolCallRecord};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanKind {
    Planning,
    Scheduling,
    WaitingDependency,
    WaitingResource,
    WaitingApproval,
    ContextAssembly,
    ModelInference,
    ToolExecution,
    FileRead,
    FileWrite,
    CodeSearch,
    WorkspacePreparation,
    Compilation,
    Verification,
    Integration,
    Recovery,
}

impl SpanKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Planning => "planning",
            Self::Scheduling => "scheduling",
            Self::WaitingDependency => "waiting_dependency",
            Self::WaitingResource => "waiting_resource",
            Self::WaitingApproval => "waiting_approval",
            Self::ContextAssembly => "context_assembly",
            Self::ModelInference => "model_inference",
            Self::ToolExecution => "tool_execution",
            Self::FileRead => "file_read",
            Self::FileWrite => "file_write",
            Self::CodeSearch => "code_search",
            Self::WorkspacePreparation => "workspace_preparation",
            Self::Compilation => "compilation",
            Self::Verification => "verification",
            Self::Integration => "integration",
            Self::Recovery => "recovery",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "planning" => Self::Planning,
            "scheduling" => Self::Scheduling,
            "waiting_dependency" => Self::WaitingDependency,
            "waiting_resource" => Self::WaitingResource,
            "waiting_approval" => Self::WaitingApproval,
            "context_assembly" => Self::ContextAssembly,
            "model_inference" => Self::ModelInference,
            "tool_execution" => Self::ToolExecution,
            "file_read" => Self::FileRead,
            "file_write" => Self::FileWrite,
            "code_search" => Self::CodeSearch,
            "workspace_preparation" => Self::WorkspacePreparation,
            "compilation" => Self::Compilation,
            "verification" => Self::Verification,
            "integration" => Self::Integration,
            "recovery" => Self::Recovery,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionSpan {
    pub id: String,
    pub run_id: String,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
    pub parent_id: Option<String>,
    pub kind: SpanKind,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub attributes: serde_json::Value,
}

pub fn union_duration(mut intervals: Vec<(u64, u64)>) -> u64 {
    intervals.retain(|(s, e)| e >= s);
    if intervals.is_empty() {
        return 0;
    }
    intervals.sort_by_key(|x| x.0);
    let mut current = intervals[0];
    let mut total = 0u64;
    for (start, end) in intervals.into_iter().skip(1) {
        if start <= current.1 {
            current.1 = current.1.max(end);
        } else {
            total += current.1 - current.0;
            current = (start, end);
        }
    }
    total + (current.1 - current.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

pub fn build_run_report(storage: &Storage, run_id: &str) -> Result<RunReport, String> {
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
    let by_kind_wall_ms = by_kind_intervals.into_iter().map(|(k, v)| (k, union_duration(v))).collect();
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
    })
}

/// Record a finished tool span through the store; called by ToolGateway.
pub fn record_tool_span(
    storage: &Storage,
    run_id: Option<&RunId>,
    task_id: Option<&TaskId>,
    attempt_id: Option<&AttemptId>,
    tool_name: &str,
    started_at_ms: u64,
    duration_ms: u64,
    success: bool,
) {
    let Some(run_id) = run_id else { return };
    let kind = match tool_name {
        "read_file" | "list_files" => SpanKind::FileRead,
        "search_code" => SpanKind::CodeSearch,
        "write_file" | "edit_file" => SpanKind::FileWrite,
        "run_command" => SpanKind::ToolExecution,
        _ => SpanKind::ToolExecution,
    };
    let record = SpanRecord {
        id: uuid::Uuid::new_v4().to_string(),
        run_id: run_id.to_string(),
        task_id: task_id.map(|t| t.to_string()),
        attempt_id: attempt_id.map(|a| a.to_string()),
        parent_id: None,
        kind: kind.as_str().to_string(),
        started_at_ms,
        finished_at_ms: Some(started_at_ms + duration_ms),
        attributes_json: serde_json::json!({"tool": tool_name, "success": success}).to_string(),
    };
    if let Err(err) = storage.insert_span(&record) {
        eprintln!("[forge] failed to record span: {err}");
    }
}

pub fn make_span(run_id: &str, kind: SpanKind, started_at_ms: u64, finished_at_ms: Option<u64>) -> ExecutionSpan {
    ExecutionSpan {
        id: uuid::Uuid::new_v4().to_string(),
        run_id: run_id.to_string(),
        task_id: None,
        attempt_id: None,
        parent_id: None,
        kind,
        started_at_ms,
        finished_at_ms,
        attributes: serde_json::json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn union_and_duplicate_reads() {
        assert_eq!(union_duration(vec![(0, 10), (5, 15), (14, 20)]), 20);
        let call = |path: &str, hash: &str| ToolCallRecord {
            id: "c".into(), session_id: "s".into(), run_id: Some("r".into()), invocation_id: None,
            tool_call_id: None, name: "read_file".into(),
            arguments_json: serde_json::json!({"path": path}).to_string(),
            result_json: serde_json::json!({"metadata": {"sha256": hash}}).to_string(),
            success: true, duration_ms: 1, created_at: now_millis(),
        };
        let calls = vec![call("a", "h1"), call("a", "h1"), call("b", "h2")];
        let (total, unique, dups) = duplicate_reads(&calls);
        assert_eq!((total, unique, dups), (3, 2, 1));
    }
}
