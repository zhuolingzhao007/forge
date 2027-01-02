use async_trait::async_trait;
use forge_domain::{now_millis, RunId};
use forge_environment::{
    shared_cache_violation, validate_command, ProcessError, ProcessSpec, ProcessSupervisor,
    ProjectConfig, ReferenceRegistry, ResourceCoordinator,
};
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult, ToolHandler};
use forge_store::{Storage, ToolCallRecord};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

mod catalog;
mod helpers;
mod mcp;
mod plugin_tools;
mod policy;
mod router;
pub use router::SessionToolRouter;
mod tools_codegraph;
mod tools_context;
mod tools_memory;
mod tools_read;
mod tools_run;
mod tools_team;
mod tools_web;
mod tools_write;

pub use catalog::{
    content_hash, is_skipped_file, readonly_mission_tool_names,
    readonly_mission_tool_names_with_plugins, session_tool_names, worker_tool_names,
    workspace_files, TOOL_NAMES,
};
#[allow(unused_imports)]
use catalog::{
    DEFAULT_READ_LINES, MAX_LIST_ENTRIES, MAX_READ_BYTES, MAX_READ_CHARS, MAX_SCAN_FILES,
    MAX_SEARCH_MATCHES, SKIP_DIRS, shell_edit_reason,
};
pub use policy::{
    ApprovalGate, ApprovalRequest, PlanApprovalGate, PlanDecision, SandboxTier, UserQuestionGate,
    UserQuestionRequest, WriteGuard, WritePolicy,
};
use helpers::*;
pub use mcp::{
    configured_servers, delete_mcp_server, import_mcp_servers, list_servers_with_meta,
    probe_mcp_server, set_mcp_server_enabled, upsert_mcp_server,
};
pub use plugin_tools::PluginTools;

pub struct ToolGateway {
    root: PathBuf,
    policy: WritePolicy,
    storage: Option<Arc<Storage>>,
    run_id: Option<RunId>,
    write_scope: Option<Vec<String>>,
    supervisor: ProcessSupervisor,
    resources: Option<Arc<ResourceCoordinator>>,
    references: Option<ReferenceRegistry>,
    config: ProjectConfig,
    plugins: Arc<PluginTools>,
    context_scope_path: String,
    read_ledger: Mutex<HashMap<String, String>>,
    probes: Mutex<forge_intelligence::ProbeManager>,
    codegraph: Arc<dyn forge_codegraph::CodeGraphProvider>,
    question_gate: Option<Arc<dyn UserQuestionGate>>,
    /// Optional directory where pre-edit file backups are stored per run for undo.
    checkpoint_dir: Option<PathBuf>,
    checkpoint_paths: Mutex<HashSet<String>>,
    checkpoint_history_lock: Mutex<()>,
    /// Per-relative-path async locks preventing TOCTOU lost updates when parallel tool calls edit the same file.
    file_write_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Optional Forge data dir; `<dir>/mcp.json` supplies global MCP servers.
    mcp_dir: Option<PathBuf>,
    mcp: Mutex<mcp::McpRuntime>,
    /// Remembered command prefixes auto-approved under the Ask policy.
    command_allowlist: Vec<String>,
    /// Remembered `tool:path` actions auto-approved under the Ask policy.
    action_allowlist: Vec<String>,
    sandbox_tier: SandboxTier,
    plan_gate: Option<Arc<dyn PlanApprovalGate>>,
    plan_barrier: tokio::sync::RwLock<()>,
    write_guard: Option<Arc<dyn WriteGuard>>,
    /// Team channel recipient id (`team:<run_id>`) for team_publish/team_inbox.
    team_channel: Option<String>,
    /// Sender id (task local id) used by team_publish.
    team_sender: Option<String>,
    /// Non-security output budget for `read_file` (chars, clamped 2k..=32k).
    max_read_chars: usize,
    /// Non-security default command timeout when tool args omit `timeout_seconds` (10..=300s).
    default_command_timeout_secs: u64,
}

struct ToolFailure {
    code: &'static str,
    message: String,
}

impl ToolFailure {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    fn into_result(self) -> ToolExecuteResult {
        ToolExecuteResult::failure(self.code, self.message)
    }
}

fn graph_failure(tool: &str, err: forge_domain::ForgeError) -> ToolFailure {
    let message = err.to_string();
    let code = if message.contains("symbol not found") {
        "NOT_FOUND"
    } else {
        "CODEGRAPH_ERROR"
    };
    ToolFailure::new(code, format!("{tool}: {message}"))
}

