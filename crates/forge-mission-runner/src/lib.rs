//! Mission execution engine for the desktop host.
//!
//! Owns the single Pi session pump, `<50ms` deterministic Task Context Packet builder,
//! LayerFS isolation adapter, shift-left `VerificationEngine` runner,
//! read-only review/redteam gates, and DAG worker/planner scheduling loop.

pub mod context;
pub mod isolation;
pub mod review;
pub mod runner;
pub mod runtime;
pub mod verification;
pub mod worktree_ws;

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use forge_application::Forge;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, TaskState};
use forge_protocol::runtime::ModelRef;
use forge_runtime::PiRuntime;
use forge_tools::{SandboxTier, SessionToolRouter, WritePolicy};
use serde_json::Value;

pub use isolation::IsolationMode;
pub use runner::{active_worker_count, evict_warm_sessions_for_mission, MissionRunner};
pub use runtime::{LoopControl, SessionRunState, SessionSpec, TokenUsage};

/// Execution profile resolved per planner / worker / review invocation.
#[derive(Debug, Clone)]
pub struct ExecutionProfile {
    pub model: Option<ModelRef>,
    /// Ordered fallback models tried automatically on retryable 429 / rate-limit / TTFT stalls.
    pub fallback_models: Vec<ModelRef>,
    pub thinking_level: String,
    pub approval_policy: String,
    pub sandbox_tier: SandboxTier,
    pub isolation: IsolationMode,
    /// Optional role/agent instructions appended to user payload (preserves shared KV prefix).
    pub extra_instructions: Option<String>,
    /// Optional explicit tool allowlist override (e.g. restricted agent preset).
    pub tools_override: Option<Vec<String>>,
    /// Optional skills to attach to Pi session.
    pub skills: Vec<String>,
    /// Enabled plugins (tools, prompt instructions, read/run hooks).
    pub plugins: Arc<forge_tools::PluginTools>,
    pub report_only: bool,
}

impl Default for ExecutionProfile {
    fn default() -> Self {
        Self {
            model: None,
            fallback_models: Vec::new(),
            thinking_level: "medium".into(),
            approval_policy: "allow".into(),
            sandbox_tier: SandboxTier::Workspace,
            isolation: IsolationMode::auto(),
            extra_instructions: None,
            tools_override: None,
            skills: Vec::new(),
            plugins: forge_tools::PluginTools::builtin_default(),
            report_only: false,
        }
    }
}

/// Desktop integration points for the orchestration loop.
#[async_trait]
pub trait RunnerHooks: Send + Sync {
    async fn runtime(&self, data_dir: &Path) -> Result<Arc<PiRuntime>, String>;

    fn tool_router(&self) -> Arc<SessionToolRouter>;

    fn resolve_execution(
        &self,
        forge: &Arc<Forge>,
        state: &MissionState,
        task: Option<&TaskState>,
    ) -> ExecutionProfile;

    fn workspace_context(&self, _workspace: &Path, _state: &MissionState) -> String {
        String::new()
    }

    fn prompt_images(
        &self,
        _forge: &Arc<Forge>,
        _state: &MissionState,
    ) -> Result<Vec<forge_protocol::runtime::PromptImage>, String> {
        Ok(Vec::new())
    }

    fn write_policy(
        &self,
        _service: &Arc<MissionService>,
        _mission_id: &str,
        _attempt_id: &str,
        profile: &ExecutionProfile,
    ) -> WritePolicy {
        match profile.approval_policy.as_str() {
            "readonly" => WritePolicy::Deny,
            _ => WritePolicy::Allow,
        }
    }

    fn on_trace(
        &self,
        forge: &Arc<Forge>,
        mission_id: &str,
        attempt_id: &str,
        kind: &str,
        tool: Option<&str>,
        text: &str,
    ) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let body: String = trimmed.chars().take(4000).collect();
        let _ = forge.storage.mission_trace_append(
            mission_id,
            attempt_id,
            forge_domain::now_millis(),
            kind,
            tool,
            &body,
        );
    }

    fn on_release_mission(&self, _mission_id: &str) {}

    fn on_release_attempt(&self, _mission_id: &str, _attempt_id: &str) {}

    fn on_attempt_finished(&self, _forge: &Arc<Forge>, _mission_id: &str, _attempt_id: &str) {}
}

pub(crate) fn event_field<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

pub(crate) fn summarize_tool_detail(params: &Value) -> String {
    let name = event_field(params, "name");
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let s = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let raw = match name {
        "read_file" | "write_file" | "edit_file" | "get_file_outline" | "replace_symbol_body" => {
            s("path").to_string()
        }
        "search_code" => s("query").to_string(),
        "list_files" => s("path").to_string(),
        "run_command" => {
            let prog = s("program");
            let rest: Vec<&str> = args
                .get("args")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                .unwrap_or_default();
            if rest.is_empty() {
                prog.to_string()
            } else {
                format!("{prog} {}", rest.join(" "))
            }
        }
        _ => String::new(),
    };
    raw.chars().take(180).collect()
}
