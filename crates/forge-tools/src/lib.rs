use async_trait::async_trait;
use forge_domain::{now_millis, RunId};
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

#[derive(Deserialize)]
struct ReadArgs {
    path: String,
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
struct EditArgs {
    path: String,
    expected_hash: String,
    edits: Vec<TextEdit>,
}

impl ToolGateway {
    pub fn new(root: impl AsRef<Path>, policy: WritePolicy) -> Result<Self, forge_domain::ForgeError> {
        let root = root.as_ref().canonicalize()?;
        Ok(Self { root, policy, storage: None, run_id: None, write_scope: None })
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
            "read_file" => self.read_file(args),
            "list_files" => self.list_files(args),
            "search_code" => self.search_code(args),
            "write_file" => self.write_file(args, session_id).await,
            "edit_file" => self.edit_file(args, session_id).await,
            "run_command" => self.run_command(args).await,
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

    fn read_file(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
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
        let total_lines = text.lines().count();
        let default_range = args.offset.is_none() && args.limit.is_none();
        let (body, start_line, end_line, truncated) = if default_range && total_lines <= DEFAULT_READ_LINES {
            (text, 1, total_lines, false)
        } else {
            let lines: Vec<&str> = text.lines().collect();
            let start = args.offset.unwrap_or(1).max(1);
            let from = (start - 1).min(lines.len());
            let requested = args.limit.unwrap_or_else(|| lines.len().saturating_sub(from));
            let take = if default_range { requested.min(DEFAULT_READ_LINES) } else { requested.max(1) };
            let slice: Vec<&str> = lines.iter().skip(from).take(take).copied().collect();
            let end = if slice.is_empty() { start.saturating_sub(1) } else { start + slice.len() - 1 };
            let truncated = from + slice.len() < lines.len();
            (slice.join("\n"), start, end, truncated)
        };
        let mut metadata = json!({
            "path": rel,
            "bytes": meta.len(),
            "sha256": full_hash,
            "hashAlgorithm": "blake3",
            "totalLines": total_lines,
        });
        if args.offset.is_some() || args.limit.is_some() || truncated {
            metadata["startLine"] = json!(start_line);
            metadata["endLine"] = json!(end_line);
            metadata["truncated"] = json!(truncated);
            if truncated {
                metadata["nextOffset"] = json!(end_line + 1);
            }
        }
        Ok(ToolExecuteResult::text(body, metadata))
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
        let diff = unified_diff(&rel, &original, &updated);
        Ok(ToolExecuteResult::text(
            format!("edited {rel} ({} edits)", args.edits.len()),
            json!({"path": rel, "bytes": updated.len(), "sha256": hash_text(&updated), "diff": diff}),
        ))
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

    async fn run_command(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: RunCommandArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("run_command: {e}")))?;
        if args.program.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "run_command requires a program"));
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
        self.approve_write(
            "run_command",
            &cwd.strip_prefix(&self.root).unwrap_or(&cwd).to_string_lossy(),
            &format!("run {} {}", args.program, args.args.join(" ")),
        )
        .await?;
        let timeout_secs = args.timeout_seconds.unwrap_or(60).clamp(1, 600);
        let mut command = tokio::process::Command::new(&args.program);
        command
            .args(&args.args)
            .current_dir(&cwd)
            .kill_on_drop(true)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", std::env::var_os("HOME").unwrap_or_default())
            .env("CI", "1");
        #[cfg(unix)]
        command.process_group(0);
        let child = command
            .spawn()
            .map_err(|err| ToolFailure::new("COMMAND_FAILED", format!("failed to start {}: {err}", args.program)))?;
        let child_pid = child.id();
        let output = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), child.wait_with_output()).await;
        let (exit_code, stdout, stderr) = match output {
            Ok(Ok(output)) => (
                output.status.code(),
                truncate_output(&String::from_utf8_lossy(&output.stdout)),
                truncate_output(&String::from_utf8_lossy(&output.stderr)),
            ),
            Ok(Err(err)) => {
                return Err(ToolFailure::new("COMMAND_FAILED", format!("failed to run {}: {err}", args.program)))
            }
            Err(_) => {
                // kill the whole process group so build tools cannot leave orphan descendants
                #[cfg(unix)]
                if let Some(pid) = child_pid {
                    let _ = tokio::process::Command::new("kill")
                        .args(["-KILL", &format!("-{pid}")])
                        .status()
                        .await;
                }
                return Err(ToolFailure::new("COMMAND_TIMEOUT", format!("command timed out after {timeout_secs}s")))
            }
        };
        let text = format!("exit_code: {:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}", exit_code);
        Ok(ToolExecuteResult::text(
            text,
            json!({"exit_code": exit_code, "stdout": stdout, "stderr": stderr, "timeout_seconds": timeout_secs}),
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
