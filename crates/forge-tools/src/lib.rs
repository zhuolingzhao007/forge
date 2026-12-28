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

mod helpers;
mod mcp;
mod tools_codegraph;
mod tools_context;
mod tools_memory;
mod tools_read;
mod tools_run;
mod tools_team;
mod tools_web;
mod tools_write;

use helpers::*;
pub use mcp::{
    configured_servers, delete_mcp_server, import_mcp_servers, list_servers_with_meta,
    probe_mcp_server, set_mcp_server_enabled, upsert_mcp_server,
};
pub use tools_context::{
    extend_context_tools, CONTEXT_EXEC_TOOL_NAMES, CONTEXT_MODE_INSTRUCTIONS,
    CONTEXT_READ_TOOL_NAMES, CONTEXT_TOOL_NAMES,
};

/// Tool names exposed to a Pi session; Context Mode appends its ctx_* toolset.
/// Canonical BLAKE3 hex hash matching `read_file`/`edit_file`/`write_file` `expected_hash`.
pub fn content_hash(text: &str) -> String {
    helpers::hash_text(text)
}

pub fn session_tool_names(context_mode: bool) -> Vec<String> {
    let mut names: Vec<String> = TOOL_NAMES.iter().map(|s| s.to_string()).collect();
    if context_mode {
        for name in CONTEXT_TOOL_NAMES {
            if !names.iter().any(|existing| existing == name) {
                names.push((*name).to_string());
            }
        }
    }
    names
}

/// Lean role-scoped toolset for Mission / Team coding workers.
/// Omits planner/chat/unconfigured tools (`submit_plan`, `ask_user`, `screenshot`,
/// `web_search`, unused `mcp_*`, unwired `team_*`, and overlapping read variants).
pub fn worker_tool_names(has_mcp: bool, has_memory: bool) -> Vec<String> {
    let mut names: Vec<String> = vec![
        "read_file",
        "read_files",
        "edit_file",
        "write_file",
        "search_code",
        "list_files",
        "run_command",
        "get_file_outline",
        "codegraph_context",
        "codegraph_impact",
        "engineering_context",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if has_memory {
        names.push("memory_search".into());
        names.push("memory_get".into());
    }
    if has_mcp {
        names.push("mcp_list_tools".into());
        names.push("mcp_call".into());
        names.push("mcp_list_resources".into());
        names.push("mcp_read_resource".into());
    }
    names
}

/// Lean read-only toolset for Mission planner and review gates.
pub fn readonly_mission_tool_names() -> Vec<String> {
    vec![
        "read_file",
        "read_files",
        "search_code",
        "list_files",
        "get_file_outline",
        "read_symbols",
        "codegraph_context",
        "codegraph_impact",
        "engineering_context",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// Workspace-relative text files under `root`, sorted, skipping the same
/// directories and extensions the `list_files` tool skips. The desktop project
/// tree reuses this so it shows what the agent can see. `root` is canonicalized
/// so symlinked temp paths on macOS still strip cleanly.
pub fn workspace_files(root: &Path, limit: usize) -> Vec<String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut files = Vec::new();
    collect_files(&root, &root, &mut files);
    files.sort();
    files.truncate(limit);
    files
}

pub const TOOL_NAMES: &[&str] = &[
    "read_file",
    "inspect_file",
    "read_files",
    "read_ranges",
    "query_json",
    "get_file_outline",
    "read_symbols",
    "get_public_api",
    "read_reference",
    "codegraph_context",
    "codegraph_impact",
    "engineering_context",
    "replace_symbol_body",
    "list_files",
    "search_code",
    "write_file",
    "edit_file",
    "run_command",
    "get_project_info",
    "submit_plan",
    "submit_result",
    "ask_user",
    "mcp_list_tools",
    "mcp_call",
    "mcp_list_resources",
    "mcp_read_resource",
    "web_search",
    "screenshot",
    "memory_search",
    "memory_get",
    "team_publish",
    "team_inbox",
];

const MAX_READ_BYTES: u64 = 1_000_000;
const DEFAULT_READ_LINES: usize = 500;
const MAX_READ_CHARS: usize = 16_000;
const MAX_LIST_ENTRIES: usize = 500;
const MAX_SEARCH_MATCHES: usize = 100;
const MAX_SCAN_FILES: usize = 5000;
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".forge",
    ".build",
    ".swiftpm",
    "DerivedData",
    "__pycache__",
    ".venv",
    "venv",
    ".pytest_cache",
    ".mypy_cache",
    ".gradle",
    ".dart_tool",
    ".next",
    ".nuxt",
    "Pods",
    ".cache",
    ".nsh",
    ".codegraph",
];
const SKIP_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "ico", "tiff", "tif", "heic", "mp3", "wav", "ogg",
    "flac", "mp4", "mov", "avi", "mkv", "webm", "pdf", "zip", "tar", "gz", "bz2", "xz", "7z",
    "rar", "jar", "bin", "dat", "class", "o", "a", "dylib", "so", "dll", "exe", "ttf", "otf",
    "woff", "woff2", "eot", "sqlite", "db",
];

