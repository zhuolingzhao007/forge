//! Context Mode tools: keep large tool output out of the model context by indexing it
//! into the workspace-scoped SQLite context store and returning bounded previews/search hits.

use super::*;
use crate::helpers::*;
use forge_store::{ContextChunkRecord, ContextSourceRecord};

pub const CONTEXT_TOOL_NAMES: &[&str] = &[
    "ctx_execute",
    "ctx_batch",
    "ctx_index",
    "ctx_search",
    "ctx_stats",
    "ctx_purge",
];

/// Context tools that only read/index/search (safe for restricted read-only agents and scoped workers).
pub const CONTEXT_READ_TOOL_NAMES: &[&str] = &["ctx_index", "ctx_search", "ctx_stats"];
/// Context tools that execute code or delete index data; require run_command / write capability.
pub const CONTEXT_EXEC_TOOL_NAMES: &[&str] = &["ctx_execute", "ctx_batch", "ctx_purge"];

/// Extends an explicitly resolved session tool list with the Context Mode tools it may use.
/// `allow_exec` requires the session to be allowed to run commands.
pub fn extend_context_tools(tools: &mut Vec<String>, allow_exec: bool) {
    let extra = if allow_exec { CONTEXT_TOOL_NAMES } else { CONTEXT_READ_TOOL_NAMES };
    for name in extra {
        if !tools.iter().any(|existing| existing == name) {
            tools.push((*name).to_string());
        }
    }
}

pub const CONTEXT_MODE_INSTRUCTIONS: &str = "Context Mode is ON. Keep large tool output out of the model context:\n- Use ctx_execute {\"language\":\"shell|python|javascript\",\"code\":\"...\"} to run a small script that prints only what you need; its full output is indexed locally and only a bounded preview returns.\n- Use ctx_index {\"path\":\"...\"} (or {\"text\":\"...\",\"label\":\"...\"}) to index a large file/log/text without returning its content, then ctx_search {\"query\":\"...\"} to query it.\n- Use ctx_batch {\"commands\":[\"...\"],\"queries\":[\"...\"]} to run several shell commands, index all their output and return only matches for your queries.\n- Full-file read_file calls on files over 16 KB are rejected; use ctx_index/ctx_search, ctx_execute, or ranged reads (offset/limit, read_ranges).\n- Large run_command output is indexed automatically; query it with ctx_search instead of re-running the command.\n- Use ctx_stats to see indexed vs returned size, and ctx_purge {\"source\":\"label\"} or {\"all\":true} to clear the index.\n- Use ctx_execute only for reading/processing data; modify source files through edit_file/write_file so hash guards, write scope and the edit journal apply.\n- In scoped team tasks ctx_execute/ctx_batch and ctx_purge are not exposed; use run_command (large output is indexed automatically), ctx_index, ctx_search and ctx_stats.";

pub(crate) const CONTEXT_OUTPUT_CAP: usize = 16_384;
pub(crate) const CONTEXT_READ_CAP_BYTES: u64 = 16_384;
pub(crate) const CONTEXT_COMMAND_PREVIEW_BYTES: usize = 2_000;
const CONTEXT_CHUNK_BYTES: usize = 4_000;
const CONTEXT_RESULT_CAP: usize = 8_000;
const CONTEXT_PREVIEW_BYTES: usize = 6_000;
const CONTEXT_SEARCH_CHUNKS: usize = 6;

#[derive(Deserialize)]
struct CtxExecuteArgs {
    language: String,
    code: String,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    #[serde(default)]
    intent: Option<String>,
}

