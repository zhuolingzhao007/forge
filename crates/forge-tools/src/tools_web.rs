//! Web search and screenshot verification tools.

use super::*;
use crate::helpers::*;
use forge_protocol::tools::ToolContent;
use std::time::Duration;

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 63) as usize] as char } else { '=' });
    }
    out
}

fn parse_png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn push_topic(out: &mut Vec<Value>, item: &Value, limit: usize) {
    if out.len() >= limit {
        return;
    }
    if let Some(topics) = item.get("Topics").and_then(|v| v.as_array()) {
        for topic in topics {
            push_topic(out, topic, limit);
            if out.len() >= limit {
                break;
            }
        }
        return;
    }
    let text = item.get("Text").and_then(|v| v.as_str()).unwrap_or("").trim();
    let url = item.get("FirstURL").and_then(|v| v.as_str()).unwrap_or("").trim();
    if !text.is_empty() && !url.is_empty() {
        out.push(json!({"title": text.split(" - ").next().unwrap_or(text), "url": url, "snippet": text}));
    }
}

fn parse_duckduckgo(value: &Value, limit: usize) -> Vec<Value> {
    let mut results: Vec<Value> = Vec::new();
    let abstract_text = value.get("AbstractText").and_then(|v| v.as_str()).unwrap_or("").trim();
    let abstract_url = value.get("AbstractURL").and_then(|v| v.as_str()).unwrap_or("").trim();
    if !abstract_text.is_empty() && !abstract_url.is_empty() && results.len() < limit {
        let heading = value
            .get("Heading")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Abstract");
        results.push(json!({"title": heading, "url": abstract_url, "snippet": abstract_text}));
    }
    if let Some(results_list) = value.get("Results").and_then(|v| v.as_array()) {
        for item in results_list {
            if results.len() >= limit {
                break;
            }
            let text = item.get("Text").and_then(|v| v.as_str()).unwrap_or("").trim();
            let url = item.get("FirstURL").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !text.is_empty() && !url.is_empty() {
                results.push(json!({"title": text.split(" - ").next().unwrap_or(text), "url": url, "snippet": text}));
            }
        }
    }
    if let Some(topics) = value.get("RelatedTopics").and_then(|v| v.as_array()) {
        for topic in topics {
            push_topic(&mut results, topic, limit);
        }
    }
    results.truncate(limit);
    results
}

