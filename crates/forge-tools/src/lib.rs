use async_trait::async_trait;
use forge_domain::{now_millis, RunId};
use forge_environment::{
    shared_cache_violation, validate_command, ProcessError, ProcessSpec, ProcessSupervisor, ProjectConfig,
    ReferenceRegistry, ResourceCoordinator,
};
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult};
use forge_runtime::ToolHandler;
use forge_store::{Storage, ToolCallRecord};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
];

const MAX_READ_BYTES: u64 = 1_000_000;
const DEFAULT_READ_LINES: usize = 500;
const MAX_READ_CHARS: usize = 16_000;
const MAX_LIST_ENTRIES: usize = 500;
const MAX_SEARCH_MATCHES: usize = 100;
const MAX_SCAN_FILES: usize = 5000;
const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", ".forge", ".build", ".swiftpm", "DerivedData",
    "__pycache__", ".venv", "venv", ".pytest_cache", ".mypy_cache", ".gradle", ".dart_tool",
    ".next", ".nuxt", "Pods", ".cache", ".nsh", ".codegraph",
];
const SKIP_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "ico", "tiff", "tif", "heic",
    "mp3", "wav", "ogg", "flac", "mp4", "mov", "avi", "mkv", "webm",
    "pdf", "zip", "tar", "gz", "bz2", "xz", "7z", "rar", "jar",
    "bin", "dat", "class", "o", "a", "dylib", "so", "dll", "exe",
    "ttf", "otf", "woff", "woff2", "eot", "sqlite", "db",
];

fn is_skipped_file(name: &str) -> bool {
    if name == ".DS_Store" || name.starts_with("._") {
        return true;
    }
    name.rsplit_once('.')
        .map(|(_, ext)| SKIP_EXTENSIONS.iter().any(|skip| ext.eq_ignore_ascii_case(skip)))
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
        ".write(", "write_text(", "write_bytes(", "writefile(", "writefilesync(",
        "write_file(", "fs.write", "os.remove(", "os.unlink(", "os.rename(", "os.replace(",
        "shutil.", "fileutils.",
    ];
    if WRITE_MARKERS.iter().any(|marker| code.contains(marker)) {
        return true;
    }
    let opens_file = code.contains("open(") || code.contains(".open(");
    let write_mode = ["'w'", "\"w\"", "'wb'", "\"wb\"", "'a'", "\"a\"", "'x'", "\"x\""]
        .iter()
        .any(|mode| code.contains(mode));
    opens_file && write_mode
}

