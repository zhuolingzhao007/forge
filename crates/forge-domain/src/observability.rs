use crate::{ForgeError, Run};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpanRecord {
    pub id: String,
    pub run_id: String,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
    pub parent_id: Option<String>,
    pub kind: String,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub attributes_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub session_id: String,
    pub run_id: Option<String>,
    pub invocation_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub name: String,
    pub arguments_json: String,
    pub result_json: String,
    pub success: bool,
    pub duration_ms: i64,
    pub created_at: i64,
}

/// Narrow read/append port for execution telemetry analysis.
pub trait ObservabilityStore: Send + Sync {
    fn get_run(&self, run_id: &str) -> Result<Option<Run>, ForgeError>;
    fn list_spans(&self, run_id: &str) -> Result<Vec<SpanRecord>, ForgeError>;
    fn list_tool_calls(&self, run_id: &str) -> Result<Vec<ToolCallRecord>, ForgeError>;
    fn list_verification_results(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String, String)>, ForgeError>;
    fn list_task_ids_by_status(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, ForgeError>;
    fn list_task_dependencies(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, ForgeError>;
    fn insert_span(&self, span: &SpanRecord) -> Result<(), ForgeError>;
}

impl<T: ObservabilityStore + ?Sized> ObservabilityStore for std::sync::Arc<T> {
    fn get_run(&self, run_id: &str) -> Result<Option<Run>, ForgeError> {
        (**self).get_run(run_id)
    }

    fn list_spans(&self, run_id: &str) -> Result<Vec<SpanRecord>, ForgeError> {
        (**self).list_spans(run_id)
    }

    fn list_tool_calls(&self, run_id: &str) -> Result<Vec<ToolCallRecord>, ForgeError> {
        (**self).list_tool_calls(run_id)
    }

    fn list_verification_results(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String, String)>, ForgeError> {
        (**self).list_verification_results(run_id)
    }

    fn list_task_ids_by_status(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, ForgeError> {
        (**self).list_task_ids_by_status(run_id)
    }

    fn list_task_dependencies(
        &self,
        run_id: &str,
    ) -> Result<Vec<(String, String)>, ForgeError> {
        (**self).list_task_dependencies(run_id)
    }

    fn insert_span(&self, span: &SpanRecord) -> Result<(), ForgeError> {
        (**self).insert_span(span)
    }
}
