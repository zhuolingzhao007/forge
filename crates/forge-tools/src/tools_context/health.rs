//! Context Mode state recovery (`ctx_resume`), health check (`ctx_doctor`) and the network-dump guard.

use super::*;

impl ToolGateway {
    /// Returns a bounded Context Mode state block, or one indexed source's full text when `source`/`seq` is given.
    pub(crate) fn ctx_resume(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CtxResumeArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("ctx_resume: {e}")))?;
        let storage = self.context_storage()?;
        let scope = self.context_scope();
        let key = args
            .source
            .or(args.seq)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(key) = key {
            let found = storage
                .get_context_source(&scope, &key)
                .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))?;
            let Some((source, chunks)) = found else {
                return Ok(ToolExecuteResult::text(
                    format!("ctx_resume: no indexed source matching \"{key}\" in {scope}."),
                    json!({"found": false, "source": key}),
                ));
            };
            let mut body = format!(
                "ctx_resume: {} · {} · {} B · {} chunk(s) · id {}\n",
                source.label, source.kind, source.bytes, source.chunks, source.id
            );
            for chunk in &chunks {
                body.push_str(&format!(
                    "\n## {} · line {}\n{}",
                    chunk.label, chunk.start_line, chunk.content
                ));
            }
            let text = cap_result(body);
            let _ = storage.set_context_returned_bytes(&scope, &source.id, text.len());
            return Ok(ToolExecuteResult::text(
                text,
                json!({"found": true, "sourceId": source.id, "label": source.label, "chunks": chunks.len()}),
            ));
        }
        let stats = storage
            .context_stats(&scope)
            .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))?;
        let sources = storage
            .list_context_sources(&scope, 12)
            .map_err(|e| ToolFailure::new("STORE_ERROR", e.to_string()))?;
        let saved = (stats.indexed_bytes - stats.returned_bytes).max(0);
        let pct = if stats.indexed_bytes > 0 {
            (saved as f64 * 100.0 / stats.indexed_bytes as f64).round() as i64
        } else {
            0
        };
        const STATE_BUDGET: usize = 2_048;
        let footer = "more: ctx_resume {\"source\":\"<id or label>\"} reads a source; ctx_search {\"query\":\"...\"} searches.\n</context_mode_state>";
        let mut block = format!(
            "<context_mode_state scope=\"{scope}\" sources=\"{}\" chunks=\"{}\" indexed=\"{}\" saved=\"{pct}%\">\n",
            stats.source_count, stats.chunk_count, stats.indexed_bytes
        );
        let mut listed = 0usize;
        for source in &sources {
            let line = format!(
                "- {} · {} · {} B · {} chunk(s) · id {}\n",
                source.label, source.kind, source.bytes, source.chunks, source.id
            );
            let remaining = stats.source_count as usize - listed - 1;
            let reserve = if remaining > 0 { 48 } else { 0 };
            if block.len() + line.len() + footer.len() + reserve > STATE_BUDGET {
                break;
            }
            block.push_str(&line);
            listed += 1;
        }
        if stats.source_count as usize > listed {
            block.push_str(&format!(
                "… {} more sources (ctx_search or ctx_purge)\n",
                stats.source_count as usize - listed
            ));
        }
        block.push_str(footer);
        Ok(ToolExecuteResult::text(
            block,
            json!({
                "sources": stats.source_count,
                "chunks": stats.chunk_count,
                "indexedBytes": stats.indexed_bytes,
                "savedPercent": pct,
            }),
        ))
    }

    /// Health check for Context Mode: storage attachment, FTS5 index integrity and index stats.
    pub(crate) fn ctx_doctor(&self) -> Result<ToolExecuteResult, ToolFailure> {
        let mut lines: Vec<String> = Vec::new();
        let mut failures = 0usize;
        if self.plugins.is_enabled("context-mode") {
            lines.push("Context Mode: PASS — enabled for this session".to_string());
        } else {
            failures += 1;
            lines.push("Context Mode: FAIL — disabled for this session".to_string());
        }
        match &self.storage {
            Some(storage) => {
                let scope = self.context_scope();
                lines.push(format!("Storage: PASS — SQLite attached (scope: {scope})"));
                if std::path::Path::new(&scope).exists() {
                    lines.push(format!("Workspace: PASS — {scope}"));
                } else {
                    lines.push(format!("Workspace: WARN — {scope} not found on disk"));
                }
                match storage.context_index_health(&scope) {
                    Ok(health) => {
                        lines.push(format!(
                            "Index: {} source(s) · {} chunk(s) · {} B indexed · {} B returned",
                            health.source_count,
                            health.chunk_count,
                            health.indexed_bytes,
                            health.returned_bytes
                        ));
                        if health.word_index_ok {
                            lines.push(format!(
                                "FTS5 word index: PASS — {} rows",
                                health.word_index_rows
                            ));
                        } else {
                            failures += 1;
                            lines.push(format!(
                                "FTS5 word index: FAIL — {} rows vs {} chunks; purge or re-index sources",
                                health.word_index_rows, health.chunk_count
                            ));
                        }
                        if health.trigram_index_ok {
                            lines.push(format!(
                                "FTS5 trigram index: PASS — {} rows",
                                health.trigram_index_rows
                            ));
                        } else {
                            failures += 1;
                            lines.push(format!(
                                "FTS5 trigram index: FAIL — {} rows vs {} chunks; purge or re-index sources",
                                health.trigram_index_rows, health.chunk_count
                            ));
                        }
                    }
                    Err(err) => {
                        failures += 1;
                        lines.push(format!("Index: FAIL — {err}"));
                    }
                }
            }
            None => {
                failures += 1;
                lines.push("Storage: FAIL — Forge storage is not attached".to_string());
            }
        }
        lines.push(format!(
            "Overall: {}",
            if failures == 0 { "PASS" } else { "FAIL" }
        ));
        Ok(ToolExecuteResult::text(
            cap_result(lines.join("\n")),
            json!({"ok": failures == 0, "failures": failures}),
        ))
    }
}