#[derive(Deserialize)]
struct CtxBatchArgs {
    commands: Vec<String>,
    queries: Vec<String>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

#[derive(Deserialize)]
struct CtxIndexArgs {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct CtxSearchArgs {
    query: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize, Default)]
struct CtxPurgeArgs {
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    all: Option<bool>,
}

fn take_utf8_prefix(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut cut = limit;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    &text[..cut]
}

fn cap_result(mut text: String) -> String {
    if text.len() > CONTEXT_RESULT_CAP {
        truncate_utf8_bytes(&mut text, CONTEXT_RESULT_CAP);
        text.push_str("\n… [truncated; narrow the query or use ctx_search with a label/limit]");
    }
    text
}

/// Splits text into chunks of at most `max_bytes`, keeping line boundaries when possible.
/// Returns `(start_line, chunk_text)` with 1-based line numbers.
fn chunk_text(text: &str, max_bytes: usize) -> Vec<(usize, String)> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut chunks: Vec<(usize, String)> = Vec::new();
    let mut current = String::new();
    let mut current_line = 1usize;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let line_no = index + 1;
        if line.len() > max_bytes {
            if !current.is_empty() {
                chunks.push((current_line, std::mem::take(&mut current)));
            }
            let mut piece = String::new();
            let mut piece_bytes = 0usize;
            for ch in line.chars() {
                let len = ch.len_utf8();
                if piece_bytes > 0 && piece_bytes + len > max_bytes {
                    chunks.push((line_no, std::mem::take(&mut piece)));
                    piece_bytes = 0;
                }
                piece.push(ch);
                piece_bytes += len;
            }
            if !piece.is_empty() {
                chunks.push((line_no, piece));
            }
            current_line = line_no + 1;
            continue;
        }
        if !current.is_empty() && current.len() + line.len() > max_bytes {
            chunks.push((current_line, std::mem::take(&mut current)));
            current_line = line_no;
        } else if current.is_empty() {
            current_line = line_no;
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        chunks.push((current_line, current));
    }
    chunks
}

fn query_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for raw in query.split_whitespace() {
        let term = raw.trim_matches(|c| c == '"' || c == '\'').trim();
        if term.is_empty() {
            continue;
        }
        if !terms.iter().any(|t| t == term) {
            terms.push(term.to_string());
        }
    }
    terms
}

fn chunk_snippet(chunk: &ContextChunkRecord, terms: &[String], max_matches: usize) -> String {
    let lines: Vec<&str> = chunk.content.lines().collect();
    if lines.is_empty() {
        return String::new();
    }
    let lower_terms: Vec<String> = terms.iter().map(|t| t.to_lowercase()).collect();
    let mut hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            let lower = line.to_lowercase();
            lower_terms.iter().any(|term| lower.contains(term))
        })
        .map(|(index, _)| index)
        .collect();
    if hits.is_empty() {
        hits.push(0);
    }
    hits.truncate(max_matches);
    let mut wanted: Vec<usize> = Vec::new();
    for hit in hits {
        let start = hit.saturating_sub(1);
        let end = (hit + 1).min(lines.len().saturating_sub(1));
        for index in start..=end {
            if !wanted.contains(&index) {
                wanted.push(index);
            }
        }
    }
    wanted.sort_unstable();
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for index in wanted {
        if let Some(previous) = prev {
            if index > previous + 1 {
                out.push_str("…\n");
            }
        }
        let line_no = chunk.start_line.max(1) as usize + index;
        out.push_str(&format!("{line_no}: {}\n", lines[index]));
        prev = Some(index);
    }
    out.trim_end().to_string()
}

fn format_chunks(chunks: &[ContextChunkRecord], terms: &[String], max_chunks: usize) -> String {
    let mut out = String::new();
    for chunk in chunks.iter().take(max_chunks) {
        out.push_str(&format!("## {} · line {}\n", chunk.label, chunk.start_line));
        out.push_str(&chunk_snippet(chunk, terms, 4));
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

fn script_invocation(language: &str, code: &str) -> Result<(String, Vec<String>), ToolFailure> {
    let lang = language.trim().to_ascii_lowercase();
    let (program, flag) = match lang.as_str() {
        "shell" | "sh" => ("sh", "-c"),
        "bash" => ("bash", "-c"),
        "zsh" => ("zsh", "-c"),
        "python" | "python3" => ("python3", "-c"),
        "javascript" | "js" | "node" => ("node", "-e"),
        _ => {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                format!("ctx_execute: unsupported language \"{language}\" (use shell, bash, zsh, python, or javascript)"),
            ))
        }
    };
    Ok((program.to_string(), vec![flag.to_string(), code.to_string()]))
}

fn flatten_preview(text: &str, limit: usize) -> String {
    let flat = text.replace(['\n', '\r'], " ");
    truncate_chars(flat.trim(), limit)
}

