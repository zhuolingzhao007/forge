use super::*;
use crate::helpers::*;

impl ToolGateway {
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
}
