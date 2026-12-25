use super::*;
use crate::helpers::*;

impl ToolGateway {
    pub(crate) fn read_file(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        let args: ReadArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_file: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new(
                "TOO_LARGE",
                format!("file exceeds {MAX_READ_BYTES} bytes"),
            ));
        }
        if self.context_mode
            && args.offset.is_none()
            && args.limit.is_none()
            && meta.len() > crate::tools_context::CONTEXT_READ_CAP_BYTES
        {
            let rel = self.relative(&resolved);
            let exec_hint = if self.write_scope.is_some() {
                ""
            } else {
                ", or ctx_execute to extract only what you need"
            };
            return Err(ToolFailure::new(
                "CONTEXT_MODE",
                format!(
                    "Context Mode: {rel} is {} bytes (over the {} B full-read cap). Use ctx_index {{\"path\":\"{rel}\"}} then ctx_search{exec_hint}; read_ranges or read_file with offset/limit is still allowed.",
                    meta.len(),
                    crate::tools_context::CONTEXT_READ_CAP_BYTES
                ),
            ));
        }
        let text = read_text(&resolved)?;
        let rel = self.relative(&resolved);
        let full_hash = hash_text(&text);
        let slice = slice_text(
            &text,
            args.offset,
            args.limit,
            DEFAULT_READ_LINES,
            self.max_read_chars,
        );
        let mut metadata = slice_metadata(
            &rel,
            meta.len(),
            &full_hash,
            &slice,
            args.offset,
            args.limit,
            self.max_read_chars,
        );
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

    pub(crate) fn read_seen(&self, key: &str, hash: &str) -> bool {
        self.read_ledger
            .lock()
            .ok()
            .and_then(|map| map.get(key).map(|h| h == hash))
            .unwrap_or(false)
    }

    pub(crate) fn remember_read(&self, key: String, hash: &str) {
        if let Ok(mut map) = self.read_ledger.lock() {
            if map.len() > 4096 {
                map.clear();
            }
            map.insert(key, hash.to_string());
        }
    }

    /// Drop cached read-dedup entries for a session (e.g. after context compaction).
    pub fn clear_read_ledger(&self, session_id: &str) {
        if let Ok(mut map) = self.read_ledger.lock() {
            let prefix = format!("{session_id}|");
            map.retain(|k, _| !k.starts_with(&prefix));
        }
    }

    pub(crate) fn inspect_file(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_INSPECT_BYTES: u64 = 10_000_000;
        let args: PathArg = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("inspect_file: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.is_dir() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "inspect_file expects a file, not a directory",
            ));
        }
        if meta.len() > MAX_INSPECT_BYTES {
            return Err(ToolFailure::new(
                "TOO_LARGE",
                format!("file exceeds {MAX_INSPECT_BYTES} bytes"),
            ));
        }
        let bytes =
            std::fs::read(&resolved).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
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
                    symbols = obj
                        .keys()
                        .take(20)
                        .map(|k| json!({"name": k, "kind": "key", "line": 1}))
                        .collect();
                } else if let Some(arr) = value.as_array() {
                    symbols = vec![
                        json!({"name": format!("[{} items]", arr.len()), "kind": "array", "line": 1}),
                    ];
                }
            }
        }
        let ext = std::path::Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let suggestion = if minified && matches!(ext, "json" | "jsonl" | "geojson") {
            "query_json"
        } else if matches!(
            language,
            Some(
                "rust"
                    | "typescript"
                    | "javascript"
                    | "swift"
                    | "python"
                    | "go"
                    | "kotlin"
                    | "java"
            )
        ) {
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

    pub(crate) fn read_files(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_FILES: usize = 10;
        const PER_FILE_MAX_LINES: usize = 200;
        const PER_FILE_MAX_CHARS: usize = 8000;
        const TOTAL_MAX_CHARS: usize = 32_000;
        let args: ReadFilesArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_files: {e}")))?;
        if args.paths.is_empty() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "read_files requires at least one path",
            ));
        }
        if args.paths.len() > MAX_FILES {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                format!("read_files accepts at most {MAX_FILES} paths"),
            ));
        }
        let mut sections = Vec::new();
        let mut files_meta = Vec::new();
        let mut used_chars = 0usize;
        let mut body_truncated = false;
        for item in &args.paths {
            let outcome: Result<(String, Value), ToolFailure> = (|| {
                let resolved = self.resolve_existing(&item.path)?;
                let meta = std::fs::metadata(&resolved)
                    .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
                if meta.len() > MAX_READ_BYTES {
                    return Err(ToolFailure::new(
                        "TOO_LARGE",
                        format!("{} exceeds {MAX_READ_BYTES} bytes", item.path),
                    ));
                }
                let text = read_text(&resolved)?;
                let rel = self.relative(&resolved);
                let hash = hash_text(&text);
                let slice = slice_text(
                    &text,
                    item.offset,
                    item.limit,
                    PER_FILE_MAX_LINES,
                    PER_FILE_MAX_CHARS,
                );
                let mut m = slice_metadata(
                    &rel,
                    meta.len(),
                    &hash,
                    &slice,
                    item.offset,
                    item.limit,
                    PER_FILE_MAX_CHARS,
                );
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
                    sections.push(format!(
                        "=== {} ===\n{}",
                        m["path"].as_str().unwrap_or(&item.path),
                        section_body
                    ));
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

    pub(crate) fn read_ranges(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_RANGES: usize = 20;
        const PER_RANGE_CHARS: usize = 12_000;
        const TOTAL_MAX_CHARS: usize = 32_000;
        let args: ReadRangesArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_ranges: {e}")))?;
        if args.ranges.is_empty() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "read_ranges requires at least one range",
            ));
        }
        if args.ranges.len() > MAX_RANGES {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                format!("read_ranges accepts at most {MAX_RANGES} ranges"),
            ));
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
                let meta = std::fs::metadata(&resolved)
                    .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
                if meta.len() > MAX_READ_BYTES {
                    return Err(ToolFailure::new(
                        "TOO_LARGE",
                        format!("{} exceeds {MAX_READ_BYTES} bytes", item.path),
                    ));
                }
                let text = read_text(&resolved)?;
                let rel = self.relative(&resolved);
                let hash = hash_text(&text);
                let lines: Vec<&str> = text.lines().collect();
                let start = item.start_line;
                let end = item.end_line.min(lines.len());
                let limit = end.saturating_sub(start) + 1;
                let slice =
                    slice_text(&text, Some(start), Some(limit), usize::MAX, PER_RANGE_CHARS);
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
                Err(failure) => {
                    ranges_meta.push(json!({"path": item.path, "error": failure.message}))
                }
            }
        }
        Ok(ToolExecuteResult::text(
            sections.join("\n\n"),
            json!({"ranges": ranges_meta, "count": ranges_meta.len(), "truncated": body_truncated}),
        ))
    }

    pub(crate) fn query_json(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: QueryJsonArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("query_json: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > 20_000_000 {
            return Err(ToolFailure::new(
                "TOO_LARGE",
                "query_json supports files up to 20MB",
            ));
        }
        let text = read_text(&resolved)?;
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            ToolFailure::new(
                "INVALID_JSON",
                format!("{} is not valid JSON: {e}", args.path),
            )
        })?;
        let rel = self.relative(&resolved);
        let limit = args.limit.unwrap_or(20).clamp(1, 100);
        if let Some(pointer) = args.pointer.as_deref() {
            let Some(found) = value.pointer(pointer) else {
                return Err(ToolFailure::new(
                    "NOT_FOUND",
                    format!("JSON pointer {pointer} not found in {rel}"),
                ));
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
                summary["firstItems"] = json!(items
                    .iter()
                    .take(5)
                    .map(|v| json_preview(v, 160))
                    .collect::<Vec<_>>());
            }
            other => summary["value"] = json!(json_preview(other, 400)),
        }
        let mut matches = Vec::new();
        let mut truncated = false;
        if let Some(query) = args.query.as_deref().filter(|q| !q.trim().is_empty()) {
            collect_json_matches(
                &value,
                "",
                &query.to_lowercase(),
                &mut matches,
                limit,
                &mut truncated,
            );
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

    pub(crate) fn get_file_outline(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: OutlineArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("get_file_outline: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new(
                "TOO_LARGE",
                format!("file exceeds {MAX_READ_BYTES} bytes"),
            ));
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
        let body = if body.is_empty() {
            "(no top-level symbols detected)".to_string()
        } else {
            body
        };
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

    pub(crate) fn read_symbols(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        const MAX_LINES_PER_SYMBOL: usize = 400;
        const MAX_CHARS_PER_SYMBOL: usize = 12_000;
        let args: ReadSymbolsArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("read_symbols: {e}")))?;
        if args.symbols.is_empty() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "read_symbols requires at least one symbol name",
            ));
        }
        let resolved = self.resolve_existing(&args.path)?;
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new(
                "TOO_LARGE",
                format!("file exceeds {MAX_READ_BYTES} bytes"),
            ));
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
            for (idx, line) in lines
                .iter()
                .enumerate()
                .skip(start - 1)
                .take(end.saturating_sub(start) + 1)
            {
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
            sections.push(format!(
                "=== {} ({}, lines {}-{}) ===\n{}",
                symbol.name,
                symbol.kind,
                start,
                actual_end,
                rendered.trim_end()
            ));
            found_meta.push(json!({"name": symbol.name, "kind": symbol.kind, "startLine": start, "endLine": actual_end, "truncated": truncated}));
        }
        if found_meta.is_empty() {
            let known: Vec<&str> = symbols.iter().take(30).map(|s| s.name.as_str()).collect();
            return Err(ToolFailure::new(
                "NOT_FOUND",
                format!(
                    "no requested symbol found in {rel} ({}); known symbols: {}",
                    args.symbols.join(", "),
                    if known.is_empty() {
                        "(none)".to_string()
                    } else {
                        known.join(", ")
                    }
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

    pub(crate) fn get_public_api(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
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
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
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
        let body = if out.is_empty() {
            "(no public declarations found)".to_string()
        } else {
            out.join("\n\n")
        };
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

    pub(crate) fn read_reference(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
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
            let body = format!(
                "reference {} ({})\n{}",
                args.id,
                resolved.display(),
                entries.join("\n")
            );
            return Ok(ToolExecuteResult::text(
                body,
                json!({"reference": args.id, "path": label, "directory": true, "count": entries.len(), "truncated": entries.len() >= 500}),
            ));
        }
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| ToolFailure::new("NOT_FOUND", e.to_string()))?;
        if meta.len() > MAX_READ_BYTES {
            return Err(ToolFailure::new(
                "TOO_LARGE",
                format!("reference file exceeds {MAX_READ_BYTES} bytes; read a smaller path"),
            ));
        }
        let text = read_text(&resolved)?;
        let hash = hash_text(&text);
        let slice = slice_text(
            &text,
            args.offset,
            args.limit,
            DEFAULT_READ_LINES,
            MAX_READ_CHARS,
        );
        let mut metadata = slice_metadata(
            &label,
            meta.len(),
            &hash,
            &slice,
            args.offset,
            args.limit,
            MAX_READ_CHARS,
        );
        metadata["reference"] = json!(args.id);
        metadata["readOnly"] = json!(true);
        let key = format!(
            "{session_id}|read_reference|{}|{}|{:?}|{:?}",
            args.id, label, args.offset, args.limit
        );
        if self.read_seen(&key, &hash) {
            metadata["deduplicated"] = json!(true);
            return Ok(ToolExecuteResult::text(
                format!(
                    "[unchanged read] reference {}/{} lines {}-{} already read (sha256: {hash})",
                    args.id, label, slice.start_line, slice.end_line
                ),
                metadata,
            ));
        }
        self.remember_read(key, &hash);
        Ok(ToolExecuteResult::text(slice.body, metadata))
    }

    pub(crate) fn list_files(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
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

    pub(crate) fn search_code(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: SearchArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("search_code: {e}")))?;
        if args.query.is_empty() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "search_code requires a non-empty query",
            ));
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
            let Ok(meta) = std::fs::metadata(&full) else {
                continue;
            };
            if meta.len() > MAX_READ_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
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
}