/// Returns a Context Mode denial hint when a shell command would dump a network response to stdout.
/// File downloads (`curl -o`, `wget -O file`) are allowed; stdout dumps should go through ctx_index/ctx_execute.
pub(crate) fn context_mode_network_hint(program: &str, args: &[String]) -> Option<String> {
    let name = std::path::Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(program)
        .to_ascii_lowercase();
    let is_curl = name == "curl";
    let is_wget = name == "wget";
    if !is_curl && !is_wget {
        return None;
    }
    let mut writes_file = false;
    for (index, arg) in args.iter().enumerate() {
        if is_curl {
            if matches!(
                arg.as_str(),
                "-o" | "--output" | "-O" | "--remote-name" | "-T" | "--upload-file"
            ) || arg.starts_with("--output=")
                || arg.starts_with("--output-dir")
            {
                writes_file = true;
            }
        } else if arg == "-O" || arg == "--output-document" {
            let target = args.get(index + 1).map(String::as_str).unwrap_or("");
            if !target.is_empty() && target != "-" {
                writes_file = true;
            }
        } else if let Some(target) = arg.strip_prefix("--output-document=") {
            if !target.is_empty() && target != "-" {
                writes_file = true;
            }
        } else if let Some(target) = arg.strip_prefix("-O") {
            if !target.is_empty() && target != "-" {
                writes_file = true;
            }
        }
    }
    if writes_file {
        return None;
    }
    let tool = if is_curl { "curl" } else { "wget" };
    Some(format!(
        "Context Mode: running {tool} to stdout would put the response directly into context. Use ctx_index {{\"url\":\"https://...\"}} to index the page and query it with ctx_search, or ctx_execute to fetch and print only what you need."
    ))
}