impl ToolGateway {
    fn context_scope(&self) -> String {
        self.context_scope_path.clone()
    }

    fn context_storage(&self) -> Result<&Arc<Storage>, ToolFailure> {
        self.storage
            .as_ref()
            .ok_or_else(|| ToolFailure::new("STORE_ERROR", "context index unavailable: Forge storage is not attached"))
    }

    /// Indexes text into the workspace context store and returns its source record.
    pub(crate) fn index_context_text(
        &self,
        label: &str,
        kind: &str,
        text: &str,
        returned_bytes: usize,
    ) -> Result<ContextSourceRecord, ToolFailure> {
        let storage = self.context_storage()?;
        let label = if label.trim().is_empty() {
            "context".to_string()
        } else {
            truncate_chars(label.trim(), 160)
        };
        let chunks = chunk_text(text, CONTEXT_CHUNK_BYTES);
        storage
            .insert_context_source(&self.context_scope(), &label, kind, text.len(), returned_bytes, &chunks)
            .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))
    }

    fn context_search(
        &self,
        terms: &[String],
        label: Option<&str>,
        source_ids: Option<&[String]>,
        limit: usize,
    ) -> Result<Vec<ContextChunkRecord>, ToolFailure> {
        self.context_storage()?
            .search_context_chunks(&self.context_scope(), terms, label, source_ids, limit)
            .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))
    }

    pub(crate) fn ctx_index(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CtxIndexArgs =
            serde_json::from_value(args).map_err(|e| ToolFailure::new("INVALID_ARGS", format!("ctx_index: {e}")))?;
        let _ = self.context_storage()?;
        let path = args.path.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let (text, default_label, default_kind) = match (path, args.text) {
            (Some(path), None) => {
                let resolved = self.resolve_existing(&path)?;
                let meta = std::fs::metadata(&resolved).map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
                if meta.is_dir() {
                    return Err(ToolFailure::new("INVALID_ARGS", "ctx_index expects a file path, not a directory"));
                }
                const MAX_INDEX_FILE_BYTES: u64 = 20 * 1024 * 1024;
                if meta.len() > MAX_INDEX_FILE_BYTES {
                    return Err(ToolFailure::new(
                        "TOO_LARGE",
                        format!("file is {} bytes; ctx_index accepts up to {MAX_INDEX_FILE_BYTES} bytes", meta.len()),
                    ));
                }
                let content = read_text(&resolved)?;
                let rel = self.relative(&resolved);
                (content, rel, "file".to_string())
            }
            (None, Some(text)) if !text.trim().is_empty() => (text, "text".to_string(), "text".to_string()),
            (Some(_), Some(_)) => {
                return Err(ToolFailure::new("INVALID_ARGS", "ctx_index accepts either path or text, not both"))
            }
            _ => return Err(ToolFailure::new("INVALID_ARGS", "ctx_index requires path or text")),
        };
        let label = args
            .label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or(default_label);
        let kind = args
            .kind
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .unwrap_or(default_kind);
        let source = self.index_context_text(&label, &kind, &text, 0)?;
        let ack = format!(
            "indexed \"{}\" · {} B · {} chunk(s) (source {}). Use ctx_search {{\"query\":\"...\",\"label\":\"{}\"}} to query it.",
            source.label, source.bytes, source.chunks, source.id, source.label
        );
        let _ = self
            .context_storage()?
            .set_context_returned_bytes(&self.context_scope(), &source.id, ack.len());
        Ok(ToolExecuteResult::text(
            cap_result(ack),
            json!({"sourceId": source.id, "label": source.label, "kind": source.kind, "bytes": source.bytes, "chunks": source.chunks}),
        ))
    }

    pub(crate) fn ctx_search(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CtxSearchArgs =
            serde_json::from_value(args).map_err(|e| ToolFailure::new("INVALID_ARGS", format!("ctx_search: {e}")))?;
        let terms = query_terms(&args.query);
        if terms.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_search requires a non-empty query"));
        }
        let limit = args.limit.unwrap_or(CONTEXT_SEARCH_CHUNKS).clamp(1, 20);
        let label = args.label.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let hits = self.context_search(&terms, label, None, limit)?;
        let raw = if hits.is_empty() {
            format!(
                "no matches for \"{}\"{} in the local context index (scope: {}).",
                args.query,
                label.map(|l| format!(" in label matching \"{l}\"")).unwrap_or_default(),
                self.context_scope()
            )
        } else {
            format!(
                "ctx_search \"{}\" · {} chunk match(es)\n\n{}",
                args.query,
                hits.len(),
                format_chunks(&hits, &terms, limit)
            )
        };
        Ok(ToolExecuteResult::text(
            cap_result(raw),
            json!({"matches": hits.len(), "label": label, "query": args.query}),
        ))
    }

    pub(crate) fn ctx_stats(&self) -> Result<ToolExecuteResult, ToolFailure> {
        let storage = self.context_storage()?;
        let scope = self.context_scope();
        let stats = storage.context_stats(&scope).map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))?;
        let sources = storage
            .list_context_sources(&scope, 100)
            .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))?;
        let saved = (stats.indexed_bytes - stats.returned_bytes).max(0);
        let pct = if stats.indexed_bytes > 0 {
            (saved as f64 * 100.0 / stats.indexed_bytes as f64).round() as i64
        } else {
            0
        };
        let mut text = format!(
            "Context Mode: on\nWorkspace: {scope}\nIndexed: {} source(s) · {} chunk(s) · {} B\nReturned previews: {} B (saved {} B, {}%)\n",
            stats.source_count, stats.chunk_count, stats.indexed_bytes, stats.returned_bytes, saved, pct
        );
        if sources.is_empty() {
            text.push_str("No indexed sources yet. Use ctx_index, ctx_execute or ctx_batch to create one.\n");
        } else {
            text.push_str("Sources (latest first):\n");
            for source in &sources {
                text.push_str(&format!(
                    "- {} · {} · {} B · {} chunk(s) · id {}\n",
                    source.label, source.kind, source.bytes, source.chunks, source.id
                ));
            }
            if stats.source_count as usize > sources.len() {
                text.push_str(&format!(
                    "… {} more (purge or search by label)\n",
                    stats.source_count as usize - sources.len()
                ));
            }
        }
        Ok(ToolExecuteResult::text(
            cap_result(text),
            json!({
                "sourceCount": stats.source_count,
                "chunkCount": stats.chunk_count,
                "indexedBytes": stats.indexed_bytes,
                "returnedBytes": stats.returned_bytes,
                "savedPercent": pct,
            }),
        ))
    }

    pub(crate) async fn ctx_purge(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CtxPurgeArgs =
            serde_json::from_value(args).map_err(|e| ToolFailure::new("INVALID_ARGS", format!("ctx_purge: {e}")))?;
        let all = args.all.unwrap_or(false);
        let source = args.source.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if !all && source.is_none() {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_purge requires source or all=true"));
        }
        let storage = self.context_storage()?;
        let scope = self.context_scope();
        let summary = if all {
            format!("purge all context index sources in {scope}")
        } else {
            format!("purge context source \"{}\" in {scope}", source.unwrap_or(""))
        };
        self.approve_write("ctx_purge", ".", &summary, None).await?;
        let (sources, chunks) = storage
            .purge_context_sources(&scope, source, all)
            .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            format!("ctx_purge: deleted {sources} source(s) and {chunks} chunk(s) in {scope}."),
            json!({"sources": sources, "chunks": chunks}),
        ))
    }

    pub(crate) async fn ctx_execute(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CtxExecuteArgs =
            serde_json::from_value(args).map_err(|e| ToolFailure::new("INVALID_ARGS", format!("ctx_execute: {e}")))?;
        let _ = self.context_storage()?;
        if self.write_scope.is_some() {
            return Err(ToolFailure::new(
                "SCOPE_DENIED",
                "ctx_execute is disabled in scoped team tasks; use run_command, ctx_index or ctx_search instead",
            ));
        }
        if args.code.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_execute requires non-empty code"));
        }
        let (program, prog_args) = script_invocation(&args.language, &args.code)?;
        let timeout_secs = args.timeout_seconds.unwrap_or(60).clamp(1, 600);
        let summary = format!(
            "run {} script ({} bytes): {}",
            args.language,
            args.code.len(),
            flatten_preview(&args.code, 240)
        );
        let outcome = self
            .run_checked_command(
                "ctx_execute",
                program,
                prog_args,
                self.root.clone(),
                timeout_secs,
                session_id,
                ".",
                &summary,
                true,
            )
            .await?;
        let exit_code = outcome.output.exit_code;
        let duration_ms = outcome.output.duration_ms;
        let has_output = !outcome.output.stdout.is_empty() || !outcome.output.stderr.is_empty();
        let combined = format!(
            "--- stdout ---\n{}\n--- stderr ---\n{}",
            outcome.output.stdout, outcome.output.stderr
        );
        let label = match args.intent.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(intent) => format!("ctx_execute: {}", truncate_chars(intent, 80)),
            None => {
                let first = args.code.lines().find(|line| !line.trim().is_empty()).unwrap_or("script");
                format!("ctx_execute: {} · {}", args.language, truncate_chars(first.trim(), 60))
            }
        };
        let (body, source) = if has_output {
            let preview = take_utf8_prefix(&combined, CONTEXT_PREVIEW_BYTES).to_string();
            let source = self.index_context_text(&label, "script", &combined, 0)?;
            let mut body = preview.clone();
            if combined.len() > preview.len() {
                body.push_str(&format!(
                    "\n\n[context-mode] output {} B indexed as \"{}\" (source {}, {} chunk(s)); only the first {} B are shown. Use ctx_search to query the rest.",
                    source.bytes, source.label, source.id, source.chunks, preview.len()
                ));
            }
            let _ = self
                .context_storage()?
                .set_context_returned_bytes(&self.context_scope(), &source.id, body.len());
            (body, Some(source))
        } else {
            ("(no output)".to_string(), None)
        };
        let text = format!(
            "exit {} · {} B\n{}",
            exit_code.map(|code| code.to_string()).unwrap_or_else(|| "?".into()),
            combined.len(),
            body
        );
        let metadata = match source {
            Some(source) => json!({
                "exit_code": exit_code,
                "duration_ms": duration_ms,
                "timeout_seconds": outcome.timeout_secs,
                "context": {"sourceId": source.id, "label": source.label, "chunks": source.chunks, "bytes": source.bytes},
            }),
            None => json!({"exit_code": exit_code, "duration_ms": duration_ms, "timeout_seconds": outcome.timeout_secs}),
        };
        Ok(ToolExecuteResult::text(cap_result(text), metadata))
    }

    pub(crate) async fn ctx_batch(&self, args: Value, session_id: &str) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CtxBatchArgs =
            serde_json::from_value(args).map_err(|e| ToolFailure::new("INVALID_ARGS", format!("ctx_batch: {e}")))?;
        let _ = self.context_storage()?;
        if self.write_scope.is_some() {
            return Err(ToolFailure::new(
                "SCOPE_DENIED",
                "ctx_batch is disabled in scoped team tasks; use run_command, ctx_index or ctx_search instead",
            ));
        }
        let commands: Vec<String> = args
            .commands
            .into_iter()
            .map(|command| command.trim().to_string())
            .filter(|command| !command.is_empty())
            .collect();
        if commands.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_batch requires at least one command"));
        }
        if commands.len() > 12 {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_batch accepts at most 12 commands"));
        }
        let queries: Vec<String> = args
            .queries
            .into_iter()
            .map(|query| query.trim().to_string())
            .filter(|query| !query.is_empty())
            .collect();
        if queries.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_batch requires at least one query"));
        }
        if queries.len() > 12 {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_batch accepts at most 12 queries"));
        }
        if queries.iter().any(|query| query_terms(query).is_empty()) {
            return Err(ToolFailure::new("INVALID_ARGS", "ctx_batch queries must contain search terms"));
        }
        let timeout_secs = args.timeout_seconds.unwrap_or(60).clamp(1, 600);
        let total_bytes: usize = commands.iter().map(|command| command.len()).sum();
        let command_preview = commands
            .iter()
            .enumerate()
            .map(|(index, command)| format!("[{}] {}", index + 1, command.replace(['\n', '\r'], " ")))
            .collect::<Vec<_>>()
            .join(" ⏎ ");
        let summary = format!(
            "run {} shell command(s) ({} bytes): {}",
            commands.len(),
            total_bytes,
            truncate_chars(&command_preview, 240)
        );
        self.approve_write("ctx_batch", ".", &summary, None).await?;

        let mut sources: Vec<ContextSourceRecord> = Vec::new();
        let mut exit_summary: Vec<Value> = Vec::new();
        let mut failures: Vec<Value> = Vec::new();
        let mut output_bytes = 0usize;
        for (index, command) in commands.iter().enumerate() {
            let label = format!("ctx_batch[{}]: {}", index + 1, truncate_chars(command, 70));
            match self
                .run_checked_command(
                    "ctx_batch",
                    "sh".into(),
                    vec!["-c".into(), command.clone()],
                    self.root.clone(),
                    timeout_secs,
                    session_id,
                    ".",
                    "",
                    false,
                )
                .await
            {
                Ok(outcome) => {
                    let code = outcome.output.exit_code;
                    exit_summary.push(json!(code));
                    let bytes = outcome.output.stdout.len() + outcome.output.stderr.len();
                    output_bytes += bytes;
                    let body = format!(
                        "--- stdout ---\n{}\n--- stderr ---\n{}",
                        outcome.output.stdout, outcome.output.stderr
                    );
                    if code != Some(0) {
                        failures.push(json!({"index": index + 1, "exitCode": code, "label": label}));
                    }
                    if bytes > 0 || code != Some(0) {
                        let source = self.index_context_text(&label, "command", &body, 0)?;
                        sources.push(source);
                    }
                }
                Err(err) => {
                    if matches!(
                        err.code,
                        "SCOPE_DENIED" | "INVALID_ARGS" | "PERMISSION_DENIED" | "APPROVAL_DENIED" | "STORE_ERROR" | "RESOURCE_ERROR"
                    ) {
                        return Err(err);
                    }
                    exit_summary.push(Value::Null);
                    failures.push(json!({"index": index + 1, "label": label, "error": format!("{}: {}", err.code, err.message)}));
                    let body = format!("error: {}: {}", err.code, err.message);
                    let source = self.index_context_text(&label, "command", &body, 0)?;
                    sources.push(source);
                }
            }
        }
        let source_ids: Vec<String> = sources.iter().map(|source| source.id.clone()).collect();
        let mut sections: Vec<String> = Vec::new();
        for query in &queries {
            let terms = query_terms(query);
            let hits = if source_ids.is_empty() {
                Vec::new()
            } else {
                self.context_search(&terms, None, Some(&source_ids), 4)?
            };
            let section = if hits.is_empty() {
                format!("## {query}\n(no matches)")
            } else {
                format!("## {query}\n{}", format_chunks(&hits, &terms, 4))
            };
            sections.push(section);
        }
        let mut header = format!(
            "ran {} command(s) · output {} B indexed in {} source(s)",
            commands.len(),
            output_bytes,
            sources.len()
        );
        if !failures.is_empty() {
            header.push_str(&format!(" · {} non-zero/failed", failures.len()));
        }
        if !failures.is_empty() {
            header.push_str("\nfailures:");
            for failure in &failures {
                let index = failure["index"].as_u64().unwrap_or(0);
                if let Some(err) = failure["error"].as_str() {
                    header.push_str(&format!("\n- command {index}: {err}"));
                } else if let Some(code) = failure["exitCode"].as_i64() {
                    header.push_str(&format!("\n- command {index}: exit {code}"));
                } else {
                    header.push_str(&format!("\n- command {index}: terminated without exit code"));
                }
            }
        }
        let body = cap_result(format!("{header}\n\n{}", sections.join("\n\n")));
        if let Some(first) = sources.first() {
            let _ = self
                .context_storage()?
                .set_context_returned_bytes(&self.context_scope(), &first.id, body.len());
        }
        let context_sources: Vec<Value> = sources
            .iter()
            .map(|source| json!({"sourceId": source.id, "label": source.label, "chunks": source.chunks, "bytes": source.bytes}))
            .collect();
        let metadata = json!({
            "commands": commands.len(),
            "exitCodes": exit_summary,
            "failures": failures,
            "queries": queries.len(),
            "outputBytes": output_bytes,
            "context": {"sources": context_sources},
        });
        Ok(ToolExecuteResult::text(body, metadata))
    }
}
