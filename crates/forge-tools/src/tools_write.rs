use super::*;
use crate::helpers::*;

impl ToolGateway {
    fn path_write_lock(&self, rel: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self
            .file_write_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.entry(rel.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    pub(crate) async fn approve_write(
        &self,
        tool: &str,
        path: &str,
        summary: &str,
        detail: Option<String>,
    ) -> Result<(), ToolFailure> {
        if let Some(guard) = &self.write_guard {
            guard
                .check_write(tool, path)
                .map_err(|reason| ToolFailure::new("WRITE_BLOCKED", reason))?;
        }
        if matches!(&self.policy, WritePolicy::Ask(_))
            && tool != "run_command"
            && !path.is_empty()
            && self.action_allowlisted(tool, path)
        {
            return Ok(());
        }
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
                    detail,
                };
                if gate.approve(&request).await {
                    Ok(())
                } else {
                    Err(ToolFailure::new(
                        "APPROVAL_DENIED",
                        format!("user rejected {tool} on {path}"),
                    ))
                }
            }
        }
    }

    pub(crate) async fn write_file(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        let args: WriteArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("write_file: {e}")))?;
        let resolved = self.resolve_for_write(&args.path)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        let file_lock = self.path_write_lock(&rel);
        let _file_guard = file_lock.lock().await;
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
        let preview_diff = unified_diff(&rel, current.as_deref().unwrap_or(""), &args.content);
        self.approve_write(
            "write_file",
            &rel,
            &format!("写入文件 {} ({} bytes)", rel, args.content.len()),
            Some(truncate_chars(&preview_diff, 30000)),
        )
        .await?;
        if let Some(parent) = resolved.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        }
        let after_hash = hash_text(&args.content);
        self.checkpoint_before_write(&rel, "write_file");
        let intent = self.begin_edit_intent(
            "write_file",
            &rel,
            current.as_deref(),
            &after_hash,
            session_id,
        );
        std::fs::write(&resolved, &args.content)
            .map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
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

    pub(crate) async fn edit_file(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        let args: EditArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("edit_file: {e}")))?;
        if args.edits.is_empty() {
            return Err(ToolFailure::new(
                "INVALID_ARGS",
                "edit_file requires at least one edit",
            ));
        }
        let resolved = self.resolve_existing(&args.path)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        let file_lock = self.path_write_lock(&rel);
        let _file_guard = file_lock.lock().await;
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
                return Err(ToolFailure::new(
                    "INVALID_ARGS",
                    format!("edit {index} has empty old_text"),
                ));
            }
            let Some(pos) = updated.find(&edit.old_text) else {
                return Err(ToolFailure::new(
                    "EDIT_NOT_FOUND",
                    format!("edit {index} did not match any text in {rel}; no edits were applied"),
                ));
            };
            updated.replace_range(pos..pos + edit.old_text.len(), &edit.new_text);
        }
        let preview_diff = unified_diff(&rel, &original, &updated);
        self.approve_write(
            "edit_file",
            &rel,
            &format!("修改文件 {} ({} 处编辑)", rel, args.edits.len()),
            Some(truncate_chars(&preview_diff, 30000)),
        )
        .await?;
        let after_hash = hash_text(&updated);
        self.checkpoint_before_write(&rel, "edit_file");
        let intent =
            self.begin_edit_intent("edit_file", &rel, Some(&original), &after_hash, session_id);
        std::fs::write(&resolved, &updated)
            .map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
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

    pub(crate) async fn replace_symbol_body(
        &self,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        let args: ReplaceSymbolBodyArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("replace_symbol_body: {e}")))?;
        let resolved = self.resolve_existing(&args.path)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        let file_lock = self.path_write_lock(&rel);
        let _file_guard = file_lock.lock().await;
        let original = read_text(&resolved)?;
        if hash_text(&original) != args.expected_hash {
            return Err(ToolFailure::new(
                "EDIT_CONFLICT",
                format!("{rel} changed since it was read (hash mismatch); re-read the file and use its sha256 metadata value (BLAKE3) as expected_hash"),
            ));
        }
        let (updated, symbol) =
            forge_codegraph::replace_symbol_body_text(&rel, &original, &args.symbol, &args.body)
                .map_err(|e| {
                    let message = e.to_string();
                    let code = if message.contains("symbol not found") {
                        "SYMBOL_NOT_FOUND"
                    } else {
                        "INVALID_ARGS"
                    };
                    ToolFailure::new(code, format!("replace_symbol_body: {message}"))
                })?;
        let preview_diff = unified_diff(&rel, &original, &updated);
        self.approve_write(
            "replace_symbol_body",
            &rel,
            &format!("替换符号 {} 函数体 ({})", rel, symbol.name),
            Some(truncate_chars(&preview_diff, 30000)),
        )
        .await?;
        let after_hash = hash_text(&updated);
        self.checkpoint_before_write(&rel, "replace_symbol_body");
        let intent = self.begin_edit_intent(
            "replace_symbol_body",
            &rel,
            Some(&original),
            &after_hash,
            session_id,
        );
        std::fs::write(&resolved, &updated)
            .map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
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

    /// Records the pre-edit state of `rel`: a run-start backup once per file for
    /// undo/review, plus a per-write step entry for multi-step rollback.
    pub(crate) fn checkpoint_before_write(&self, rel: &str, tool: &str) {
        let (Some(base), Some(run_id)) = (&self.checkpoint_dir, &self.run_id) else {
            return;
        };
        let run_dir = base.join(run_id.as_str());
        let Ok(_guard) = self.checkpoint_history_lock.lock() else {
            return;
        };
        let is_first = match self.checkpoint_paths.lock() {
            Ok(mut seen) => seen.insert(rel.to_string()),
            Err(_) => false,
        };
        if std::fs::create_dir_all(&run_dir).is_err() {
            return;
        }
        let source = self.root.join(rel);
        let existed = source.exists();
        if is_first {
            let manifest_path = run_dir.join("manifest.json");
            let mut entries: Vec<Value> = std::fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok())
                .unwrap_or_default();
            entries.push(json!({"path": rel, "existed": existed}));
            if let Ok(text) = serde_json::to_string_pretty(&entries) {
                let _ = std::fs::write(&manifest_path, text);
            }
            if existed {
                let backup = run_dir.join("files").join(rel);
                if let Some(parent) = backup.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::copy(&source, &backup);
            }
        }
        let history_path = run_dir.join("history.json");
        let mut history: Vec<Value> = std::fs::read_to_string(&history_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok())
            .unwrap_or_default();
        let step = history
            .iter()
            .filter_map(|e| e.get("step").and_then(|v| v.as_u64()))
            .max()
            .unwrap_or(0)
            + 1;
        if existed {
            let history_dir = run_dir.join("history");
            if std::fs::create_dir_all(&history_dir).is_err() {
                return;
            }
            if std::fs::copy(&source, history_dir.join(format!("{step}.bak"))).is_err() {
                return;
            }
        }
        history.push(json!({"step": step, "path": rel, "existed": existed, "tool": tool}));
        if let Ok(text) = serde_json::to_string_pretty(&history) {
            let _ = std::fs::write(&history_path, text);
        }
    }

    pub(crate) fn ensure_not_reference(&self, resolved: &Path) -> Result<(), ToolFailure> {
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

    pub(crate) fn ensure_write_scope(&self, rel: &str) -> Result<(), ToolFailure> {
        if let Some(patterns) = &self.write_scope {
            if patterns.is_empty()
                || !patterns
                    .iter()
                    .any(|p| forge_domain::paths::path_matches(p, rel))
            {
                return Err(ToolFailure::new(
                    "SCOPE_DENIED",
                    format!("{rel} is outside this task's write scope"),
                ));
            }
        }
        Ok(())
    }
}