pub fn is_skipped_file(name: &str) -> bool {
    if name == ".DS_Store" || name.starts_with("._") {
        return true;
    }
    name.rsplit_once('.')
        .map(|(_, ext)| {
            SKIP_EXTENSIONS
                .iter()
                .any(|skip| ext.eq_ignore_ascii_case(skip))
        })
        .unwrap_or(false)
}

fn has_output_redirect(script: &str) -> bool {
    let bytes = script.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'>' {
            continue;
        }
        let prev = if i > 0 { bytes[i - 1] } else { 0 };
        let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        if next != b'&' && !matches!(prev, b'-' | b'=' | b'>') {
            return true;
        }
    }
    false
}

fn looks_like_file_write(code: &str) -> bool {
    const WRITE_MARKERS: &[&str] = &[
        ".write(",
        "write_text(",
        "write_bytes(",
        "writefile(",
        "writefilesync(",
        "write_file(",
        "fs.write",
        "os.remove(",
        "os.unlink(",
        "os.rename(",
        "os.replace(",
        "shutil.",
        "fileutils.",
    ];
    if WRITE_MARKERS.iter().any(|marker| code.contains(marker)) {
        return true;
    }
    let opens_file = code.contains("open(") || code.contains(".open(");
    let write_mode = [
        "'w'", "\"w\"", "'wb'", "\"wb\"", "'a'", "\"a\"", "'x'", "\"x\"",
    ]
    .iter()
    .any(|mode| code.contains(mode));
    opens_file && write_mode
}

fn shell_write_verb(code: &str) -> bool {
    const VERBS: &[&str] = &[
        "touch ",
        "cp ",
        "mv ",
        "rm ",
        "ln ",
        "truncate ",
        "install ",
        "dd ",
        "mkdir ",
    ];
    code.split(|c| matches!(c, ';' | '&' | '|' | '\n'))
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .any(|seg| VERBS.iter().any(|verb| seg.starts_with(verb)))
}

/// Deterministic guard for the observed bypass: scoped team workers editing source
/// through inline shell/interpreter commands instead of edit_file/write_file.
/// Script-file invocations (build/test scripts) stay allowed.
fn shell_edit_reason(program: &str, args: &[String]) -> Option<&'static str> {
    let exe = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    let exe = exe.trim_end_matches(".exe").trim_end_matches(".cmd");
    let inline = args.iter().any(|a| {
        if matches!(a.as_str(), "-c" | "-e" | "--eval" | "-p" | "--print") {
            return true;
        }
        if !a.starts_with('-') || a.starts_with("--") || a.len() < 2 {
            return false;
        }
        // Combined short flags such as `bash -lc`, `sh -ec`, `python -uc`, `node -pe`.
        let flags = &a[1..];
        flags.contains('c') || flags.contains('e') || flags.contains('p')
    });
    let in_place = args.iter().any(|a| {
        a == "-i" || a.starts_with("-i") || a == "--in-place" || a.starts_with("--in-place=")
    });
    if matches!(exe, "sed" | "gsed" | "perl" | "ruby") && in_place {
        return Some("in-place editing");
    }
    if exe == "tee" {
        return Some("tee file writing");
    }
    if !inline {
        return None;
    }
    let code = args.join(" ").to_ascii_lowercase();
    let script = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if matches!(
        exe,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "cmd" | "powershell" | "pwsh"
    ) {
        if has_output_redirect(&script)
            || looks_like_file_write(&script)
            || shell_write_verb(&script)
        {
            return Some("shell file writing");
        }
        return None;
    }
    if exe.starts_with("python") || matches!(exe, "node" | "nodejs" | "ruby" | "perl" | "php") {
        if looks_like_file_write(&code) {
            return Some("interpreter file writing");
        }
    } else if matches!(exe, "awk" | "gawk" | "nawk")
        && code.contains("print")
        && has_output_redirect(&code)
    {
        return Some("awk file writing");
    }
    None
}

