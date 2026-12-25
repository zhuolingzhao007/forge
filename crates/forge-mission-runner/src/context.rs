//! Deterministic `<50ms` Task Context Packet builder and KV-cache-aligned prompt builders.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use forge_codegraph::CodeGraphProvider;
use forge_mission::guard;

const MAX_PACKET_FILES: usize = 6;
const MAX_PACKET_CHARS: usize = 20_000;
const MAX_SINGLE_FILE_CHARS: usize = 4_500;
const MAX_SCAN_FILES: usize = 4_000;

static CODEGRAPH: LazyLock<forge_codegraph::LocalCodeGraphProvider> =
    LazyLock::new(forge_codegraph::LocalCodeGraphProvider::new);

/// Deterministically resolves existing files matching `write_scope` (priority 1) and `read_scope`
/// (priority 2) and formats a compact pre-packed context section with exact BLAKE3 hashes.
pub fn build_task_context_packet(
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
                format!(
                    "{head}\n… [truncated {char_count} chars; use read_file with offset/limit for rest]"
                )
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

/// Byte-identical static worker system prompt prefix shared across all workers & retries
/// so LLM provider KV-caching hits at >80%.
pub fn build_worker_system_prompt(auto_verify: bool, mcp_hint: &str, workspace_context: &str) -> String {
    let verify_rule = if auto_verify {
        "- Forge automatically runs VerificationEngine on the project before merging; do NOT run full workspace test suites via run_command (only run fast targeted single-file/crate checks if needed)."
    } else {
        "- Ensure your changes compile and pass relevant checks before replying."
    };
    format!(
        "You are a Forge Mission coding worker.\n\
         Rules:\n\
         - Only modify files matching the task's write scope.\n\
         - Prefer batching independent tool calls in one turn (e.g., read_files + multi-hunk edit_file).\n\
         - Avoid shell exploration commands (ls/find/grep/git status) when native search_code/list_files/read_file work.\n\
         - Use write_file/edit_file with the blake3 sha256 expected_hash from read_file or pre-packed context.\n\
         {verify_rule}\n\
         - When finished, reply with a concise summary of the changes. Do not ask questions.{mcp_hint}{workspace_context}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_packet_prepacks_direct_and_glob_files_with_exact_blake3_hashes() {
        let dir = std::env::temp_dir().join(format!(
            "forge-runner-ctx-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let src_a = "pub fn alpha() -> i32 { 1 }\n";
        let src_b = "pub fn beta() -> i32 { 2 }\n";
        std::fs::write(dir.join("src/a.rs"), src_a).unwrap();
        std::fs::write(dir.join("src/b.rs"), src_b).unwrap();

        let packet = build_task_context_packet(&dir, &["src/a.rs".into()], &["src/*.rs".into()]);
        assert!(packet.contains(&forge_tools::content_hash(src_a)));
        assert!(packet.contains(&forge_tools::content_hash(src_b)));
        assert!(packet.contains("pub fn alpha()"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