#[derive(Deserialize)]
struct WriteArgs {
    path: String,
    content: String,
    #[serde(default)]
    expected_hash: Option<String>,
}
#[derive(Deserialize)]
struct TextEdit {
    old_text: String,
    new_text: String,
}
#[derive(Deserialize)]
struct RunCommandArgs {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}
#[derive(Deserialize)]
struct CodegraphContextArgs {
    symbol: String,
    path: Option<String>,
    line: Option<u32>,
    #[serde(default)]
    depth: Option<usize>,
    #[serde(default)]
    include: Option<Vec<String>>,
    #[serde(default)]
    max_tokens: Option<usize>,
}
#[derive(Deserialize)]
struct CodegraphImpactArgs {
    symbol: String,
    path: Option<String>,
    line: Option<u32>,
    #[serde(default)]
    depth: Option<usize>,
}
#[derive(Deserialize)]
struct ReplaceSymbolBodyArgs {
    path: String,
    symbol: String,
    body: String,
    expected_hash: String,
}
#[derive(Deserialize)]
struct EngineeringContextArgs {
    #[serde(default)]
    symbols: Vec<String>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    objective: Option<String>,
    #[serde(default)]
    depth: Option<usize>,
    #[serde(default)]
    max_tokens: Option<usize>,
}
#[derive(Deserialize)]
struct EditArgs {
    path: String,
    expected_hash: String,
    edits: Vec<TextEdit>,
}

impl ToolGateway {
    pub fn new(
        root: impl AsRef<Path>,
        policy: WritePolicy,
    ) -> Result<Self, forge_domain::ForgeError> {
        let root = root.as_ref().canonicalize()?;
        let context_scope_path = root.to_string_lossy().into_owned();
        Ok(Self {
            root,
            policy,
            storage: None,
            run_id: None,
            write_scope: None,
            supervisor: ProcessSupervisor::in_memory(),
            resources: None,
            references: None,
            config: ProjectConfig::default(),
            plugins: PluginTools::builtin_default(),
            context_scope_path,
            read_ledger: Mutex::new(HashMap::new()),
            probes: Mutex::new(forge_intelligence::ProbeManager::default()),
            codegraph: Arc::new(forge_codegraph::LocalCodeGraphProvider::new()),
            question_gate: None,
            checkpoint_dir: None,
            checkpoint_paths: Mutex::new(HashSet::new()),
            checkpoint_history_lock: Mutex::new(()),
            file_write_locks: Mutex::new(HashMap::new()),
            mcp_dir: None,
            mcp: Mutex::new(mcp::McpRuntime::default()),
            command_allowlist: Vec::new(),
            action_allowlist: Vec::new(),
            sandbox_tier: SandboxTier::Off,
            plan_gate: None,
            plan_barrier: tokio::sync::RwLock::new(()),
            write_guard: None,
            team_channel: None,
            team_sender: None,
            max_read_chars: MAX_READ_CHARS,
            default_command_timeout_secs: 60,
        })
    }

    /// Enable team_publish/team_inbox on a shared channel for this worker task.
    pub fn with_team_channel(
        mut self,
        channel: impl Into<String>,
        sender: impl Into<String>,
    ) -> Self {
        self.team_channel = Some(channel.into());
        self.team_sender = Some(sender.into());
        self
    }

    /// Require user approval before a submitted plan is accepted.
    pub fn with_plan_gate(mut self, gate: Arc<dyn PlanApprovalGate>) -> Self {
        self.plan_gate = Some(gate);
        self
    }

    pub fn with_write_guard(mut self, guard: Arc<dyn WriteGuard>) -> Self {
        self.write_guard = Some(guard);
        self
    }

    /// Store pre-edit copies of touched files under `<dir>/<run_id>` so the run can be undone.
    pub fn with_checkpoint_dir(mut self, dir: PathBuf) -> Self {
        self.checkpoint_dir = Some(dir);
        self
    }

    /// Attach an interactive clarification gate used by the `ask_user` tool.
    pub fn with_question_gate(mut self, gate: Arc<dyn UserQuestionGate>) -> Self {
        self.question_gate = Some(gate);
        self
    }

    /// Also load MCP server configs from `<data_dir>/mcp.json`.
    pub fn with_mcp_dir(mut self, dir: PathBuf) -> Self {
        self.mcp_dir = Some(dir);
        self
    }

    /// Command prefixes auto-approved under the Ask policy (e.g. "cargo test").
    pub fn with_command_allowlist(mut self, prefixes: Vec<String>) -> Self {
        self.command_allowlist = prefixes;
        self
    }

    /// Remembered `tool:path` actions auto-approved under the Ask policy.
    pub fn with_action_allowlist(mut self, actions: Vec<String>) -> Self {
        self.action_allowlist = actions;
        self
    }

