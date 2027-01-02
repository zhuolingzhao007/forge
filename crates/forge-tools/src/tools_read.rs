mod inspect;
mod symbols;

use super::*;
use crate::helpers::*;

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
        if args.offset.is_none() && args.limit.is_none() {
            let rel = self.relative(&resolved);
            if let Some(failure) =
                self.plugins
                    .full_read_rejection(&rel, meta.len(), self.write_scope.is_none())
            {
                return Err(failure);
            }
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
