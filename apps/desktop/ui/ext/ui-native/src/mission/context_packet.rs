//! Deterministic pre-execution context packing and per-mission workspace context caching.
//!
//! Eliminates N-way redundant codebase walks and lets Mission workers start in 1-shot edit mode
//! on Turn 1 by pre-packing matched `writeScope`/`readScope` files along with their BLAKE3
//! `sha256` hashes (required by `edit_file`/`write_file`).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use forge_codegraph::CodeGraphProvider;
use forge_mission::guard;
use serde_json::Value;

use super::state::MissionState;
use crate::services::context::rendered_workspace_context;

const MAX_PACKET_FILES: usize = 6;
const MAX_PACKET_CHARS: usize = 20_000;
const MAX_SINGLE_FILE_CHARS: usize = 4_500;
const MAX_SCAN_FILES: usize = 4_000;
const MAX_CACHE_ENTRIES: usize = 32;

#[derive(Hash, PartialEq, Eq)]
struct ContextCacheKey {
    root: PathBuf,
    mission_id: String,
    plan_version: i64,
    message_count: usize,
}

static WORKSPACE_CONTEXT_CACHE: LazyLock<Mutex<HashMap<ContextCacheKey, Arc<String>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static CODEGRAPH: LazyLock<forge_codegraph::LocalCodeGraphProvider> =
    LazyLock::new(forge_codegraph::LocalCodeGraphProvider::new);

/// Cached version of `rendered_workspace_context` keyed by `(root, mission_id, plan_version, messages)`.
/// Prevents N parallel workers and retries from re-walking up to 5,000 files and re-reading
/// project rule files on every single attempt.
pub(crate) fn cached_workspace_context(workspace: &Path, state: &MissionState) -> Arc<String> {
    let canonical = workspace.canonicalize().unwrap_or_else(|_| workspace.to_path_buf());
    let key = ContextCacheKey {
        root: canonical.clone(),
        mission_id: state.id.clone(),
        plan_version: state.plan_version,
        message_count: state.messages.len(),
    };
    if let Ok(map) = WORKSPACE_CONTEXT_CACHE.lock() {
        if let Some(hit) = map.get(&key) {
            return hit.clone();
        }
    }

    let mut relevant: Vec<String> = Vec::new();
    for t in state
        .tasks
        .iter()
        .filter(|t| !matches!(t.status.as_str(), "stale" | "superseded"))
    {
        relevant.extend(t.card.write_scope.iter().cloned());
        relevant.extend(t.card.read_scope.iter().cloned());
    }
    let mut prompt_text = state.objective.clone();
    for m in &state.messages {
        prompt_text.push('\n');
        prompt_text.push_str(&m.text);
    }
    let attachments: Vec<Value> = state
        .policy
        .get("attachments")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let rendered = Arc::new(rendered_workspace_context(
        &canonical,
        &prompt_text,
        &relevant,
        &attachments,
        8000,
    ));

    if let Ok(mut map) = WORKSPACE_CONTEXT_CACHE.lock() {
        if map.len() >= MAX_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(key, rendered.clone());
    }
    rendered
}

/// Deterministically resolves existing files matching `write_scope` (priority 1) and `read_scope`
/// (priority 2) and formats a compact pre-packed context section with exact BLAKE3 hashes.
pub(crate) fn build_task_context_packet(
    workspace: &Path,
    write_scope: &[String],
    read_scope: &[String],
) -> String {
    if write_scope.is_empty() && read_scope.is_empty() {
        return String::new();
    }
    let matched = resolve_scope_files(workspace, write_scope, read_scope, MAX_PACKET_FILES);
    if matched.is_empty() {
        return String::new();
    }

    let mut sections = Vec::new();
    let mut used_chars = 0usize;
    for rel in &matched {
        if used_chars >= MAX_PACKET_CHARS {
            break;
        }
        let abs = workspace.join(rel);
        let Ok(bytes) = std::fs::read(&abs) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let hash = forge_tools::content_hash(&text);
        let line_count = text.lines().count();
        let remaining = MAX_PACKET_CHARS.saturating_sub(used_chars);
        let cap = MAX_SINGLE_FILE_CHARS.min(remaining);
        if cap < 200 {
            break;
        }

        let char_count = text.chars().count();
        let body = if char_count <= cap {
            text
        } else {
            let head: String = text.chars().take(cap.saturating_sub(400).max(200)).collect();
            let outline = symbol_outline_hint(workspace, rel);
            if outline.is_empty() {
                format!("{head}\n… [truncated {char_count} chars; use read_file with offset/limit for rest]")
            } else {
                format!(
                    "{head}\n… [truncated {char_count} chars; key symbols in {rel}:\n{outline}]"
                )
            }
        };
        let section = format!("### {rel} (lines: {line_count}, sha256: {hash})\n{body}");
        used_chars += section.chars().count();
        sections.push(section);
    }

    if sections.is_empty() {
        return String::new();
    }
    format!(
        "\n\n[Pre-packed target files — use the sha256 directly as expected_hash for edit_file/write_file without re-reading]\n{}",
        sections.join("\n\n")
    )
}