/// Deterministic guard for the observed bypass: scoped team workers editing source
/// through inline shell/interpreter commands instead of edit_file/write_file.
/// Script-file invocations (build/test scripts) stay allowed.
fn shell_edit_reason(program: &str, args: &[String]) -> Option<&'static str> {
    let exe = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    let exe = exe.trim_end_matches(".exe").trim_end_matches(".cmd");
    let inline = args.iter().any(|a| {
        matches!(a.as_str(), "-c" | "-e" | "--eval" | "-p" | "--print")
            || a.starts_with("-c")
            || a.starts_with("-e")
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
    if matches!(exe, "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "cmd" | "powershell" | "pwsh") {
        if has_output_redirect(&code) || looks_like_file_write(&code) {
            return Some("shell file writing");
        }
        return None;
    }
    if exe.starts_with("python") || matches!(exe, "node" | "nodejs" | "ruby" | "perl" | "php") {
        if looks_like_file_write(&code) {
            return Some("interpreter file writing");
        }
    } else if matches!(exe, "awk" | "gawk" | "nawk") && code.contains("print") && has_output_redirect(&code) {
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
}

#[async_trait]
pub trait ApprovalGate: Send + Sync {
    async fn approve(&self, request: &ApprovalRequest) -> bool;
}

#[derive(Clone)]
pub enum WritePolicy {
    Allow,
    Deny,
    Ask(Arc<dyn ApprovalGate>),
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
    read_ledger: Mutex<HashMap<String, String>>,
    probes: Mutex<forge_intelligence::ProbeManager>,
    codegraph: Arc<dyn forge_codegraph::CodeGraphProvider>,
}

struct ToolFailure {
    code: &'static str,
    message: String,
}

impl ToolFailure {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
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
    pub fn new(root: impl AsRef<Path>, policy: WritePolicy) -> Result<Self, forge_domain::ForgeError> {
        let root = root.as_ref().canonicalize()?;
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
            read_ledger: Mutex::new(HashMap::new()),
            probes: Mutex::new(forge_intelligence::ProbeManager::default()),
            codegraph: Arc::new(forge_codegraph::LocalCodeGraphProvider::new()),
        })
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

    pub fn root(&self) -> &Path {
        &self.root
    }

    async fn execute_inner(&self, name: &str, args: Value, session_id: &str) -> ToolExecuteResult {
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
            "get_project_info" => Ok(self.project_info()),
            "submit_plan" => Ok(self.submit_plan(args)),
            "submit_result" => Ok(self.submit_result(args)),
            other => Err(ToolFailure::new("UNKNOWN_TOOL", format!("unknown tool: {other}"))),
        };
        match outcome {
            Ok(result) => result,
            Err(failure) => failure.into_result(),
        }
    }

    fn read_file(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: ReadArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_file: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new("TOO_LARGE", format!("file exceeds {MAX_READ_BYTES} bytes")));
        }
        let text = read_text(&resolved)?;
        let rel = self.relative(&resolved);
        let full_hash = hash_text(&text);
        let slice = slice_text(&text, args.offset, args.limit, DEFAULT_READ_LINES, MAX_READ_CHARS);
        let mut metadata = slice_metadata(&rel, meta.len(), &full_hash, &slice, args.offset, args.limit, MAX_READ_CHARS);
        let dedup_key = read_key(session_id, "read_file", &rel, args.offset, args.limit);
        if !args.force && self.read_seen(&dedup_key, &full_hash) {
            metadata["deduplicated"] = json!(true);
            let notice = format!(
                "[unchanged read] {rel} lines {}-{} were already read in this session with identical content (sha256: {full_hash}). Reuse the earlier content and this sha256 as expected_hash for edits; pass force=true to read the text again.",
                slice.start_line, slice.end_line
            );
            return Ok(ToolExecuteResult::text(notice, metadata));
        }
        self.remember_read(dedup_key, &full_hash);
        Ok(ToolExecuteResult::text(slice.body, metadata))
    }

    fn read_seen(&self, key: &str, hash: &str) -> bool {
        self.read_ledger
            .lock()
            .ok()
            .and_then(|map| map.get(key).map(|h| h == hash))
            .unwrap_or(false)
    }

    fn remember_read(&self, key: String, hash: &str) {
        if let Ok(mut map) = self.read_ledger.lock() {
            if map.len() > 4096 {
                map.clear();
            }
            map.insert(key, hash.to_string());
        }
    }

    fn inspect_file(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_INSPECT_BYTES: u64 = 10_000_000;
        let args: PathArg = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("inspect_file: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.is_dir() {
            return Err(ToolFailure::new("INVALID_ARGS", "inspect_file expects a file, not a directory"));
        }
        if meta.len() > MAX_INSPECT_BYTES {
            return Err(ToolFailure::new("TOO_LARGE", format!("file exceeds {MAX_INSPECT_BYTES} bytes")));
        }
        let bytes = std::fs::read(&resolved).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        let rel = self.relative(&resolved);
        let digest = blake3::hash(&bytes).to_hex().to_string();
        let binary = bytes.contains(&0);
        let mut metadata = json!({"path": rel, "bytes": meta.len(), "sha256": digest, "hashAlgorithm": "blake3", "binary": binary});
        if binary {
            return Ok(ToolExecuteResult::text(
                format!("binary file: {rel} ({} bytes, sha256 {digest})", meta.len()),
                metadata,
            ));
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let language = file_language(&rel);
        let max_line_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let minified = max_line_chars > 2000 && lines.len() <= 5;
        let mut symbols: Vec<Value> = forge_project::extract_symbols("", &rel, language, &text)
            .into_iter()
            .take(30)
            .map(|s| json!({"name": s.name, "kind": s.kind, "line": s.line}))
            .collect();
        if symbols.is_empty() && language == Some("json") {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                if let Some(obj) = value.as_object() {
                    symbols = obj.keys().take(20).map(|k| json!({"name": k, "kind": "key", "line": 1})).collect();
                } else if let Some(arr) = value.as_array() {
                    symbols = vec![json!({"name": format!("[{} items]", arr.len()), "kind": "array", "line": 1})];
                }
            }
        }
        let ext = std::path::Path::new(&rel).extension().and_then(|e| e.to_str()).unwrap_or("");
        let suggestion = if minified && matches!(ext, "json" | "jsonl" | "geojson") {
            "query_json"
        } else if matches!(language, Some("rust" | "typescript" | "javascript" | "swift" | "python" | "go" | "kotlin" | "java")) {
            "get_file_outline / read_symbols / get_public_api"
        } else {
            "read_file"
        };
        let inspection = json!({
            "path": rel,
            "bytes": meta.len(),
            "lines": lines.len(),
            "chars": text.chars().count(),
            "language": language,
            "minified": minified,
            "maxLineChars": max_line_chars,
            "sha256": digest,
            "symbols": symbols,
            "suggestedTool": suggestion,
        });
        metadata["language"] = json!(language);
        metadata["minified"] = json!(minified);
        metadata["lines"] = json!(lines.len());
        Ok(ToolExecuteResult::text(inspect_json(&inspection), metadata))
    }

    fn read_files(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_FILES: usize = 10;
        const PER_FILE_MAX_LINES: usize = 200;
        const PER_FILE_MAX_CHARS: usize = 8000;
        const TOTAL_MAX_CHARS: usize = 32_000;
        let args: ReadFilesArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_files: {e}")))?;
        if args.paths.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "read_files requires at least one path"));
        }
        if args.paths.len() > MAX_FILES {
            return Err(ToolFailure::new("INVALID_ARGS", format!("read_files accepts at most {MAX_FILES} paths")));
        }
        let mut sections = Vec::new();
        let mut files_meta = Vec::new();
        let mut used_chars = 0usize;
        let mut body_truncated = false;
        for item in &args.paths {
            let outcome: Result<(String, Value), ToolFailure> = (|| {
                let resolved = self.resolve_existing(&item.path)?;
                let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
                if meta.len() > MAX_READ_BYTES {
                    return Err(ToolFailure::new("TOO_LARGE", format!("{} exceeds {MAX_READ_BYTES} bytes", item.path)));
                }
                let text = read_text(&resolved)?;
                let rel = self.relative(&resolved);
                let hash = hash_text(&text);
                let slice = slice_text(&text, item.offset, item.limit, PER_FILE_MAX_LINES, PER_FILE_MAX_CHARS);
                let mut m = slice_metadata(&rel, meta.len(), &hash, &slice, item.offset, item.limit, PER_FILE_MAX_CHARS);
                let key = read_key(session_id, "read_files", &rel, item.offset, item.limit);
                let body = if self.read_seen(&key, &hash) {
                    m["deduplicated"] = json!(true);
                    format!("[unchanged read] already read lines {}-{} with sha256 {hash}; pass read_file force=true for the text", slice.start_line, slice.end_line)
                } else {
                    self.remember_read(key, &hash);
                    slice.body
                };
                Ok((body, m))
            })();
            match outcome {
                Ok((body, m)) => {
                    let remaining = TOTAL_MAX_CHARS.saturating_sub(used_chars);
                    let section_body: String = if body.chars().count() > remaining {
                        body_truncated = true;
                        body.chars().take(remaining).collect()
                    } else {
                        body
                    };
                    used_chars += section_body.chars().count();
                    sections.push(format!("=== {} ===\n{}", m["path"].as_str().unwrap_or(&item.path), section_body));
                    files_meta.push(m);
                    if body_truncated {
                        break;
                    }
                }
                Err(failure) => {
                    files_meta.push(json!({"path": item.path, "error": failure.message}));
                }
            }
        }
        Ok(ToolExecuteResult::text(
            sections.join("\n\n"),
            json!({"files": files_meta, "count": files_meta.len(), "truncated": body_truncated}),
        ))
    }

    fn read_ranges(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_RANGES: usize = 20;
        const PER_RANGE_CHARS: usize = 12_000;
        const TOTAL_MAX_CHARS: usize = 32_000;
        let args: ReadRangesArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_ranges: {e}")))?;
        if args.ranges.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "read_ranges requires at least one range"));
        }
        if args.ranges.len() > MAX_RANGES {
            return Err(ToolFailure::new("INVALID_ARGS", format!("read_ranges accepts at most {MAX_RANGES} ranges")));
        }
        let mut sections = Vec::new();
        let mut ranges_meta = Vec::new();
        let mut used_chars = 0usize;
        let mut body_truncated = false;
        for item in &args.ranges {
            if item.start_line == 0 || item.end_line < item.start_line {
                ranges_meta.push(json!({"path": item.path, "error": "invalid line range (start_line must be >= 1 and <= end_line)"}));
                continue;
            }
            let result: Result<(String, Value), ToolFailure> = (|| {
                let resolved = self.resolve_existing(&item.path)?;
                let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
                if meta.len() > MAX_READ_BYTES {
                    return Err(ToolFailure::new("TOO_LARGE", format!("{} exceeds {MAX_READ_BYTES} bytes", item.path)));
                }
                let text = read_text(&resolved)?;
                let rel = self.relative(&resolved);
                let hash = hash_text(&text);
                let lines: Vec<&str> = text.lines().collect();
                let start = item.start_line;
                let end = item.end_line.min(lines.len());
                let limit = end.saturating_sub(start) + 1;
                let slice = slice_text(&text, Some(start), Some(limit), usize::MAX, PER_RANGE_CHARS);
                let mut numbered = String::new();
                for (offset, line) in slice.body.lines().enumerate() {
                    if !numbered.is_empty() {
                        numbered.push('\n');
                    }
                    numbered.push_str(&format!("{}: {}", slice.start_line + offset, line));
                }
                let metadata = json!({
                    "path": rel,
                    "bytes": meta.len(),
                    "sha256": hash,
                    "totalLines": lines.len(),
                    "startLine": slice.start_line,
                    "endLine": slice.end_line,
                    "truncated": slice.truncated,
                    "charCapped": slice.capped,
                });
                Ok((numbered, metadata))
            })();
            match result {
                Ok((body, m)) => {
                    let remaining = TOTAL_MAX_CHARS.saturating_sub(used_chars);
                    let section_body: String = if body.chars().count() > remaining {
                        body_truncated = true;
                        body.chars().take(remaining).collect()
                    } else {
                        body
                    };
                    used_chars += section_body.chars().count();
                    sections.push(format!(
                        "=== {}:{}-{} ===\n{}",
                        m["path"].as_str().unwrap_or(&item.path),
                        m["startLine"],
                        m["endLine"],
                        section_body
                    ));
                    ranges_meta.push(m);
                    if body_truncated {
                        break;
                    }
                }
                Err(failure) => ranges_meta.push(json!({"path": item.path, "error": failure.message})),
            }
        }
        Ok(ToolExecuteResult::text(
            sections.join("\n\n"),
            json!({"ranges": ranges_meta, "count": ranges_meta.len(), "truncated": body_truncated}),
        ))
    }

    fn query_json(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: QueryJsonArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("query_json: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > 20_000_000 {
            return Err(ToolFailure::new("TOO_LARGE", "query_json supports files up to 20MB"));
        }
        let text = read_text(&resolved)?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| ToolFailure::new("INVALID_JSON", format!("{} is not valid JSON: {e}", args.path)))?;
        let rel = self.relative(&resolved);
        let limit = args.limit.unwrap_or(20).clamp(1, 100);
        if let Some(pointer) = args.pointer.as_deref() {
            let Some(found) = value.pointer(pointer) else {
                return Err(ToolFailure::new("NOT_FOUND", format!("JSON pointer {pointer} not found in {rel}")));
            };
            let payload = json!({
                "path": rel,
                "pointer": pointer,
                "type": json_kind(found),
                "preview": json_preview(found, 1200),
                "value": if matches!(found, Value::Object(_) | Value::Array(_)) { Value::Null } else { found.clone() },
            });
            return Ok(ToolExecuteResult::text(
                inspect_json(&payload),
                json!({"path": rel, "bytes": meta.len(), "pointer": pointer, "rootType": json_kind(&value)}),
            ));
        }
        let mut summary = json!({
            "path": rel,
            "bytes": meta.len(),
            "rootType": json_kind(&value),
        });
        match &value {
            Value::Object(map) => {
                summary["keyCount"] = json!(map.len());
                let keys: Vec<Value> = map
                    .iter()
                    .take(30)
                    .map(|(k, v)| json!({"key": k, "type": json_kind(v), "length": json_len(v), "preview": json_preview(v, 120)}))
                    .collect();
                summary["keys"] = json!(keys);
                if map.len() > 30 {
                    summary["keysTruncated"] = json!(true);
                }
            }
            Value::Array(items) => {
                summary["length"] = json!(items.len());
                summary["firstItems"] = json!(items.iter().take(5).map(|v| json_preview(v, 160)).collect::<Vec<_>>());
            }
            other => summary["value"] = json!(json_preview(other, 400)),
        }
        let mut matches = Vec::new();
        let mut truncated = false;
        if let Some(query) = args.query.as_deref().filter(|q| !q.trim().is_empty()) {
            collect_json_matches(&value, "", &query.to_lowercase(), &mut matches, limit, &mut truncated);
            summary["query"] = json!(query);
            summary["matches"] = json!(matches);
            summary["matchCount"] = json!(matches.len());
            summary["truncated"] = json!(truncated);
        }
        Ok(ToolExecuteResult::text(
            inspect_json(&summary),
            json!({
                "path": rel,
                "bytes": meta.len(),
                "rootType": json_kind(&value),
                "matchCount": matches.len(),
                "truncated": truncated,
            }),
        ))
    }

    fn get_file_outline(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: OutlineArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("get_file_outline: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new("TOO_LARGE", format!("file exceeds {MAX_READ_BYTES} bytes")));
        }
        let text = read_text(&resolved)?;
        let rel = self.relative(&resolved);
        let language = file_language(&rel);
        let symbols = forge_project::extract_symbols("", &rel, language, &text);
        let total = symbols.len();
        let max_symbols = args.max_symbols.unwrap_or(100).clamp(1, 500);
        let body = symbols
            .iter()
            .take(max_symbols)
            .map(|s| format!("{}\t{}\t{}", s.line, s.kind, s.name))
            .collect::<Vec<_>>()
            .join("\n");
        let body = if body.is_empty() { "(no top-level symbols detected)".to_string() } else { body };
        Ok(ToolExecuteResult::text(
            body,
            json!({
                "path": rel,
                "sha256": hash_text(&text),
                "totalLines": text.lines().count(),
                "language": language,
                "count": total,
                "shown": total.min(max_symbols),
                "truncated": total > max_symbols,
            }),
        ))
    }

    fn read_symbols(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_LINES_PER_SYMBOL: usize = 400;
        const MAX_CHARS_PER_SYMBOL: usize = 12_000;
        let args: ReadSymbolsArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_symbols: {e}")))?;
        if args.symbols.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "read_symbols requires at least one symbol name"));
        }
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new("TOO_LARGE", format!("file exceeds {MAX_READ_BYTES} bytes")));
        }
        let text = read_text(&resolved)?;
        let rel = self.relative(&resolved);
        let language = file_language(&rel);
        let symbols = forge_project::extract_symbols("", &rel, language, &text);
        let lines: Vec<&str> = text.lines().collect();
        let mut sections = Vec::new();
        let mut found_meta = Vec::new();
        let mut missing = Vec::new();
        for wanted in &args.symbols {
            let Some(symbol) = symbols.iter().find(|s| &s.name == wanted) else {
                missing.push(wanted.clone());
                continue;
            };
            let start = symbol.line.max(1) as usize;
            let end = symbol_end_line(&text, start, language).min(lines.len().max(start));
            let mut rendered = String::new();
            let mut chars = 0usize;
            let mut actual_end = start;
            let mut truncated = false;
            for (idx, line) in lines.iter().enumerate().skip(start - 1).take(end.saturating_sub(start) + 1) {
                if idx + 1 - start >= MAX_LINES_PER_SYMBOL {
                    truncated = true;
                    break;
                }
                let piece = format!("{}\t{}\n", idx + 1, line);
                if chars + piece.chars().count() > MAX_CHARS_PER_SYMBOL {
                    truncated = true;
                    break;
                }
                chars += piece.chars().count();
                rendered.push_str(&piece);
                actual_end = idx + 1;
            }
            sections.push(format!("=== {} ({}, lines {}-{}) ===\n{}", symbol.name, symbol.kind, start, actual_end, rendered.trim_end()));
            found_meta.push(json!({"name": symbol.name, "kind": symbol.kind, "startLine": start, "endLine": actual_end, "truncated": truncated}));
        }
        if found_meta.is_empty() {
            let known: Vec<&str> = symbols.iter().take(30).map(|s| s.name.as_str()).collect();
            return Err(ToolFailure::new(
                "NOT_FOUND",
                format!(
                    "no requested symbol found in {rel} ({}); known symbols: {}",
                    args.symbols.join(", "),
                    if known.is_empty() { "(none)".to_string() } else { known.join(", ") }
                ),
            ));
        }
        Ok(ToolExecuteResult::text(
            sections.join("\n\n"),
            json!({
                "path": rel,
                "sha256": hash_text(&text),
                "totalLines": lines.len(),
                "symbols": found_meta,
                "missing": missing,
            }),
        ))
    }

    fn get_public_api(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: PathArg = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("get_public_api: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let mut files = Vec::new();
        if resolved.is_dir() {
            collect_files(&self.root, &resolved, &mut files);
            files.retain(|f| file_language(f).is_some());
        } else {
            files.push(self.relative(&resolved));
        }
        files.sort();
        let total_files = files.len();
        files.truncate(50);
        let mut out = Vec::new();
        let mut declarations = 0usize;
        let mut truncated = false;
        let mut used_chars = 0usize;
        'files: for rel in &files {
            let full = self.root.join(rel);
            let Ok(text) = std::fs::read_to_string(&full) else { continue };
            let language = file_language(rel);
            let mut file_lines = Vec::new();
            for (idx, raw) in text.lines().enumerate() {
                let trimmed = raw.trim();
                if is_public_declaration(trimmed, language, raw) {
                    let line: String = trimmed.chars().take(200).collect();
                    let rendered = format!("{}:{}: {}", rel, idx + 1, line);
                    if used_chars + rendered.chars().count() + 1 > 16_000 || declarations >= 250 {
                        truncated = true;
                        if !file_lines.is_empty() {
                            out.push(format!("== {rel} ==\n{}", file_lines.join("\n")));
                        }
                        break 'files;
                    }
                    used_chars += rendered.chars().count() + 1;
                    declarations += 1;
                    file_lines.push(rendered);
                }
            }
            if !file_lines.is_empty() {
                out.push(format!("== {rel} ==\n{}", file_lines.join("\n")));
            }
        }
        let body = if out.is_empty() { "(no public declarations found)".to_string() } else { out.join("\n\n") };
        Ok(ToolExecuteResult::text(
            body,
            json!({
                "path": self.relative(&resolved),
                "filesScanned": total_files.min(files.len()),
                "filesTotal": total_files,
                "declarations": declarations,
                "truncated": truncated || total_files > files.len(),
            }),
        ))
    }

    fn codegraph_context(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CodegraphContextArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("codegraph_context: {e}")))?;
        if args.symbol.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "codegraph_context: symbol is required"));
        }
        let request = forge_codegraph::GraphContextRequest {
            symbol: args.symbol.clone(),
            include: args.include.unwrap_or_default(),
            depth: args.depth.unwrap_or(2).clamp(1, 4),
            max_tokens: args.max_tokens,
        };
        let context = self
            .codegraph
            .context(&self.root, &request)
            .map_err(|e| graph_failure("codegraph_context", e))?;
        let text = serde_json::to_string_pretty(&context)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "provider": self.codegraph.descriptor().id,
                "symbol": context.symbol.name,
                "kind": context.symbol.kind,
                "path": context.symbol.path,
                "line": context.symbol.line,
                "consumers": context.consumers.len(),
                "dependencies": context.dependencies.len(),
                "tests": context.tests.len(),
                "truncated": context.truncated,
            }),
        ))
    }

    fn codegraph_impact(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CodegraphImpactArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("codegraph_impact: {e}")))?;
        if args.symbol.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "codegraph_impact: symbol is required"));
        }
        let report = self
            .codegraph
            .impact(&self.root, &args.symbol, args.depth.unwrap_or(2))
            .map_err(|e| graph_failure("codegraph_impact", e))?;
        let text = serde_json::to_string_pretty(&report)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "provider": self.codegraph.descriptor().id,
                "symbol": report.symbol.name,
                "affectedFiles": report.affected_files.len(),
                "tests": report.tests.len(),
                "truncated": report.truncated,
            }),
        ))
    }

    fn engineering_context(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: EngineeringContextArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("engineering_context: {e}")))?;
        let service = forge_codegraph::EngineeringGraphService::new(self.codegraph.clone());
        let request = forge_codegraph::ExploreRequest {
            symbols: args.symbols,
            files: args.files,
            include: args.include,
            depth: args.depth.unwrap_or(2).clamp(1, 4),
            max_tokens: args.max_tokens,
        };
        let result = service
            .explore(&self.root, &request)
            .map_err(|e| graph_failure("engineering_context", e))?;
        let mut value = serde_json::to_value(&result)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        if let Some(objective) = args.objective.filter(|s| !s.trim().is_empty()) {
            if let Some(map) = value.as_object_mut() {
                map.insert("objective".into(), json!(objective));
            }
        }
        let text = serde_json::to_string_pretty(&value)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "provider": self.codegraph.descriptor().id,
                "contexts": result.results.len(),
                "symbolsNotFound": result.symbols_not_found.len(),
                "truncated": result.truncated,
                "freshness": result.metadata.freshness,
            }),
        ))
    }

    fn read_reference(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: ReadReferenceArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_reference: {e}")))?;
        let Some(references) = &self.references else {
            return Err(ToolFailure::new("NOT_FOUND", "no read-only references are configured (add [[references]] to .agent/project.toml)"));
        };
        let resolved = references
            .resolve(&args.id, args.path.as_deref())
            .map_err(|e| ToolFailure::new("NOT_FOUND", e))?;
        let label = args.path.clone().unwrap_or_else(|| args.id.clone());
        if resolved.is_dir() {
            let entries = list_dir_relative(&resolved, 500);
            let body = format!("reference {} ({})\n{}", args.id, resolved.display(), entries.join("\n"));
            return Ok(ToolExecuteResult::text(
                body,
                json!({"reference": args.id, "path": label, "directory": true, "count": entries.len(), "truncated": entries.len() >= 500}),
            ));
        }
        let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new("TOO_LARGE", format!("reference file exceeds {MAX_READ_BYTES} bytes; read a smaller path")));
        }
        let text = read_text(&resolved)?;
        let hash = hash_text(&text);
        let slice = slice_text(&text, args.offset, args.limit, DEFAULT_READ_LINES, MAX_READ_CHARS);
        let mut metadata = slice_metadata(&label, meta.len(), &hash, &slice, args.offset, args.limit, MAX_READ_CHARS);
        metadata["reference"] = json!(args.id);
        metadata["readOnly"] = json!(true);
        let key = format!(
            "{session_id}|read_reference|{}|{}|{:?}|{:?}",
            args.id, label, args.offset, args.limit
        );
        if self.read_seen(&key, &hash) {
            metadata["deduplicated"] = json!(true);
            return Ok(ToolExecuteResult::text(
                format!("[unchanged read] reference {}/{} lines {}-{} already read (sha256: {hash})", args.id, label, slice.start_line, slice.end_line),
                metadata,
            ));
        }
        self.remember_read(key, &hash);
        Ok(ToolExecuteResult::text(slice.body, metadata))
    }

    fn list_files(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: ListArgs = serde_json::from_value(args).unwrap_or(ListArgs { path: None });
        let base = match args.path.as_deref() {
            Some(p) if !p.is_empty() => self.resolve_existing(p)?,
            _ => self.root.clone(),
        };
        let mut files = Vec::new();
        collect_files(&self.root, &base, &mut files);
        files.sort();
        let total = files.len();
        files.truncate(MAX_LIST_ENTRIES);
        let body = files.join("\n");
        Ok(ToolExecuteResult::text(
            body,
            json!({"count": total, "shown": files.len(), "truncated": total > MAX_LIST_ENTRIES}),
        ))
    }

    fn search_code(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: SearchArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("search_code: {e}")))?;
        if args.query.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "search_code requires a non-empty query"));
        }
        let base = match args.path.as_deref() {
            Some(p) if !p.is_empty() => self.resolve_existing(p)?,
            _ => self.root.clone(),
        };
        let mut files = Vec::new();
        collect_files(&self.root, &base, &mut files);
        files.sort();
        let terms = search_terms(&args.query);
        let mut matches = Vec::new();
        'outer: for file in files {
            let full = self.root.join(&file);
            let Ok(meta) = std::fs::metadata(&full) else { continue };
            if meta.len() > MAX_READ_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&full) else { continue };
            for (idx, line) in text.lines().enumerate() {
                if terms.iter().any(|term| line.contains(term.as_str())) {
                    let snippet: String = line.chars().take(200).collect();
                    matches.push(format!("{}:{}: {}", file, idx + 1, snippet));
                    if matches.len() >= MAX_SEARCH_MATCHES {
                        break 'outer;
                    }
                }
            }
        }
        let body = if matches.is_empty() {
            format!("No matches for {:?}", args.query)
        } else {
            matches.join("\n")
        };
        Ok(ToolExecuteResult::text(
            body,
            json!({"count": matches.len(), "truncated": matches.len() >= MAX_SEARCH_MATCHES}),
        ))
    }

    async fn approve_write(&self, tool: &str, path: &str, summary: &str) -> Result<(), ToolFailure> {
        match &self.policy {
            WritePolicy::Allow => Ok(()),
            WritePolicy::Deny => Err(ToolFailure::new(
                "PERMISSION_DENIED",
                format!("{tool} is disabled by the current policy (read-only mode)"),
            )),
            WritePolicy::Ask(gate) => {
                let request = ApprovalRequest {
                    tool: tool.to_string(),
                    path: Some(path.to_string()),
                    summary: summary.to_string(),
                    run_id: self.run_id.as_ref().map(|r| r.to_string()),
                };
                if gate.approve(&request).await {
                    Ok(())
                } else {
                    Err(ToolFailure::new("APPROVAL_DENIED", format!("user rejected {tool} on {path}")))
                }
            }
        }
    }

    async fn write_file(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: WriteArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("write_file: {e}")))?;
        let resolved = self.resolve_for_write(&args.path)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        let current = if resolved.exists() {
            let text = read_text(&resolved)?;
            let current_hash = hash_text(&text);
            match args.expected_hash.as_deref() {
                Some(expected) if expected == current_hash => {}
                Some(_) => {
                    return Err(ToolFailure::new(
                        "EDIT_CONFLICT",
                        format!("{rel} changed since it was read (hash mismatch); re-read the file and use its sha256 metadata value (BLAKE3) as expected_hash"),
                    ))
                }
                None => {
                    return Err(ToolFailure::new(
                        "EDIT_CONFLICT",
                        format!("{rel} already exists; write_file requires expected_hash from read_file"),
                    ))
                }
            }
            Some(text)
        } else {
            None
        };
        self.approve_write("write_file", &rel, &format!("write {} ({} bytes)", rel, args.content.len())).await?;
        if let Some(parent) = resolved.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        }
        let after_hash = hash_text(&args.content);
        let intent = self.begin_edit_intent("write_file", &rel, current.as_deref(), &after_hash, session_id);
        std::fs::write(&resolved, &args.content).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        self.finish_edit(intent, &rel, &after_hash);
        if let Ok(mut probes) = self.probes.lock() {
            probes.note_edit();
        }
        let diff = unified_diff(&rel, current.as_deref().unwrap_or(""), &args.content);
        Ok(ToolExecuteResult::text(
            format!("wrote {rel} ({} bytes)", args.content.len()),
            json!({"path": rel, "bytes": args.content.len(), "sha256": hash_text(&args.content), "diff": diff}),
        ))
    }

    async fn edit_file(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: EditArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("edit_file: {e}")))?;
        if args.edits.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "edit_file requires at least one edit"));
        }
        let resolved = self.resolve_existing(&args.path)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        let original = read_text(&resolved)?;
        if hash_text(&original) != args.expected_hash {
            return Err(ToolFailure::new(
                "EDIT_CONFLICT",
                format!("{rel} changed since it was read (hash mismatch); re-read the file and use its sha256 metadata value (BLAKE3) as expected_hash"),
            ));
        }
        let mut updated = original.clone();
        for (index, edit) in args.edits.iter().enumerate() {
            if edit.old_text.is_empty() {
                return Err(ToolFailure::new("INVALID_ARGS", format!("edit {index} has empty old_text")));
            }
            let Some(pos) = updated.find(&edit.old_text) else {
                return Err(ToolFailure::new(
                    "EDIT_NOT_FOUND",
                    format!("edit {index} did not match any text in {rel}; no edits were applied"),
                ));
            };
            updated.replace_range(pos..pos + edit.old_text.len(), &edit.new_text);
        }
        self.approve_write("edit_file", &rel, &format!("edit {rel} ({} edits)", args.edits.len())).await?;
        let after_hash = hash_text(&updated);
        let intent = self.begin_edit_intent("edit_file", &rel, Some(&original), &after_hash, session_id);
        std::fs::write(&resolved, &updated).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        self.finish_edit(intent, &rel, &after_hash);
        if let Ok(mut probes) = self.probes.lock() {
            probes.note_edit();
        }
        let diff = unified_diff(&rel, &original, &updated);
        Ok(ToolExecuteResult::text(
            format!("edited {rel} ({} edits)", args.edits.len()),
            json!({"path": rel, "bytes": updated.len(), "sha256": hash_text(&updated), "diff": diff}),
        ))
    }

    async fn replace_symbol_body(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: ReplaceSymbolBodyArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("replace_symbol_body: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        let original = read_text(&resolved)?;
        if hash_text(&original) != args.expected_hash {
            return Err(ToolFailure::new(
                "EDIT_CONFLICT",
                format!("{rel} changed since it was read (hash mismatch); re-read the file and use its sha256 metadata value (BLAKE3) as expected_hash"),
            ));
        }
        let (updated, symbol) = forge_codegraph::replace_symbol_body_text(&rel, &original, &args.symbol, &args.body)
            .map_err(|e| {
                let message = e.to_string();
                let code = if message.contains("symbol not found") {
                    "SYMBOL_NOT_FOUND"
                } else {
                    "INVALID_ARGS"
                };
                ToolFailure::new(code, format!("replace_symbol_body: {message}"))
            })?;
        self.approve_write(
            "replace_symbol_body",
            &rel,
            &format!("replace {} body of {} ({})", rel, symbol.name, symbol.stable_key),
        )
        .await?;
        let after_hash = hash_text(&updated);
        let intent = self.begin_edit_intent("replace_symbol_body", &rel, Some(&original), &after_hash, session_id);
        std::fs::write(&resolved, &updated).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        self.finish_edit(intent, &rel, &after_hash);
        if let Ok(mut probes) = self.probes.lock() {
            probes.note_edit();
        }
        let diff = unified_diff(&rel, &original, &updated);
        Ok(ToolExecuteResult::text(
            format!("replaced body of {} in {rel}", symbol.name),
            json!({
                "path": rel,
                "symbol": symbol.name,
                "stableKey": symbol.stable_key,
                "signature": symbol.signature,
                "sha256": after_hash,
                "diff": diff,
            }),
        ))
    }

    fn ensure_not_reference(&self, resolved: &Path) -> Result<(), ToolFailure> {
        if let Some(refs) = &self.references {
            if refs.protects(resolved) {
                return Err(ToolFailure::new(
                    "PERMISSION_DENIED",
                    "reference sources are read-only; use read_reference to inspect them",
                ));
            }
        }
        Ok(())
    }

    fn ensure_write_scope(&self, rel: &str) -> Result<(), ToolFailure> {
        if let Some(patterns) = &self.write_scope {
            if patterns.is_empty() || !patterns.iter().any(|p| forge_domain::paths::path_matches(p, rel)) {
                return Err(ToolFailure::new(
                    "SCOPE_DENIED",
                    format!("{rel} is outside this task's write scope"),
                ));
            }
        }
        Ok(())
    }

    async fn run_command(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: RunCommandArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("run_command: {e}")))?;
        if args.program.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "run_command requires a program"));
        }
        validate_command(&self.config, &args.program, &args.args)
            .map_err(|reason| ToolFailure::new("INVALID_ARGS", reason))?;
        if let Some(reason) = shared_cache_violation(&args.program, &args.args) {
            return Err(ToolFailure::new(
                "PERMISSION_DENIED",
                format!("refusing command that mutates shared toolchain caches: {reason}"),
            ));
        }
        if self.write_scope.is_some() {
            if let Some(reason) = shell_edit_reason(&args.program, &args.args) {
                return Err(ToolFailure::new(
                    "SCOPE_DENIED",
                    format!(
                        "run_command cannot modify files in a scoped task ({reason}); use edit_file/write_file instead"
                    ),
                ));
            }
        }
        let cwd = match args.cwd.as_deref() {
            Some(path) if !path.is_empty() => {
                let resolved = self.resolve_existing(path)?;
                if !resolved.is_dir() {
                    return Err(ToolFailure::new("INVALID_ARGS", "run_command cwd must be a directory"));
                }
                resolved
            }
            _ => self.root.clone(),
        };
        let probe_key = format!("{} {} @{}", args.program, args.args.join(" "), cwd.display());
        if let Ok(probes) = self.probes.lock() {
            if let forge_intelligence::ProbeDecision::Block { reason, .. } = probes.check(&probe_key) {
                return Err(ToolFailure::new("PROBE_LIMIT", reason));
            }
        }
        self.approve_write(
            "run_command",
            &cwd.strip_prefix(&self.root).unwrap_or(&cwd).to_string_lossy(),
            &format!("run {} {}", args.program, args.args.join(" ")),
        )
        .await?;
        let timeout_secs = args.timeout_seconds.unwrap_or(60).clamp(1, 600);
        let lease = if let Some(coordinator) = &self.resources {
            let keys = coordinator.classify(&args.program, &args.args, &cwd);
            if keys.is_empty() {
                None
            } else {
                Some(coordinator.acquire(&keys).await.map_err(|e| ToolFailure::new("RESOURCE_ERROR", e))?)
            }
        } else {
            None
        };
        let resource_wait_ms = lease.as_ref().map(|l| l.wait_ms()).unwrap_or(0);
        let resource_keys = lease.as_ref().map(|l| l.keys().to_vec()).unwrap_or_default();
        let program = args.program.clone();
        let spec = ProcessSpec {
            program: args.program,
            args: args.args,
            cwd,
            env: BTreeMap::new(),
            timeout_secs,
            run_id: self.run_id.as_ref().map(|r| r.to_string()),
            task_id: None,
            session_id: Some(session_id.to_string()),
        };
        let outcome = self.supervisor.run(spec).await;
        drop(lease);
        let record_probe = |success: bool| {
            if let Ok(mut probes) = self.probes.lock() {
                probes.record(&probe_key, success);
            }
        };
        let output = match outcome {
            Ok(output) => output,
            Err(ProcessError::Timeout { seconds, .. }) => {
                record_probe(false);
                return Err(ToolFailure::new("COMMAND_TIMEOUT", format!("command timed out after {seconds}s")))
            }
            Err(ProcessError::Spawn { program, message }) => {
                record_probe(false);
                return Err(ToolFailure::new("COMMAND_FAILED", format!("failed to start {program}: {message}")))
            }
            Err(ProcessError::Io(err)) => {
                record_probe(false);
                return Err(ToolFailure::new("COMMAND_FAILED", format!("failed to run {program}: {err}")))
            }
        };
        record_probe(output.exit_code == Some(0));
        let exit_code = output.exit_code;
        let stdout = truncate_output(&output.stdout);
        let stderr = truncate_output(&output.stderr);
        let text = format!("exit_code: {:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}", exit_code);
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "exit_code": exit_code,
                "stdout": stdout,
                "stderr": stderr,
                "timeout_seconds": timeout_secs,
                "duration_ms": output.duration_ms,
                "resource_wait_ms": resource_wait_ms,
                "resources": resource_keys,
            }),
        ))
    }

    fn submit_plan(&self, args: Value) -> ToolExecuteResult {
        let parsed: Result<forge_domain::planning::ProposedPlan, _> = serde_json::from_value(args);
        let plan = match parsed {
            Ok(plan) => plan,
            Err(err) => {
                return ToolExecuteResult::text(
                    json!({"accepted": false, "errors": [{"path": "$", "code": "INVALID_SCHEMA", "message": err.to_string()}]}).to_string(),
                    json!({"accepted": false}),
                )
            }
        };
        let errors = forge_domain::planning::validate_plan(&plan);
        if !errors.is_empty() {
            return ToolExecuteResult::text(
                json!({"accepted": false, "errors": errors}).to_string(),
                json!({"accepted": false, "errorCount": errors.len()}),
            );
        }
        let mut revision = None;
        if let (Some(storage), Some(run_id)) = (&self.storage, &self.run_id) {
            let fp = forge_domain::planning::plan_fingerprint(run_id.as_str(), &plan);
            match storage.next_plan_revision(run_id.as_str()) {
                Ok(rev) => {
                    let graph_json = serde_json::to_string(&plan.tasks).unwrap_or_default();
                    if let Err(err) = storage.insert_plan_revision(run_id.as_str(), rev, &serde_json::to_string(&plan).unwrap_or_default(), &graph_json, &fp) {
                        return ToolExecuteResult::failure("STORE_ERROR", err.to_string());
                    }
                    revision = Some(rev);
                }
                Err(err) => return ToolExecuteResult::failure("STORE_ERROR", err.to_string()),
            }
        }
        ToolExecuteResult::text(
            json!({"accepted": true, "revision": revision}).to_string(),
            json!({"accepted": true, "revision": revision}),
        )
    }

    fn submit_result(&self, args: Value) -> ToolExecuteResult {
        #[derive(Deserialize)]
        struct ResultArgs {
            status: String,
            summary: String,
            #[serde(default)]
            #[allow(dead_code)]
            evidence: Value,
        }
        let parsed: Result<ResultArgs, _> = serde_json::from_value(args);
        let result = match parsed {
            Ok(r) if matches!(r.status.as_str(), "completed" | "blocked" | "failed") && !r.summary.trim().is_empty() => r,
            _ => {
                return ToolExecuteResult::text(
                    json!({"accepted": false, "error": "status must be completed|blocked|failed and summary non-empty"}).to_string(),
                    json!({"accepted": false}),
                )
            }
        };
        if let (Some(storage), Some(run_id)) = (&self.storage, &self.run_id) {
            let fp = hash_text(&format!("{}|{}", result.status, result.summary));
            let cp = forge_store::CheckpointRecord {
                id: uuid::Uuid::new_v4().to_string(),
                run_id: Some(run_id.to_string()),
                attempt_id: None,
                task_id: None,
                workspace_path: None,
                file_hash: None,
                result_fingerprint: Some(fp),
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_checkpoint(&cp) {
                return ToolExecuteResult::failure("STORE_ERROR", err.to_string());
            }
        }
        ToolExecuteResult::text(
            json!({"accepted": true, "status": result.status}).to_string(),
            json!({"accepted": true}),
        )
    }

    fn begin_edit_intent(
        &self,
        tool: &str,
        rel: &str,
        before: Option<&str>,
        after_hash: &str,
        session_id: &str,
    ) -> Option<String> {
        let storage = self.storage.as_ref()?;
        let run_id = self.run_id.as_ref()?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_millis();
        let record = forge_store::EditJournalRecord {
            id: id.clone(),
            run_id: Some(run_id.to_string()),
            session_id: Some(session_id.to_string()),
            tool: tool.to_string(),
            path: rel.to_string(),
            before_hash: before.map(hash_text),
            after_hash: after_hash.to_string(),
            status: "intent".to_string(),
            created_at: now,
            updated_at: now,
        };
        if let Err(err) = storage.insert_edit_intent(&record) {
            eprintln!("[forge] failed to record edit intent: {err}");
            return None;
        }
        Some(id)
    }

    fn finish_edit(&self, intent: Option<String>, rel: &str, after_hash: &str) {
        let Some(storage) = self.storage.as_ref() else { return };
        let _ = storage.invalidate_knowledge_for_path(rel);
        let _ = forge_project::invalidate_path(storage, &self.root, rel);
        if let Some(id) = intent {
            if let Err(err) = storage.update_edit_status(&id, "applied") {
                eprintln!("[forge] failed to update edit journal: {err}");
            }
        }
        if let Some(run_id) = self.run_id.as_ref() {
            let cp = forge_store::CheckpointRecord {
                id: uuid::Uuid::new_v4().to_string(),
                run_id: Some(run_id.to_string()),
                attempt_id: None,
                task_id: None,
                workspace_path: Some(rel.to_string()),
                file_hash: Some(after_hash.to_string()),
                result_fingerprint: None,
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_checkpoint(&cp) {
                eprintln!("[forge] failed to record checkpoint: {err}");
            }
        }
    }

    fn project_info(&self) -> ToolExecuteResult {
        let name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let markers: Vec<&str> = ["Cargo.toml", "package.json", "Package.swift", "pyproject.toml", "go.mod", ".agent/project.toml"]
            .into_iter()
            .filter(|m| self.root.join(m).exists())
            .collect();
        ToolExecuteResult::text(
            format!("project: {name}\nroot: {}\nmarkers: {}", self.root.display(), markers.join(", ")),
            json!({"name": name, "root": self.root, "markers": markers}),
        )
    }

    fn resolve_existing(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let candidate = self.relative_candidate(raw)?;
        let resolved = candidate
            .canonicalize()
            .map_err(|e| ToolFailure::new("NOT_FOUND", format!("cannot resolve {raw}: {e}")))?;
        if !resolved.starts_with(&self.root) {
            return Err(ToolFailure::new("PERMISSION_DENIED", "path is outside the workspace root"));
        }
        Ok(resolved)
    }

    fn resolve_for_write(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let candidate = self.relative_candidate(raw)?;
        if candidate.exists() {
            return self.resolve_existing(raw);
        }
        // canonicalize the nearest existing ancestor to defeat symlink escapes
        let mut ancestor = candidate.clone();
        let mut tail = Vec::new();
        while !ancestor.exists() {
            let Some(name) = ancestor.file_name().map(|n| n.to_os_string()) else {
                return Err(ToolFailure::new("INVALID_ARGS", "invalid path"));
            };
            tail.push(name);
            if !ancestor.pop() {
                return Err(ToolFailure::new("INVALID_ARGS", "invalid path"));
            }
        }
        let mut base = ancestor
            .canonicalize()
            .map_err(|e| ToolFailure::new("NOT_FOUND", format!("cannot resolve parent of {raw}: {e}")))?;
        if !base.starts_with(&self.root) {
            return Err(ToolFailure::new("PERMISSION_DENIED", "path is outside the workspace root"));
        }
        for name in tail.into_iter().rev() {
            base.push(name);
        }
        Ok(base)
    }

    fn relative_candidate(&self, raw: &str) -> Result<PathBuf, ToolFailure> {
        let path = Path::new(raw);
        if raw.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "path must not be empty"));
        }
        if path.is_absolute() {
            return Err(ToolFailure::new("PERMISSION_DENIED", "absolute paths are not allowed"));
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(ToolFailure::new("PERMISSION_DENIED", "'..' is not allowed in workspace paths"));
        }
        if path.components().any(|c| c.as_os_str() == ".git") {
            return Err(ToolFailure::new("PERMISSION_DENIED", ".git is protected"));
        }
        Ok(self.root.join(path))
    }

    fn relative(&self, resolved: &Path) -> String {
        resolved
            .strip_prefix(&self.root)
            .unwrap_or(resolved)
            .to_string_lossy()
            .into_owned()
    }
}