    /// Select the command sandbox tier (off / workspace / strict).
    pub fn with_sandbox_tier(mut self, tier: SandboxTier) -> Self {
        self.sandbox_tier = tier;
        self
    }

    /// Apply non-security runtime tool preferences (output char budget, default timeout).
    /// Never touches `policy`, `sandbox_tier`, allowlists or approval gates.
    pub fn with_runtime_tool_limits(
        mut self,
        max_read_chars: usize,
        default_timeout_secs: u64,
    ) -> Self {
        self.max_read_chars = max_read_chars.clamp(2_000, 32_000);
        self.default_command_timeout_secs = default_timeout_secs.clamp(10, 300);
        self
    }

    pub(crate) fn action_allowlisted(&self, tool: &str, path: &str) -> bool {
        let key = format!("{tool}:{path}");
        self.action_allowlist.iter().any(|rule| rule == &key)
    }

    pub(crate) fn command_allowlisted(&self, program: &str, args: &[String]) -> bool {
        let head = program.rsplit('/').next().unwrap_or(program);
        let mut tokens: Vec<&str> = vec![head];
        tokens.extend(args.iter().map(String::as_str));
        self.command_allowlist.iter().any(|prefix| {
            let wanted: Vec<&str> = prefix.split_whitespace().collect();
            !wanted.is_empty()
                && wanted.len() <= tokens.len()
                && wanted.iter().zip(&tokens).all(|(a, b)| a == b)
        })
    }

    /// Asks the user a structured question; without a gate it
    /// returns a fallback instruction so the model continues with stated assumptions.
    async fn ask_user(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let question = args
            .get("question")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ToolFailure::new("INVALID_ARGUMENT", "ask_user requires a non-empty question")
            })?
            .to_string();
        let options: Vec<String> = args
            .get("options")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .take(6)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let allow_free_text = args
            .get("allowFreeText")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
            || options.is_empty();
        let answer = match &self.question_gate {
            Some(gate) => {
                gate.ask(&UserQuestionRequest {
                    question: question.clone(),
                    options: options.clone(),
                    allow_free_text,
                    run_id: self.run_id.as_ref().map(|r| r.to_string()),
                })
                .await
            }
            None => "(no interactive user is available; proceed with your best judgment and state your assumption)".into(),
        };
        Ok(ToolExecuteResult::text(
            format!("User answered: {answer}"),
            json!({"question": question, "answer": answer}),
        ))
    }

    /// Replace the code-graph provider (external MCP / tree-sitter / LSP adapters
    /// can be injected without changing tool schemas).
    pub fn with_codegraph(mut self, provider: Arc<dyn forge_codegraph::CodeGraphProvider>) -> Self {
        self.codegraph = provider;
        self
    }

    /// Attach deterministic execution environment: process journal/supervision,
    /// resource coordination, reference registry and project config/constraints.
    pub fn with_environment(
        mut self,
        config: ProjectConfig,
        references: Option<ReferenceRegistry>,
        supervisor: ProcessSupervisor,
        resources: Option<Arc<ResourceCoordinator>>,
    ) -> Self {
        self.config = config;
        self.references = references;
        self.supervisor = supervisor;
        self.resources = resources;
        self
    }

    /// Restrict write/edit tools to paths matching one of these glob patterns.
    pub fn with_write_scope(mut self, patterns: Vec<String>) -> Self {
        self.write_scope = Some(patterns);
        self
    }

    pub fn with_storage(mut self, storage: Arc<Storage>, run_id: Option<RunId>) -> Self {
        self.storage = Some(storage);
        self.run_id = run_id;
        self
    }

    /// Attach enabled plugins (plugin tools, instructions, read/run hooks).
    pub fn with_plugins(mut self, plugins: Arc<PluginTools>) -> Self {
        self.plugins = plugins;
        self
    }

    /// Shares the context index across isolated worktrees of one project.
    pub fn with_context_scope(mut self, scope: impl Into<String>) -> Self {
        self.context_scope_path = scope.into();
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    async fn execute_inner(&self, name: &str, args: Value, session_id: &str) -> ToolExecuteResult {
        // Pi may dispatch several tools together. A plan must see all previous edits and
        // finish handing off before any concurrent tool can touch the same workspace.
        let _review;
        let _ordinary;
        if let Some(gate) = &self.plan_gate {
            if name == "submit_plan" {
                _review = self.plan_barrier.write().await;
            } else {
                _ordinary = self.plan_barrier.read().await;
            }
            if gate.tools_closed() {
                return ToolExecuteResult::failure(
                    "TURN_DELEGATED",
                    "Report the delegated result. Do not repeat the work.",
                );
            }
        }
        if let Some(denied) = self.plugins.gate(name) {
            return denied;
        }
        let outcome = if self.plugins.claims(name) {
            self.plugins.execute(self, name, args, session_id).await
        } else {
            match name {
                "read_file" => self.read_file(args, session_id),
                "inspect_file" => self.inspect_file(args),
                "read_files" => self.read_files(args, session_id),
                "read_ranges" => self.read_ranges(args),
                "query_json" => self.query_json(args),
                "get_file_outline" => self.get_file_outline(args),
                "read_symbols" => self.read_symbols(args),
                "get_public_api" => self.get_public_api(args),
                "read_reference" => self.read_reference(args, session_id),
                "list_files" => self.list_files(args),
                "search_code" => self.search_code(args),
                "write_file" => self.write_file(args, session_id).await,
                "edit_file" => self.edit_file(args, session_id).await,
                "replace_symbol_body" => self.replace_symbol_body(args, session_id).await,
                "run_command" => self.run_command(args, session_id).await,
                "get_project_info" => Ok(self.project_info()),
                "submit_plan" => self.submit_plan(args).await,
                "submit_result" => Ok(self.submit_result(args)),
                "ask_user" => self.ask_user(args).await,
                "mcp_list_tools" => self.mcp_list_tools(args),
                "mcp_call" => self.mcp_call(args).await,
                "mcp_list_resources" => self.mcp_list_resources(args),
                "mcp_read_resource" => self.mcp_read_resource(args),
                "web_search" => self.web_search(args).await,
                "screenshot" => self.screenshot(args).await,
                "memory_search" => self.memory_search(args),
                "memory_get" => self.memory_get(args),
                "team_publish" => self.team_publish(args),
                "team_inbox" => self.team_inbox(args),
                other => Err(ToolFailure::new(
                    "UNKNOWN_TOOL",
                    format!("unknown tool: {other}"),
                )),
            }
        };
        match outcome {
            Ok(result) => result,
            Err(failure) => failure.into_result(),
        }
    }

    /// Executes a tool without recording a span or tool_call row (used when retrying an
    /// existing persisted tool call).
    pub async fn execute_direct(
        &self,
        name: &str,
        arguments: Value,
        session_id: &str,
    ) -> ToolExecuteResult {
        self.execute_inner(name, arguments, session_id).await
    }
}