fn resolve_scope_files(
    workspace: &Path,
    write_scope: &[String],
    read_scope: &[String],
    limit: usize,
) -> Vec<String> {
    let mut ordered = Vec::new();
    let mut seen = BTreeSet::new();
    let mut glob_patterns: Vec<String> = Vec::new();

    for pat in write_scope.iter().chain(read_scope.iter()) {
        let trimmed = pat.trim().trim_start_matches("./").trim_start_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.contains('*') && !trimmed.contains('?') {
            if let Ok(norm) = guard::normalize_rel(trimmed) {
                if workspace.join(&norm).is_file() && seen.insert(norm.clone()) {
                    ordered.push(norm);
                    if ordered.len() >= limit {
                        return ordered;
                    }
                }
            }
        } else {
            glob_patterns.push(trimmed.to_string());
        }
    }

    if !glob_patterns.is_empty() && ordered.len() < limit {
        let files = forge_tools::workspace_files(workspace, MAX_SCAN_FILES);
        for rel in files {
            if ordered.len() >= limit {
                break;
            }
            if seen.contains(&rel) {
                continue;
            }
            if glob_patterns.iter().any(|pat| guard::glob_match(pat, &rel)) {
                seen.insert(rel.clone());
                ordered.push(rel);
            }
        }
    }
    ordered
}

fn symbol_outline_hint(workspace: &Path, rel: &str) -> String {
    let Ok(symbols) = CODEGRAPH.search(workspace, "", 200) else {
        return String::new();
    };
    let lines: Vec<String> = symbols
        .into_iter()
        .filter(|s| s.path == rel)
        .take(15)
        .map(|s| format!("  L{}: {} {}", s.line, s.kind, s.name))
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_packet_prepacks_direct_and_glob_files_with_exact_blake3_hashes() {
        let dir = std::env::temp_dir().join(format!(
            "forge-ctx-packet-{}-{}",
            std::process::id(),
            crate::now_ms()
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let src_a = "pub fn alpha() -> i32 { 1 }\n";
        let src_b = "pub fn beta() -> i32 { 2 }\n";
        std::fs::write(dir.join("src/a.rs"), src_a).unwrap();
        std::fs::write(dir.join("src/b.rs"), src_b).unwrap();

        let packet = build_task_context_packet(
            &dir,
            &["src/a.rs".into()],
            &["src/*.rs".into()],
        );
        let hash_a = forge_tools::content_hash(src_a);
        let hash_b = forge_tools::content_hash(src_b);
        assert!(packet.contains("src/a.rs"), "{packet}");
        assert!(packet.contains(&hash_a), "missing blake3 hash for a.rs: {packet}");
        assert!(packet.contains("src/b.rs"), "{packet}");
        assert!(packet.contains(&hash_b), "missing blake3 hash for b.rs: {packet}");
        assert!(packet.contains("pub fn alpha()"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn context_packet_caps_total_size_and_skips_missing_or_binary_files() {
        let dir = std::env::temp_dir().join(format!(
            "forge-ctx-packet-cap-{}-{}",
            std::process::id(),
            crate::now_ms()
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/bin.dat"), b"\x00\x01\x02binary").unwrap();
        std::fs::write(dir.join("src/big.rs"), "a".repeat(12_000)).unwrap();

        let packet = build_task_context_packet(
            &dir,
            &["src/missing.rs".into(), "src/bin.dat".into(), "src/big.rs".into()],
            &[],
        );
        assert!(!packet.contains("src/bin.dat"));
        assert!(packet.contains("src/big.rs"));
        assert!(packet.contains("truncated"));
        assert!(packet.chars().count() < MAX_PACKET_CHARS + 500);
        let _ = std::fs::remove_dir_all(dir);
    }
}