#[derive(Clone)]
pub struct ApprovalRequest {
    pub tool: String,
    pub path: Option<String>,
    pub summary: String,
    pub run_id: Option<String>,
    pub detail: Option<String>,
}

#[async_trait]
pub trait ApprovalGate: Send + Sync {
    async fn approve(&self, request: &ApprovalRequest) -> bool;
}

/// Synchronous last-moment write check (e.g. mission paused / attempt aborted).
/// Called immediately before approval and file mutation for every policy.
pub trait WriteGuard: Send + Sync {
    fn check_write(&self, tool: &str, path: &str) -> Result<(), String>;
}

#[derive(Clone)]
pub enum WritePolicy {
    Allow,
    Deny,
    Ask(Arc<dyn ApprovalGate>),
}

/// Command execution sandbox tiers layered on top of approval policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxTier {
    Off,
    Workspace,
    Strict,
}

impl SandboxTier {
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "off" => Self::Off,
            "strict" => Self::Strict,
            _ => Self::Workspace,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Workspace => "workspace",
            Self::Strict => "strict",
        }
    }
}

/// Structured clarification request from the model to the interactive user.
pub struct UserQuestionRequest {
    pub question: String,
    pub options: Vec<String>,
    pub allow_free_text: bool,
    pub run_id: Option<String>,
}

#[async_trait]
pub trait UserQuestionGate: Send + Sync {
    async fn ask(&self, request: &UserQuestionRequest) -> String;
}

/// User decision on a submitted plan (approve, or reject with optional feedback).
#[derive(Debug, Clone)]
pub struct PlanDecision {
    pub approved: bool,
    pub feedback: String,
}

#[async_trait]
pub trait PlanApprovalGate: Send + Sync {
    async fn review(&self, plan: &Value, run_id: Option<&str>) -> PlanDecision;
}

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
    context_mode: bool,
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
struct ReadArgs {
    path: String,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    force: bool,
}
#[derive(Deserialize)]
struct PathArg {
    path: String,
}
#[derive(Deserialize)]
struct ReadFileItem {
    path: String,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct ReadFilesArgs {
    paths: Vec<ReadFileItem>,
}
#[derive(Deserialize)]
struct ReadRangeItem {
    path: String,
    start_line: usize,
    end_line: usize,
}
#[derive(Deserialize)]
struct ReadRangesArgs {
    ranges: Vec<ReadRangeItem>,
}
#[derive(Deserialize)]
struct QueryJsonArgs {
    path: String,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    pointer: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct OutlineArgs {
    path: String,
    #[serde(default)]
    max_symbols: Option<usize>,
}
#[derive(Deserialize)]
struct ReadSymbolsArgs {
    path: String,
    symbols: Vec<String>,
}
#[derive(Deserialize)]
struct ReadReferenceArgs {
    id: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct ListArgs {
    #[serde(default)]
    path: Option<String>,
}
#[derive(Deserialize)]
struct SearchArgs {
    query: String,
    #[serde(default)]
    path: Option<String>,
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
            context_mode: false,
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