#[async_trait]
impl ToolHandler for ToolGateway {
    async fn execute(&self, params: forge_protocol::tools::ToolExecuteParams) -> ToolExecuteResult {
        let started = Instant::now();
        let result = self
            .execute_inner(&params.name, params.arguments.clone(), &params.session_id)
            .await;
        let duration_ms = started.elapsed().as_millis() as i64;
        if let Some(storage) = &self.storage {
            let started_at = (now_millis() - duration_ms).max(0) as u64;
            forge_observability::record_tool_span(
                storage,
                self.run_id.as_ref(),
                None,
                None,
                &params.name,
                started_at,
                duration_ms.max(0) as u64,
                result.success,
            );
            let mut result_json = serde_json::to_string(&result).unwrap_or_default();
            if result_json.len() > 8000 {
                truncate_utf8_bytes(&mut result_json, 8000);
                result_json.push_str("…(truncated)");
            }
            let record = ToolCallRecord {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: params.session_id.clone(),
                run_id: self.run_id.as_ref().map(|r| r.to_string()),
                invocation_id: Some(params.invocation_id.clone()),
                tool_call_id: Some(params.tool_call_id.clone()),
                name: params.name.clone(),
                arguments_json: params.arguments.to_string(),
                result_json,
                success: result.success,
                duration_ms,
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_tool_call(&record) {
                eprintln!("[forge] failed to record tool call: {err}");
            }
        }
        result
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "router_tests.rs"]
mod router_tests;

#[cfg(test)]
#[path = "codegraph_tool_tests.rs"]
mod codegraph_tool_tests;

#[cfg(test)]
#[path = "engineering_context_tool_tests.rs"]
mod engineering_context_tool_tests;

#[cfg(test)]
#[path = "semantic_edit_tool_tests.rs"]
mod semantic_edit_tool_tests;

#[cfg(test)]
#[path = "context_tool_tests.rs"]
mod context_tool_tests;

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod sandbox_tests;

#[cfg(test)]
#[path = "memory_tool_tests.rs"]
mod memory_tool_tests;

#[cfg(test)]
#[path = "team_tool_tests.rs"]
mod team_tool_tests;