#[async_trait]
impl ToolHandler for ToolGateway {
    async fn execute(&self, params: forge_protocol::tools::ToolExecuteParams) -> ToolExecuteResult {
        let started = Instant::now();
        let result = self.execute_inner(&params.name, params.arguments.clone(), &params.session_id).await;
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

fn truncate_output(text: &str) -> String {
    const LIMIT: usize = 8000;
    if text.len() <= LIMIT {
        return text.to_string();
    }
    let mut start = text.len() - LIMIT;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

fn truncate_utf8_bytes(text: &mut String, limit: usize) {
    if text.len() <= limit {
        return;
    }
    let mut cut = limit;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
}

fn read_text(path: &Path) -> Result<String, ToolFailure> {
    std::fs::read_to_string(path)
        .map_err(|e| ToolFailure::new("NOT_TEXT", format!("cannot read {} as UTF-8 text: {e}", path.display())))
}

fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

fn unified_diff(path: &str, old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(path, path)
        .to_string()
}

fn search_terms(query: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = query.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek().copied() {
                Some('|') => {
                    chars.next();
                    let trimmed = current.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                    current.clear();
                }
                Some('t') => {
                    chars.next();
                    current.push('\t');
                }
                Some('\\') => {
                    chars.next();
                    current.push('\\');
                }
                _ => current.push(c),
            }
        } else if c == '|' {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
            current.clear();
        } else {
            current.push(c);
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    if parts.is_empty() {
        vec![query.to_string()]
    } else {
        parts
    }
}

fn collect_files(root: &Path, base: &Path, out: &mut Vec<String>) {
    if out.len() >= MAX_SCAN_FILES {
        return;
    }
    let Ok(meta) = std::fs::metadata(base) else { return };
    if meta.is_file() {
        if let Ok(rel) = base.strip_prefix(root) {
            out.push(rel.to_string_lossy().into_owned());
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else { return };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    let mut entries = BTreeMap::new();
    for path in paths {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            entries.insert(name.to_string(), path);
        }
    }
    for (name, path) in entries {
        if out.len() >= MAX_SCAN_FILES {
            break;
        }
        if path.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            collect_files(root, &path, out);
        } else {
            if is_skipped_file(&name) {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
}

struct SliceText {
    body: String,
    start_line: usize,
    end_line: usize,
    total_lines: usize,
    truncated: bool,
    capped: bool,
}

fn slice_text(
    text: &str,
    offset: Option<usize>,
    limit: Option<usize>,
    default_max_lines: usize,
    max_chars: usize,
) -> SliceText {
    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let default_range = offset.is_none() && limit.is_none();
    let start = offset.unwrap_or(1).max(1);
    let from = (start - 1).min(lines.len());
    let requested = limit.unwrap_or_else(|| lines.len().saturating_sub(from));
    let take = if default_range { requested.min(default_max_lines) } else { requested.max(1) };
    let mut body = String::new();
    let mut end_line = start.saturating_sub(1);
    let mut used_chars = 0usize;
    let mut capped = false;
    for (idx, line) in lines.iter().enumerate().skip(from).take(take) {
        let line_no = idx + 1;
        let sep = usize::from(!body.is_empty());
        let chars = line.chars().count();
        if used_chars + sep + chars <= max_chars {
            if sep == 1 {
                body.push('\n');
            }
            body.push_str(line);
            used_chars += sep + chars;
            end_line = line_no;
        } else {
            let remaining = max_chars.saturating_sub(used_chars + sep);
            if remaining > 0 {
                if sep == 1 {
                    body.push('\n');
                }
                body.extend(line.chars().take(remaining));
                end_line = line_no;
            }
            capped = true;
            break;
        }
    }
    let truncated = end_line < total_lines || capped;
    SliceText { body, start_line: start, end_line, total_lines, truncated, capped }
}

fn slice_metadata(
    rel: &str,
    bytes: u64,
    hash: &str,
    slice: &SliceText,
    offset: Option<usize>,
    limit: Option<usize>,
    max_chars: usize,
) -> Value {
    let mut metadata = json!({
        "path": rel,
        "bytes": bytes,
        "sha256": hash,
        "hashAlgorithm": "blake3",
        "totalLines": slice.total_lines,
    });
    if offset.is_some() || limit.is_some() || slice.truncated || slice.capped {
        metadata["startLine"] = json!(slice.start_line);
        metadata["endLine"] = json!(slice.end_line);
        metadata["truncated"] = json!(slice.truncated);
        if slice.truncated || slice.capped {
            metadata["nextOffset"] = json!(slice.end_line + 1);
        }
    }
    if slice.capped {
        metadata["charCapped"] = json!(true);
        metadata["maxChars"] = json!(max_chars);
    }
    metadata
}

fn read_key(session_id: &str, tool: &str, rel: &str, offset: Option<usize>, limit: Option<usize>) -> String {
    format!("{session_id}|{tool}|{rel}|{offset:?}|{limit:?}")
}

fn file_language(rel: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(rel).extension().and_then(|e| e.to_str())?;
    Some(match ext {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "go" => "go",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" => "java",
        "toml" => "toml",
        "json" | "jsonl" => "json",
        "md" => "markdown",
        _ => return None,
    })
}

fn inspect_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn json_len(value: &Value) -> Option<usize> {
    match value {
        Value::Array(items) => Some(items.len()),
        Value::Object(map) => Some(map.len()),
        Value::String(s) => Some(s.chars().count()),
        _ => None,
    }
}

fn json_preview(value: &Value, max_chars: usize) -> String {
    let raw = match value {
        Value::String(s) => format!("\"{s}\""),
        Value::Array(items) => format!("[array len={}]", items.len()),
        Value::Object(map) => {
            let keys: Vec<&str> = map.keys().take(6).map(|k| k.as_str()).collect();
            format!("{{object keys=[{}]{}}}", keys.join(", "), if map.len() > 6 { ", …" } else { "" })
        }
        other => other.to_string(),
    };
    if raw.chars().count() <= max_chars {
        raw
    } else {
        let mut out: String = raw.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

fn collect_json_matches(
    value: &Value,
    pointer: &str,
    query_lower: &str,
    out: &mut Vec<Value>,
    limit: usize,
    truncated: &mut bool,
) {
    if out.len() >= limit {
        *truncated = true;
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if out.len() >= limit {
                    *truncated = true;
                    return;
                }
                let child_pointer = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                if key.to_lowercase().contains(query_lower) {
                    out.push(json!({"pointer": child_pointer, "match": "key", "value": json_preview(child, 240)}));
                }
                collect_json_matches(child, &child_pointer, query_lower, out, limit, truncated);
            }
        }
        Value::Array(items) => {
            for (idx, child) in items.iter().enumerate() {
                if out.len() >= limit {
                    *truncated = true;
                    return;
                }
                collect_json_matches(child, &format!("{pointer}/{idx}"), query_lower, out, limit, truncated);
            }
        }
        Value::String(s) => {
            if s.to_lowercase().contains(query_lower) {
                out.push(json!({"pointer": pointer, "match": "value", "value": json_preview(value, 240)}));
            }
        }
        Value::Number(_) | Value::Bool(_) | Value::Null => {
            let text = value.to_string();
            if text.to_lowercase().contains(query_lower) {
                out.push(json!({"pointer": pointer, "match": "value", "value": text}));
            }
        }
    }
}

fn symbol_end_line(text: &str, start_line: usize, language: Option<&str>) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    if start_line == 0 || start_line > lines.len() {
        return start_line;
    }
    let start_idx = start_line - 1;
    if language == Some("python") {
        let base_indent = lines[start_idx].chars().take_while(|c| c.is_whitespace()).count();
        let mut end = start_line;
        for (idx, line) in lines.iter().enumerate().skip(start_idx + 1) {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();
            if indent <= base_indent {
                break;
            }
            end = idx + 1;
        }
        return end;
    }
    let mut depth = 0i32;
    let mut seen_open = false;
    for (idx, line) in lines.iter().enumerate().skip(start_idx) {
        let mut in_string: Option<char> = None;
        let mut prev = '\0';
        for ch in line.chars() {
            if let Some(quote) = in_string {
                if ch == quote && prev != '\\' {
                    in_string = None;
                }
            } else if ch == '"' || ch == '\'' {
                in_string = Some(ch);
            } else if ch == '{' {
                depth += 1;
                seen_open = true;
            } else if ch == '}' {
                depth -= 1;
                if seen_open && depth <= 0 {
                    return idx + 1;
                }
            } else if ch == ';' && !seen_open && depth == 0 {
                return idx + 1;
            }
            prev = ch;
        }
        if idx > start_idx + 400 {
            return idx + 1;
        }
    }
    if seen_open {
        lines.len()
    } else {
        start_line
    }
}

fn is_public_declaration(trimmed: &str, language: Option<&str>, raw: &str) -> bool {
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*') {
        return false;
    }
    match language {
        Some("rust") => trimmed.starts_with("pub ") || trimmed.starts_with("pub(crate) "),
        Some("typescript") | Some("javascript") => trimmed.starts_with("export "),
        Some("swift") => trimmed.starts_with("public ") || trimmed.starts_with("open "),
        Some("python") => {
            let indent = raw.chars().take_while(|c| c.is_whitespace()).count();
            if indent != 0 {
                return false;
            }
            let rest = trimmed.strip_prefix("async ").unwrap_or(trimmed);
            if let Some(after) = rest.strip_prefix("def ").or_else(|| rest.strip_prefix("class ")) {
                !after.starts_with('_')
            } else {
                false
            }
        }
        Some("go") => {
            if let Some(rest) = trimmed.strip_prefix("func ").or_else(|| trimmed.strip_prefix("type ")) {
                let name = rest.trim_start_matches('(').trim_start_matches('*');
                name.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
            } else {
                false
            }
        }
        Some("kotlin") | Some("java") => {
            trimmed.starts_with("public ") || trimmed.starts_with("open ") || trimmed.starts_with("class ") && trimmed.contains("public")
        }
        _ => false,
    }
}

fn list_dir_relative(base: &Path, limit: usize) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
        if out.len() >= limit {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for path in paths {
            if out.len() >= limit {
                break;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if SKIP_DIRS.contains(&name) || name.starts_with('.') {
                    continue;
                }
                walk(base, &path, out, limit);
            } else if !is_skipped_file(name) {
                if let Ok(rel) = path.strip_prefix(base) {
                    out.push(rel.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(base, base, &mut out, limit);
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_root(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("forge-tools-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
        forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: "c".into(),
            name: name.into(),
            arguments: args,
        }
    }

    struct DenyGate;
    #[async_trait]
    impl ApprovalGate for DenyGate {
        async fn approve(&self, _request: &ApprovalRequest) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn write_edit_roundtrip_with_hash_guard() {
        let root = temp_root("roundtrip");
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let created = gateway.execute(params("write_file", json!({"path": "a.txt", "content": "hello"}))).await;
        assert!(created.success);
        let read = gateway.execute(params("read_file", json!({"path": "a.txt"}))).await;
        assert_eq!(read.content[0].text, "hello");
        let hash = read.metadata["sha256"].as_str().unwrap().to_string();

        let edited = gateway
            .execute(params(
                "edit_file",
                json!({"path": "a.txt", "expected_hash": hash, "edits": [{"old_text": "hello", "new_text": "world"}]}),
            ))
            .await;
        assert!(edited.success);
        assert!(edited.metadata["diff"].as_str().unwrap().contains("-hello"));
        assert!(edited.metadata["diff"].as_str().unwrap().contains("+world"));

        let conflict = gateway
            .execute(params(
                "edit_file",
                json!({"path": "a.txt", "expected_hash": hash, "edits": [{"old_text": "world", "new_text": "again"}]}),
            ))
            .await;
        assert!(!conflict.success);
        assert_eq!(conflict.error.unwrap().code, "EDIT_CONFLICT");

        let overwrite = gateway.execute(params("write_file", json!({"path": "a.txt", "content": "x"}))).await;
        assert_eq!(overwrite.error.unwrap().code, "EDIT_CONFLICT");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn denies_escape_read_only_and_user_rejection() {
        let root = temp_root("guards");
        let outside = temp_root("outside");
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();

        let allow = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let escaped = format!("../{}/secret.txt", outside.file_name().unwrap().to_string_lossy());
        let read = allow.execute(params("read_file", json!({"path": escaped}))).await;
        assert_eq!(read.error.unwrap().code, "PERMISSION_DENIED");

        let read_only = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
        let denied = read_only.execute(params("write_file", json!({"path": "x.txt", "content": "x"}))).await;
        assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");

        let ask = ToolGateway::new(&root, WritePolicy::Ask(Arc::new(DenyGate))).unwrap();
        let rejected = ask.execute(params("write_file", json!({"path": "x.txt", "content": "x"}))).await;
        assert_eq!(rejected.error.unwrap().code, "APPROVAL_DENIED");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[tokio::test]
    async fn run_command_and_write_scope_guards() {
        let root = temp_root("cmd");
        let gateway = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_write_scope(vec!["src/**".into()]);
        let ok = gateway
            .execute(params("run_command", json!({"program": "sh", "args": ["-c", "echo hi"]})))
            .await;
        assert!(ok.success);
        assert!(ok.content[0].text.contains("hi"));
        assert_eq!(ok.metadata["exit_code"], 0);

        let timeout = gateway
            .execute(params("run_command", json!({"program": "sh", "args": ["-c", "sleep 2"], "timeout_seconds": 1})))
            .await;
        assert_eq!(timeout.error.unwrap().code, "COMMAND_TIMEOUT");

        let allowed = gateway
            .execute(params("write_file", json!({"path": "src/a.txt", "content": "ok"})))
            .await;
        assert!(allowed.success);
        let denied = gateway
            .execute(params("write_file", json!({"path": "other.txt", "content": "no"})))
            .await;
        assert_eq!(denied.error.unwrap().code, "SCOPE_DENIED");

        let read_only = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
        let shell_denied = read_only
            .execute(params("run_command", json!({"program": "sh", "args": ["-c", "echo hi"]})))
            .await;
        assert_eq!(shell_denied.error.unwrap().code, "PERMISSION_DENIED");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shell_edit_guard_flags_inline_writes_but_allows_reads_and_builds() {
        let args = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(shell_edit_reason("python3", &args(&["-c", "open('x.txt', 'w').write('x')"])).is_some());
        assert!(shell_edit_reason("node", &args(&["-e", "require('fs').writeFileSync('x.txt','x')"])).is_some());
        assert!(shell_edit_reason("sh", &args(&["-c", "echo hi > other.txt"])).is_some());
        assert!(shell_edit_reason("sed", &args(&["-i", "s/a/b/", "other.txt"])).is_some());
        assert!(shell_edit_reason("tee", &args(&["other.txt"])).is_some());
        assert!(shell_edit_reason("python3", &args(&["-c", "import json; print(json.load(open('a.json')))"])).is_none());
        assert!(shell_edit_reason("python3", &args(&["-c", "print(2 > 1)"])).is_none());
        assert!(shell_edit_reason("python3", &args(&["scripts/gen.py"])).is_none());
        assert!(shell_edit_reason("sh", &args(&["-c", "echo hi"])).is_none());
        assert!(shell_edit_reason("sh", &args(&["-c", "swift test 2>&1"])).is_none());
        assert!(shell_edit_reason("swift", &args(&["build"])).is_none());
    }

    #[tokio::test]
    async fn scoped_run_command_blocks_shell_redirection_edits() {
        let root = temp_root("cmd-scope-edit");
        let gateway = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_write_scope(vec!["src/**".into()]);
        let blocked = gateway
            .execute(params("run_command", json!({"program": "sh", "args": ["-c", "echo hi > other.txt"]})))
            .await;
        assert_eq!(blocked.error.unwrap().code, "SCOPE_DENIED");
        assert!(!root.join("other.txt").exists(), "blocked command must not run");
        let unscoped = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let allowed = unscoped
            .execute(params("run_command", json!({"program": "sh", "args": ["-c", "echo hi > other.txt"]})))
            .await;
        assert!(allowed.success);
        assert!(root.join("other.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn read_file_chunks_large_files_by_default() {
        let root = temp_root("chunked-read");
        let content: String = (1..=620).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        std::fs::write(root.join("big.txt"), &content).unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let first = gateway.execute(params("read_file", json!({"path": "big.txt"}))).await;
        assert!(first.success);
        assert_eq!(first.content[0].text.lines().count(), DEFAULT_READ_LINES);
        assert!(first.content[0].text.starts_with("line 1\n"));
        assert!(first.content[0].text.ends_with("line 500"));
        assert_eq!(first.metadata["totalLines"], 620);
        assert_eq!(first.metadata["startLine"], 1);
        assert_eq!(first.metadata["endLine"], 500);
        assert_eq!(first.metadata["truncated"], true);
        assert_eq!(first.metadata["nextOffset"], 501);

        let rest = gateway
            .execute(params("read_file", json!({"path": "big.txt", "offset": 501})))
            .await;
        assert!(rest.success);
        assert!(rest.content[0].text.starts_with("line 501\n"));
        assert!(rest.content[0].text.ends_with("line 620"));
        assert_eq!(rest.metadata["endLine"], 620);
        assert_eq!(rest.metadata["truncated"], false);
        assert_eq!(rest.metadata["sha256"], first.metadata["sha256"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn lists_and_searches_files() {
        let root = temp_root("search");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn answer() -> u32 { 42 }\n").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let list = gateway.execute(params("list_files", json!({}))).await;
        assert!(list.success);
        assert!(list.content[0].text.contains("src/lib.rs"));
        let search = gateway.execute(params("search_code", json!({"query": "answer"}))).await;
        assert!(search.content[0].text.contains("src/lib.rs:1:"));
        let alternatives = gateway.execute(params("search_code", json!({"query": "missing\\|answer"}))).await;
        assert!(alternatives.content[0].text.contains("src/lib.rs:1:"));
        let none = gateway.execute(params("search_code", json!({"query": "missing_symbol"}))).await;
        assert!(none.content[0].text.contains("No matches"));
        let full = gateway.execute(params("read_file", json!({"path": "src/lib.rs"}))).await;
        let expected_hash = full.metadata["sha256"].as_str().unwrap().to_string();
        let ranged = gateway
            .execute(params("read_file", json!({"path": "src/lib.rs", "offset": 1, "limit": 1})))
            .await;
        assert_eq!(ranged.content[0].text, "fn answer() -> u32 { 42 }");
        assert_eq!(ranged.metadata["startLine"], 1);
        assert_eq!(ranged.metadata["endLine"], 1);
        assert_eq!(ranged.metadata["totalLines"], 1);
        assert_eq!(ranged.metadata["sha256"], expected_hash);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn read_file_caps_huge_single_line_output() {
        let root = temp_root("huge-line");
        let content = "x".repeat(50_000);
        std::fs::write(root.join("min.json"), &content).unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let read = gateway.execute(params("read_file", json!({"path": "min.json"}))).await;
        assert!(read.success);
        assert_eq!(read.content[0].text.chars().count(), MAX_READ_CHARS);
        assert_eq!(read.metadata["truncated"], true);
        assert_eq!(read.metadata["charCapped"], true);
        assert_eq!(read.metadata["endLine"], 1);
        assert_eq!(read.metadata["nextOffset"], 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn records_large_utf8_tool_results_without_panicking() {
        let root = temp_root("utf8");
        std::fs::write(root.join("big.txt"), "中文内容".repeat(2000)).unwrap();
        let storage = Arc::new(forge_store::Storage::open_in_memory().unwrap());
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap().with_storage(storage, None);
        let read = gateway.execute(params("read_file", json!({"path": "big.txt"}))).await;
        assert!(read.success);
        assert!(read.content[0].text.contains("中文内容"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn skips_generated_dirs_and_binary_assets_when_listing_and_searching() {
        let root = temp_root("skipbuild");
        std::fs::create_dir_all(root.join(".build/checkouts/many")).unwrap();
        for i in 0..600 {
            std::fs::write(root.join(format!(".build/checkouts/many/f{i}.swift")), "func hidden() {}\n").unwrap();
        }
        std::fs::create_dir_all(root.join("Sources/Core")).unwrap();
        std::fs::write(root.join("Sources/Core/Game.swift"), "func runAITurn() {}\n").unwrap();
        std::fs::create_dir_all(root.join("Sources/App/Resources/art")).unwrap();
        std::fs::write(root.join("Sources/App/Resources/art/map.jpg"), [0xff, 0xd8, 0xff]).unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let list = gateway.execute(params("list_files", json!({}))).await;
        assert!(list.content[0].text.contains("Sources/Core/Game.swift"));
        assert!(!list.content[0].text.contains(".build"));
        assert!(!list.content[0].text.contains("map.jpg"));
        let search = gateway.execute(params("search_code", json!({"query": "runAITurn"}))).await;
        assert!(search.content[0].text.contains("Sources/Core/Game.swift:1:"));
        let hidden = gateway.execute(params("search_code", json!({"query": "hidden"}))).await;
        assert!(hidden.content[0].text.contains("No matches"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn source_tools_inspect_query_and_batch_reads() {
        let root = temp_root("source-tools");
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let padding = "x".repeat(4000);
        let data = json!({
            "city": {"name": "LuoYang", "population": 100000, "note": padding},
            "officers": [{"id": 1, "name": "Cao Cao"}, {"id": 2, "name": "Liu Bei"}]
        });
        std::fs::write(root.join("data/big.json"), data.to_string()).unwrap();
        std::fs::write(root.join("src/a.rs"), "pub fn alpha() -> u32 {\n    40 + 2\n}\n\nfn private_helper() {}\n\npub struct Army { pub size: u32 }\n").unwrap();
        std::fs::write(root.join("src/b.ts"), "export function beta() { return 1; }\n").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();

        let inspect = gateway.execute(params("inspect_file", json!({"path": "data/big.json"}))).await;
        assert!(inspect.success, "{inspect:?}");
        assert_eq!(inspect.metadata["minified"], true);
        assert!(inspect.content[0].text.contains("query_json"));
        assert!(inspect.content[0].text.len() < data.to_string().len());

        let queried = gateway.execute(params("query_json", json!({"path": "data/big.json", "query": "luoyang"}))).await;
        assert!(queried.success, "{queried:?}");
        assert!(queried.content[0].text.contains("/city/name"));
        assert!(queried.content[0].text.contains("LuoYang"));
        assert!(queried.content[0].text.len() < data.to_string().len() / 2);
        let pointed = gateway.execute(params("query_json", json!({"path": "data/big.json", "pointer": "/officers/1/name"}))).await;
        assert!(pointed.content[0].text.contains("Liu Bei"));
        let missing = gateway.execute(params("query_json", json!({"path": "data/big.json", "pointer": "/nope"}))).await;
        assert_eq!(missing.error.unwrap().code, "NOT_FOUND");

        let batch = gateway
            .execute(params("read_files", json!({"paths": [{"path": "src/a.rs", "limit": 2}, {"path": "src/b.ts"}]})))
            .await;
        assert!(batch.success, "{batch:?}");
        assert!(batch.content[0].text.contains("=== src/a.rs ==="));
        assert!(batch.content[0].text.contains("pub fn alpha"));
        assert!(batch.content[0].text.contains("=== src/b.ts ==="));
        assert_eq!(batch.metadata["files"][0]["sha256"].as_str().unwrap().len(), 64);

        let ranges = gateway
            .execute(params("read_ranges", json!({"ranges": [{"path": "src/a.rs", "start_line": 2, "end_line": 3}]})))
            .await;
        assert!(ranges.success, "{ranges:?}");
        assert!(ranges.content[0].text.contains("2:     40 + 2"));
        assert!(ranges.content[0].text.contains("3: }"));

        let outline = gateway.execute(params("get_file_outline", json!({"path": "src/a.rs"}))).await;
        assert!(outline.success, "{outline:?}");
        assert!(outline.content[0].text.contains("alpha"));
        assert!(outline.content[0].text.contains("Army"));

        let symbols = gateway.execute(params("read_symbols", json!({"path": "src/a.rs", "symbols": ["alpha"]}))).await;
        assert!(symbols.success, "{symbols:?}");
        assert!(symbols.content[0].text.contains("40 + 2"));
        assert!(!symbols.content[0].text.contains("private_helper"));

        let api = gateway.execute(params("get_public_api", json!({"path": "src"}))).await;
        assert!(api.success, "{api:?}");
        assert!(api.content[0].text.contains("pub fn alpha"));
        assert!(api.content[0].text.contains("beta"));
        assert!(!api.content[0].text.contains("private_helper"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn repeated_read_is_deduplicated_until_forced_or_changed() {
        let root = temp_root("dedup");
        std::fs::write(root.join("notes.txt"), "alpha\nbeta\ngamma\n").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let first = gateway.execute(params("read_file", json!({"path": "notes.txt"}))).await;
        assert!(first.success);
        assert!(first.content[0].text.contains("beta"));
        let hash = first.metadata["sha256"].as_str().unwrap().to_string();
        let second = gateway.execute(params("read_file", json!({"path": "notes.txt"}))).await;
        assert!(second.success);
        assert!(second.content[0].text.starts_with("[unchanged read]"));
        assert_eq!(second.metadata["deduplicated"], true);
        assert_eq!(second.metadata["sha256"], hash);
        let forced = gateway.execute(params("read_file", json!({"path": "notes.txt", "force": true}))).await;
        assert!(forced.content[0].text.contains("beta"));
        // a different session still receives the content
        let mut other = params("read_file", json!({"path": "notes.txt"}));
        other.session_id = "other-session".into();
        let other_read = gateway.execute(other).await;
        assert!(other_read.content[0].text.contains("beta"));
        // an edit changes the hash so the next read returns fresh content
        let written = gateway
            .execute(params("write_file", json!({"path": "notes.txt", "content": "updated\n", "expected_hash": hash})))
            .await;
        assert!(written.success);
        let after = gateway.execute(params("read_file", json!({"path": "notes.txt"}))).await;
        assert!(after.content[0].text.contains("updated"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn references_are_read_only_and_commands_are_validated() {
        let root = temp_root("refs");
        std::fs::create_dir_all(root.join(".ref/legacy/src")).unwrap();
        std::fs::write(root.join(".ref/legacy/src/game.c"), "int main() { return 0; }\n").unwrap();
        std::fs::create_dir_all(root.join(".agent")).unwrap();
        std::fs::write(
            root.join(".agent/project.toml"),
            "[[references]]\nid = \"legacy\"\npath = \".ref/legacy\"\nkind = \"source\"\n",
        )
        .unwrap();
        let config = forge_environment::load_config(&root).unwrap();
        let refs = forge_environment::ReferenceRegistry::from_config(&root, &config).unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow)
            .unwrap()
            .with_environment(config, Some(refs), forge_environment::ProcessSupervisor::in_memory(), None);

        let listing = gateway.execute(params("read_reference", json!({"id": "legacy"}))).await;
        assert!(listing.success, "{listing:?}");
        assert!(listing.content[0].text.contains("src/game.c"));
        let file = gateway.execute(params("read_reference", json!({"id": "legacy", "path": "src/game.c"}))).await;
        assert!(file.success, "{file:?}");
        assert!(file.content[0].text.contains("int main()"));
        let escape = gateway.execute(params("read_reference", json!({"id": "legacy", "path": "../secret"}))).await;
        assert_eq!(escape.error.unwrap().code, "NOT_FOUND");

        let denied = gateway
            .execute(params("write_file", json!({"path": ".ref/legacy/new.c", "content": "x"})))
            .await;
        assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
        let read = gateway.execute(params("read_file", json!({"path": ".ref/legacy/src/game.c"}))).await;
        let hash = read.metadata["sha256"].as_str().unwrap().to_string();
        let edit_denied = gateway
            .execute(params("edit_file", json!({"path": ".ref/legacy/src/game.c", "expected_hash": hash, "edits": [{"old_text": "0", "new_text": "1"}]})))
            .await;
        assert_eq!(edit_denied.error.unwrap().code, "PERMISSION_DENIED");

        let invalid = gateway
            .execute(params("run_command", json!({"program": "nsh", "args": ["test", "--target", "ios", "--width", "402"]})))
            .await;
        assert_eq!(invalid.error.unwrap().code, "INVALID_ARGS");
        let cache = gateway
            .execute(params("run_command", json!({"program": "sh", "args": ["-c", "mv ~/.cargo/targets/shared-deps /tmp/x"]})))
            .await;
        assert_eq!(cache.error.unwrap().code, "PERMISSION_DENIED");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn repeated_failing_commands_are_blocked_until_an_edit_resets_the_probe_ledger() {
        let root = temp_root("probe-limit");
        std::fs::write(root.join("file.txt"), "v1\n").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let failing = json!({"program": "sh", "args": ["-c", "exit 2"]});
        for _ in 0..3 {
            let out = gateway.execute(params("run_command", failing.clone())).await;
            assert_eq!(out.metadata["exit_code"], 2);
        }
        let blocked = gateway.execute(params("run_command", failing.clone())).await;
        assert_eq!(blocked.error.unwrap().code, "PROBE_LIMIT");

        let read = gateway.execute(params("read_file", json!({"path": "file.txt"}))).await;
        let hash = read.metadata["sha256"].as_str().unwrap().to_string();
        let edit = gateway
            .execute(params("edit_file", json!({"path": "file.txt", "expected_hash": hash, "edits": [{"old_text": "v1", "new_text": "v2"}]})))
            .await;
        assert!(edit.success);
        let allowed = gateway.execute(params("run_command", failing)).await;
        assert_eq!(allowed.metadata["exit_code"], 2, "an edit resets probe limits: {allowed:?}");
        let _ = std::fs::remove_dir_all(root);
    }
}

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
        Self { gateways: Mutex::new(HashMap::new()) }
    }

    pub fn register(&self, session_id: &str, gateway: Arc<ToolGateway>) {
        self.gateways.lock().unwrap().insert(session_id.to_string(), gateway);
    }

    pub fn unregister(&self, session_id: &str) {
        self.gateways.lock().unwrap().remove(session_id);
    }
}

#[async_trait]
impl ToolHandler for SessionToolRouter {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        let gateway = self.gateways.lock().unwrap().get(&params.session_id).cloned();
        match gateway {
            Some(gateway) => gateway.execute(params).await,
            None => ToolExecuteResult::failure(
                "SESSION_NOT_FOUND",
                format!("no tool gateway registered for session {}", params.session_id),
            ),
        }
    }
}



#[cfg(test)]
mod router_tests {
    use super::*;
    #[tokio::test]
    async fn unregistered_session_is_denied() {
        let router = SessionToolRouter::new();
        let result = router
            .execute(forge_protocol::tools::ToolExecuteParams {
                session_id: "missing".into(),
                invocation_id: "i".into(),
                tool_call_id: "c".into(),
                name: "read_file".into(),
                arguments: serde_json::json!({"path":"x"}),
            })
            .await;
        assert_eq!(result.error.unwrap().code, "SESSION_NOT_FOUND");
    }
}

#[cfg(test)]
mod codegraph_tool_tests {
    use super::*;

    fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
        forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: "c".into(),
            name: name.into(),
            arguments: args,
        }
    }

    #[tokio::test]
    async fn codegraph_tools_return_structured_context_and_impact() {
        let root = std::env::temp_dir().join(format!(
            "forge-tools-codegraph-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/orders.ts"),
            "export function OrdersSheet(props: Props) {\n  return props;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/screen.ts"),
            "import { OrdersSheet } from './orders';\nexport function Screen() { return OrdersSheet({}); }\n",
        )
        .unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let result = gateway
            .execute(params("codegraph_context", json!({"symbol": "OrdersSheet"})))
            .await;
        assert!(result.success, "error: {:?}", result.error);
        let text = &result.content[0].text;
        assert!(text.contains("\"definition\""));
        assert!(text.contains("src/screen.ts"));
        assert_eq!(result.metadata["provider"], "local");
        assert_eq!(result.metadata["symbol"], "OrdersSheet");

        let impact = gateway
            .execute(params("codegraph_impact", json!({"symbol": "OrdersSheet", "depth": 2})))
            .await;
        assert!(impact.success, "error: {:?}", impact.error);
        assert!(impact.content[0].text.contains("src/screen.ts"));

        let missing = gateway
            .execute(params("codegraph_context", json!({"symbol": "MissingSymbol"})))
            .await;
        assert!(!missing.success);
        assert_eq!(missing.error.unwrap().code, "NOT_FOUND");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod engineering_context_tool_tests {
    use super::*;

    fn params(args: Value) -> forge_protocol::tools::ToolExecuteParams {
        forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: "c".into(),
            name: "engineering_context".into(),
            arguments: args,
        }
    }

    #[tokio::test]
    async fn engineering_context_returns_aggregated_graph_context_with_metadata() {
        let root = std::env::temp_dir().join(format!(
            "forge-tools-engctx-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/orders.ts"), "export function OrdersSheet() {\n  return 1;\n}\n").unwrap();
        std::fs::write(root.join("src/screen.ts"), "import { OrdersSheet } from './orders';\nexport function Screen() { return OrdersSheet(); }\n").unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let result = gateway
            .execute(params(json!({"symbols": ["OrdersSheet", "MissingSymbol"], "objective": "wire orders", "max_tokens": 800})))
            .await;
        assert!(result.success, "error: {:?}", result.error);
        let text = &result.content[0].text;
        assert!(text.contains("\"freshness\": \"current\""));
        assert!(text.contains("src/screen.ts"));
        assert!(text.contains("MissingSymbol"));
        assert!(text.contains("\"objective\": \"wire orders\""));
        assert!(result.metadata["symbolsNotFound"] == 1);
        assert!(result.metadata["freshness"] == "current");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod semantic_edit_tool_tests {
    use super::*;

    fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
        forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: "c".into(),
            name: name.into(),
            arguments: args,
        }
    }

    #[tokio::test]
    async fn replace_symbol_body_enforces_hash_and_updates_only_the_body() {
        let root = std::env::temp_dir().join(format!(
            "forge-tools-symedit-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/orders.ts"),
            "export function OrdersSheet(props: Props) {\n  return 1;\n}\n\nexport function Other() { return 2; }\n",
        )
        .unwrap();
        let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
        let read = gateway.execute(params("read_file", json!({"path": "src/orders.ts"}))).await;
        assert!(read.success);
        let hash = read.metadata["sha256"].as_str().unwrap().to_string();
        let edited = gateway
            .execute(params(
                "replace_symbol_body",
                json!({"path": "src/orders.ts", "symbol": "OrdersSheet", "body": "\n  return props ? 3 : 4;\n", "expected_hash": hash}),
            ))
            .await;
        assert!(edited.success, "error: {:?}", edited.error);
        assert_eq!(edited.metadata["symbol"], "OrdersSheet");
        let text = std::fs::read_to_string(root.join("src/orders.ts")).unwrap();
        assert!(text.contains("export function OrdersSheet(props: Props) {\n  return props ? 3 : 4;\n}"));
        assert!(text.contains("export function Other() { return 2; }"));
        // stale hash is rejected
        let stale = gateway
            .execute(params(
                "replace_symbol_body",
                json!({"path": "src/orders.ts", "symbol": "OrdersSheet", "body": "return 9;", "expected_hash": hash}),
            ))
            .await;
        assert!(!stale.success);
        assert_eq!(stale.error.unwrap().code, "EDIT_CONFLICT");
        let missing = gateway
            .execute(params(
                "replace_symbol_body",
                json!({"path": "src/orders.ts", "symbol": "Nope", "body": "return 9;", "expected_hash": edited.metadata["sha256"]}),
            ))
            .await;
        assert!(!missing.success);
        assert_eq!(missing.error.unwrap().code, "SYMBOL_NOT_FOUND");
        let _ = std::fs::remove_dir_all(root);
    }
}
