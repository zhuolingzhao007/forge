use forge_domain::{AttemptId, RunId, TaskId};
use forge_domain::{ObservabilityStore, SpanRecord};
use serde::{Deserialize, Serialize};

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

/// Record a finished tool span through the store; called by ToolGateway.
pub fn record_tool_span(
    storage: &dyn ObservabilityStore,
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

/// Record a completed model request span. `attributes` should carry requestId,
/// model, firstTokenMs, generationMs, token counts, stopReason, toolCallCount and
/// optional outputBreakdown; unavailable fields are omitted or null (never fabricated).
pub fn record_model_span(
    storage: &dyn ObservabilityStore,
    run_id: &str,
    task_id: Option<&str>,
    started_at_ms: u64,
    duration_ms: u64,
    attributes: serde_json::Value,
) {
    let record = SpanRecord {
        id: uuid::Uuid::new_v4().to_string(),
        run_id: run_id.to_string(),
        task_id: task_id.map(|t| t.to_string()),
        attempt_id: None,
        parent_id: None,
        kind: SpanKind::ModelInference.as_str().to_string(),
        started_at_ms,
        finished_at_ms: Some(started_at_ms + duration_ms),
        attributes_json: attributes.to_string(),
    };
    if let Err(err) = storage.insert_span(&record) {
        eprintln!("[forge] failed to record model span: {err}");
    }
}