impl ToolGateway {
    /// Search the web using DuckDuckGo Instant Answer JSON (via curl, no shell).
    pub(crate) async fn web_search(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolFailure::new("INVALID_ARGS", "web_search requires a non-empty query"))?;
        if query.chars().count() > 300 {
            return Err(ToolFailure::new("INVALID_ARGS", "web_search query is too long (max 300 chars)"));
        }
        let limit = args
            .get("max_results")
            .and_then(|v| v.as_u64())
            .map(|n| n.clamp(1, 10) as usize)
            .unwrap_or(6);
        if self.sandbox_tier == SandboxTier::Strict {
            return Err(ToolFailure::new(
                "SANDBOX_DENIED",
                "sandbox tier strict blocks network access (web_search)",
            ));
        }
        self.approve_write("web_search", "web", &format!("搜索网页：{query}"), Some(format!("搜索关键词：{query}"))).await?;
        let mut command = tokio::process::Command::new("curl");
        command
            .arg("-sS")
            .arg("--fail")
            .arg("--max-time")
            .arg("15")
            .arg("-A")
            .arg("ForgeAgent/0.1")
            .arg("--get")
            .arg("--data-urlencode")
            .arg("format=json")
            .arg("--data-urlencode")
            .arg("no_html=1")
            .arg("--data-urlencode")
            .arg("skip_disambig=1")
            .arg("--data-urlencode")
            .arg(format!("q={query}"))
            .arg("https://api.duckduckgo.com/");
        let output = tokio::time::timeout(Duration::from_secs(20), command.output())
            .await
            .map_err(|_| ToolFailure::new("COMMAND_TIMEOUT", "web_search timed out"))?
            .map_err(|e| ToolFailure::new("COMMAND_FAILED", format!("failed to run curl: {e}")))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ToolFailure::new(
                "COMMAND_FAILED",
                if err.is_empty() { "web_search request failed".into() } else { err },
            ));
        }
        if output.stdout.len() > 500_000 {
            return Err(ToolFailure::new("RESULT_TOO_LARGE", "web_search response was too large"));
        }
        let value: Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| ToolFailure::new("INVALID_RESPONSE", format!("web_search returned invalid JSON: {e}")))?;
        let results = parse_duckduckgo(&value, limit);
        let mut lines = vec![format!("Web search results for \"{query}\":")];
        let answer = value.get("Answer").and_then(|v| v.as_str()).unwrap_or("").trim();
        if !answer.is_empty() {
            lines.push(format!("Answer: {answer}"));
        }
        if results.is_empty() {
            lines.push("No results found. Try a more specific query.".into());
        } else {
            for (idx, item) in results.iter().enumerate() {
                lines.push(format!(
                    "{}. {}\n   {}",
                    idx + 1,
                    item["title"].as_str().unwrap_or(""),
                    item["url"].as_str().unwrap_or("")
                ));
                let snippet = item["snippet"].as_str().unwrap_or("");
                if !snippet.is_empty() && snippet != item["title"].as_str().unwrap_or("") {
                    lines.push(format!("   {}", truncate_chars(snippet, 300)));
                }
            }
        }
        let (text, truncated) = {
            let full = lines.join("\n");
            if full.chars().count() > 8000 {
                (full.chars().take(8000).collect::<String>(), true)
            } else {
                (full, false)
            }
        };
        Ok(ToolExecuteResult::text(
            text,
            json!({"query": query, "results": results, "answer": answer, "truncated": truncated}),
        ))
    }

    /// Capture a macOS screenshot into the workspace and return it inline as PNG.
    pub(crate) async fn screenshot(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        if !cfg!(target_os = "macos") {
            return Err(ToolFailure::new(
                "UNSUPPORTED",
                "screenshot is only supported on macOS hosts",
            ));
        }
        let default_path = format!(".forge/screenshots/screenshot-{}.png", forge_domain::now_millis());
        let raw = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_path);
        let resolved = self.resolve_for_write(raw)?;
        self.ensure_not_reference(&resolved)?;
        let rel = self.relative(&resolved);
        self.ensure_write_scope(&rel)?;
        if !rel.to_lowercase().ends_with(".png") {
            return Err(ToolFailure::new("INVALID_ARGS", "screenshot path must end with .png"));
        }
        let window_id = args.get("window_id").and_then(|v| v.as_u64());
        let summary = match window_id {
            Some(id) => format!("capture window {id} screenshot to {rel}"),
            None => format!("capture screen screenshot to {rel}"),
        };
        self.approve_write("screenshot", &rel, &summary, None).await?;
        if let Some(parent) = resolved.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        }
        let mut command = tokio::process::Command::new("screencapture");
        command.arg("-x");
        if let Some(id) = window_id {
            command.arg(format!("-l{id}"));
        }
        command.arg(&resolved);
        let output = tokio::time::timeout(Duration::from_secs(20), command.output())
            .await
            .map_err(|_| ToolFailure::new("COMMAND_TIMEOUT", "screencapture timed out"))?
            .map_err(|e| ToolFailure::new("COMMAND_FAILED", format!("failed to run screencapture: {e}")))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ToolFailure::new(
                "COMMAND_FAILED",
                if err.is_empty() { "screencapture failed (screen recording permission?)".into() } else { err },
            ));
        }
        let mut bytes = std::fs::read(&resolved).map_err(|e| ToolFailure::new("IO_ERROR", e.to_string()))?;
        if bytes.len() > 1_000_000 {
            // Downscale large captures so the model receives a manageable image.
            let _ = tokio::time::timeout(
                Duration::from_secs(10),
                tokio::process::Command::new("sips")
                    .args(["-Z", "1200"])
                    .arg(&resolved)
                    .output(),
            )
            .await;
            if let Ok(shrunk) = std::fs::read(&resolved) {
                if !shrunk.is_empty() && shrunk.len() < bytes.len() {
                    bytes = shrunk;
                }
            }
        }
        let size = parse_png_size(&bytes);
        let inline = bytes.len() <= 2_000_000;
        let size_text = size
            .map(|(w, h)| format!(", {w}x{h}"))
            .unwrap_or_default();
        let mut content = vec![ToolContent {
            kind: "text".into(),
            text: format!(
                "Captured screenshot {rel} ({} bytes{size_text}){}",
                bytes.len(),
                if inline { ", attached below" } else { ", too large to inline; inspect the file path" }
            ),
            data: None,
            mime_type: None,
        }];
        if inline {
            content.push(ToolContent {
                kind: "image".into(),
                text: String::new(),
                data: Some(base64_encode(&bytes)),
                mime_type: Some("image/png".into()),
            });
        }
        Ok(ToolExecuteResult {
            success: true,
            content,
            error: None,
            metadata: json!({
                "path": rel,
                "bytes": bytes.len(),
                "width": size.map(|s| s.0),
                "height": size.map(|s| s.1),
                "windowId": window_id,
                "inline": inline,
            }),
        })
    }
}

#[cfg(test)]
#[path = "web_tools_tests.rs"]
mod tests;
