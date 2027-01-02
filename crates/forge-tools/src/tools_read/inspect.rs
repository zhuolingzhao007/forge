use super::*;
use crate::helpers::*;

impl ToolGateway {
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
}