    /// Enables Context Mode: ctx_* tools, large-read rejection and large-output indexing.
    pub fn with_context_mode(mut self, enabled: bool) -> Self {
        self.context_mode = enabled;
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
        if name.starts_with("ctx_") && !self.context_mode {
            return ToolFailure::new(
                "CONTEXT_MODE_DISABLED",
                "Context Mode is disabled for this run; enable it first",
            )
            .into_result();
        }
        let outcome = match name {
            "read_file" => self.read_file(args, session_id),
            "inspect_file" => self.inspect_file(args),
            "read_files" => self.read_files(args, session_id),
            "read_ranges" => self.read_ranges(args),
            "query_json" => self.query_json(args),
            "get_file_outline" => self.get_file_outline(args),
            "read_symbols" => self.read_symbols(args),
            "get_public_api" => self.get_public_api(args),
            "read_reference" => self.read_reference(args, session_id),
            "codegraph_context" => self.codegraph_context(args),
            "codegraph_impact" => self.codegraph_impact(args),
            "engineering_context" => self.engineering_context(args),
            "list_files" => self.list_files(args),
            "search_code" => self.search_code(args),
            "write_file" => self.write_file(args, session_id).await,
            "edit_file" => self.edit_file(args, session_id).await,
            "replace_symbol_body" => self.replace_symbol_body(args, session_id).await,
            "run_command" => self.run_command(args, session_id).await,
            "ctx_execute" => self.ctx_execute(args, session_id).await,
            "ctx_batch" => self.ctx_batch(args, session_id).await,
            "ctx_index" => self.ctx_index(args),
            "ctx_search" => self.ctx_search(args),
            "ctx_stats" => self.ctx_stats(),
            "ctx_purge" => self.ctx_purge(args).await,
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

/// Routes `tool.execute` calls to per-session gateways so several sessions can share
/// one Pi Runtime while each has its own policy/scope/run binding.
pub struct SessionToolRouter {
    gateways: Mutex<HashMap<String, Arc<ToolGateway>>>,
}

impl Default for SessionToolRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionToolRouter {
    pub fn new() -> Self {
        Self {
            gateways: Mutex::new(HashMap::new()),
        }
    }

    /// Register a session gateway without replacing an existing owner. A
    /// duplicate registration means another run still owns that session.
    pub fn register(&self, session_id: &str, gateway: Arc<ToolGateway>) -> Result<(), String> {
        let mut gateways = self.gateways.lock().unwrap();
        if gateways.contains_key(session_id) {
            return Err(format!(
                "session {session_id} already has a registered tool gateway"
            ));
        }
        gateways.insert(session_id.to_string(), gateway);
        Ok(())
    }

    /// Atomically replace the gateway bound to an idle reusable Pi session (e.g. across
    /// warm verification retries or isolated workspace slots).
    pub fn rebind(&self, session_id: &str, gateway: Arc<ToolGateway>) {
        self.gateways
            .lock()
            .unwrap()
            .insert(session_id.to_string(), gateway);
    }

    pub fn unregister(&self, session_id: &str) {
        self.gateways.lock().unwrap().remove(session_id);
    }

    /// Remove only if the registered gateway is still this exact instance.
    /// Stale cleanup from an older run must not remove a new owner's route.
    pub fn unregister_if(&self, session_id: &str, gateway: &Arc<ToolGateway>) -> bool {
        let mut gateways = self.gateways.lock().unwrap();
        let owned = gateways
            .get(session_id)
            .map(|current| Arc::ptr_eq(current, gateway))
            .unwrap_or(false);
        if owned {
            gateways.remove(session_id);
        }
        owned
    }
}

#[async_trait]
impl ToolHandler for SessionToolRouter {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        let gateway = self
            .gateways
            .lock()
            .unwrap()
            .get(&params.session_id)
            .cloned();
        match gateway {
            Some(gateway) => gateway.execute(params).await,
            None => ToolExecuteResult::failure(
                "SESSION_NOT_FOUND",
                format!(
                    "no tool gateway registered for session {}",
                    params.session_id
                ),
            ),
        }
    }
}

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
