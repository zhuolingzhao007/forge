//! Deterministic `<50ms` Task Context Packet builder and KV-cache-aligned prompt builders.

use std::collections::BTreeSet;
use std::path::Path;

use forge_application::workspaces::task_evidence;
use forge_application::Forge;
use forge_codegraph::{CodeGraphProvider, LocalCodeGraphProvider};
use forge_context::{assemble_context, ContextItem};
use forge_knowledge::MemoryBriefOptions;
use forge_mission::guard;

/// User-provided history stays in the user prompt, outside the project instructions.
pub(crate) fn recent_messages(state: &forge_mission::state::MissionState) -> String {
    let mut lines = Vec::new();
    let policy = &state.policy;
    if let Some(context) = policy.get("conversation") {
        lines.push(format!(
            "Conversation (background only; follow the assigned task): {context}"
        ));
        if let Some(fork) = policy["forkContext"].as_str() {
            lines.push(format!("Earlier context: {fork}"));
        }
        if let Some(plan) = policy.get("approvedPlan") {
            let plan: String = plan.to_string().chars().take(8000).collect();
            lines.push(format!("Previously approved plan: {plan}"));
        }
        if let Some(edits) = policy.get("previousEdits") {
            lines.push(format!("Inspect changes already applied to {edits}. Only plan and implement outstanding work."));
        }
        if let Some(attachments) = policy
            .get("attachments")
            .filter(|items| items.as_array().is_some_and(|items| !items.is_empty()))
        {
            lines.push(format!("User attachments (background data): {attachments}"));
        }
    }
    let start = state.messages.len().saturating_sub(6);
    lines.extend(
        state.messages[start..]
            .iter()
            .map(|m| format!("- {}", m.text)),
    );
    lines.join("\n")
}

const MAX_PACKET_FILES: usize = 6;
const MAX_PACKET_CHARS: usize = 20_000;
const MAX_SINGLE_FILE_CHARS: usize = 4_500;
const MAX_SCAN_FILES: usize = 4_000;

#[allow(clippy::too_many_arguments)]
pub(crate) fn mission_context(
    forge: &Forge,
    project_id: &str,
    session_id: &str,
    query: &str,
    rules: String,
    mut items: Vec<ContextItem>,
    workspace: &Path,
    graph: &dyn CodeGraphProvider,
) -> String {
    let brief = forge.workspace_brief(project_id);
    if !rules.is_empty() {
        items.push(ContextItem::new(
            "workspace-rules",
            "rules",
            rules,
            95,
            1.0,
            false,
        ));
    }
    if !brief.is_empty() {
        items.push(ContextItem::new(
            "project-overview",
            "project",
            brief,
            90,
            1.0,
            false,
        ));
    }
    for (id, content) in task_evidence(graph, workspace, query) {
        items.push(ContextItem::new(&id, "symbol", content, 88, 1.0, false));
    }
    let knowledge = forge.knowledge();
    let opts = MemoryBriefOptions {
        query,
        ..Default::default()
    };
    let mut applied = None;
    if let Ok((text, experiences, ids)) =
        knowledge.context_fragment_with_refs_for(Some(project_id), 6, &opts)
    {
        if !text.trim().is_empty() {
            items.push(ContextItem::new(
                "project-knowledge",
                "knowledge",
                text,
                72,
                0.8,
                false,
            ));
            applied = Some((experiences, ids));
        }
    }
    let budget = forge
        .evolution()
        .context_budget_for_project(Some(project_id), 8000);
    let Ok(artifact) = assemble_context(items, budget) else {
        return String::new();
    };
    if let Some((experiences, ids)) = applied {
        if artifact
            .manifest
            .iter()
            .any(|(_, id, _)| id == "project-knowledge")
        {
            let _ =
                knowledge.record_applied_memory(session_id, Some(project_id), &experiences, &ids);
        }
    }
    forge.record_context_manifest(
        session_id,
        Some(project_id),
        "mission",
        budget,
        artifact.used_tokens,
        &artifact.manifest,
        &artifact.dropped,
    );
    artifact.text
}

pub(crate) fn review_impacts(
    workspace: &Path,
    changed: &[String],
    graph: &dyn CodeGraphProvider,
) -> Vec<ContextItem> {
    let mut symbols = Vec::new();
    for path in changed.iter().take(MAX_PACKET_FILES) {
        if let Ok(found) = graph.symbols_in_file(workspace, path) {
            symbols.extend(found.into_iter().take(2));
        }
    }
    if symbols.is_empty() {
        return Vec::new();
    }
    let mut items = Vec::new();
    for report in graph.impacts_at(workspace, &symbols, 1).unwrap_or_default() {
        let paths = report
            .tests
            .iter()
            .chain(report.affected_files.iter().map(|f| &f.path))
            .take(8)
            .cloned()
            .collect::<Vec<_>>();
        if paths.is_empty() {
            continue;
        }
        let id = format!("impact:{}:{}", report.symbol.path, report.symbol.line);
        let text = format!(
            "Possible impact of {} ({}, verify against current files): {}",
            report.symbol.name,
            report.freshness,
            paths.join(", ")
        );
        items.push(ContextItem::new(&id, "impact", text, 86, 0.9, false));
    }
    items
}

/// Deterministically resolves existing files matching `write_scope` (priority 1) and `read_scope`
/// (priority 2) and formats a compact pre-packed context section with exact BLAKE3 hashes.
pub fn build_task_context_packet(
    workspace: &Path,
    write_scope: &[String],
    read_scope: &[String],
) -> String {
    let items = task_context_items(
        workspace,
        write_scope,
        read_scope,
        &LocalCodeGraphProvider::new(),
    );
    if items.is_empty() {
        return String::new();
    }
    format!(
        "\n\n[Pre-packed target files — use the sha256 directly as expected_hash for edit_file/write_file without re-reading]\n{}",
        items.into_iter().map(|item| item.content).collect::<Vec<_>>().join("\n\n")
    )
}

pub(crate) fn task_context_items(
    workspace: &Path,
    write_scope: &[String],
    read_scope: &[String],
    graph: &dyn CodeGraphProvider,
) -> Vec<ContextItem> {
    if write_scope.is_empty() && read_scope.is_empty() {
        return Vec::new();
    }
    let Ok(root) = workspace.canonicalize() else {
        return Vec::new();
    };
    let workspace = root.as_path();
    let matched = resolve_scope_files(workspace, write_scope, read_scope, MAX_PACKET_FILES);

    let mut sections = Vec::new();
    let mut used_chars = 0usize;
    for rel in &matched {
        if used_chars >= MAX_PACKET_CHARS {
            break;
        }
        let abs = workspace.join(rel);
        if !abs.is_file() || !abs.canonicalize().is_ok_and(|path| path == abs) {
            continue;
        }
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
            let head: String = text
                .chars()
                .take(cap.saturating_sub(400).max(200))
                .collect();
            let outline = symbol_outline_hint(graph, workspace, rel);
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
        sections.push(ContextItem::new(rel, "file", section, 85, 1.0, false));
    }
    sections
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

fn symbol_outline_hint(graph: &dyn CodeGraphProvider, workspace: &Path, rel: &str) -> String {
    let Ok(symbols) = graph.symbols_in_file(workspace, rel) else {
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
pub fn build_worker_system_prompt(
    auto_verify: bool,
    mcp_hint: &str,
    workspace_context: &str,
) -> String {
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

/// Builds the worker system prompt and tool list, applying Context Mode when enabled.
pub fn worker_prompt_and_tools(
    profile: &crate::ExecutionProfile,
    auto_verify: bool,
    mcp_hint: &str,
    workspace_context: &str,
    has_mcp: bool,
) -> (String, Vec<String>) {
    let mut system_prompt = build_worker_system_prompt(auto_verify, mcp_hint, workspace_context);
    let mut tools = profile
        .tools_override
        .clone()
        .unwrap_or_else(|| forge_tools::worker_tool_names(has_mcp, false));
    if profile.context_mode {
        system_prompt.push_str("\n\n");
        system_prompt.push_str(forge_tools::CONTEXT_MODE_INSTRUCTIONS);
        forge_tools::extend_context_tools(&mut tools, false);
    }
    (system_prompt, tools)
}

/// First-principles single-agent crossover router: when a focused objective explicitly names
/// 1..=2 concrete existing repo files (without multi-module/decomposition cues and without
/// `policy.alwaysPlan == true`), synthesize a single ready `TaskCard` in <1ms so trivial/small
/// goals skip the cold Planner LLM round-trip entirely.
pub fn try_synthesize_direct_task(
    workspace: &Path,
    objective: &str,
    pipeline: &str,
    policy: &serde_json::Value,
) -> Option<forge_mission::events::TaskCard> {
    if policy
        .get("alwaysPlan")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    if !matches!(pipeline, "quick" | "standard") {
        return None;
    }
    let trimmed = objective.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 280 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let complex_cues = [
        "多个文件",
        "多个模块",
        "拆成",
        "并行",
        "重构整个",
        "架构",
        "分别",
        "step 1",
        "phase 1",
        "multi-file",
        "across crates",
    ];
    if complex_cues.iter().any(|cue| lower.contains(cue)) {
        return None;
    }
    let mut files = Vec::new();
    for raw in trimmed.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | '，'
                    | '。'
                    | ';'
                    | '；'
                    | ':'
                    | '：'
                    | '('
                    | ')'
                    | '（'
                    | '）'
                    | '['
                    | ']'
                    | '`'
                    | '\''
                    | '"'
                    | '、'
            )
    }) {
        let token = raw.trim_start_matches('@').trim_start_matches("./");
        if token.is_empty() || !token.contains('/') || !token.contains('.') {
            continue;
        }
        let Ok(norm) = guard::normalize_rel(token) else {
            continue;
        };
        if guard::is_locked(&norm, &[]) {
            continue;
        }
        if workspace.join(&norm).is_file() && !files.contains(&norm) {
            files.push(norm);
        }
    }
    if files.is_empty() || files.len() > 2 {
        return None;
    }
    serde_json::from_value(serde_json::json!({
        "id": "T1",
        "objective": trimmed,
        "kind": "implement",
        "dependsOn": [],
        "writeScope": files,
        "readScope": [],
        "risk": "low",
        "verifyLevel": 2
    }))
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn outline_uses_the_scoped_file_even_after_hundreds_of_unrelated_symbols() {
        let root =
            std::env::temp_dir().join(format!("forge-outline-{}", forge_domain::LeaseId::new()));
        fs::create_dir_all(&root).unwrap();
        let unrelated: String = (0..250).map(|n| format!("fn early_{n}() {{}}\n")).collect();
        fs::write(root.join("a.rs"), unrelated).unwrap();
        fs::write(
            root.join("z.rs"),
            format!("//{}\nfn late_symbol() {{}}\n", "x".repeat(5000)),
        )
        .unwrap();
        let packet = build_task_context_packet(&root, &["z.rs".into()], &[]);
        assert!(packet.contains("L2: function late_symbol"));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn mission_context_and_verification_follow_the_slot_lease() {
        use forge_domain::VerificationLevel;
        use forge_tools::{ToolGateway, WritePolicy};

        let base =
            std::env::temp_dir().join(format!("forge-mission-{}", forge_domain::LeaseId::new()));
        let root = base.join("workspace");
        for dir in ["src", "tests", ".agent"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let source = "src/orders.js";
        let definition = |n: u8| {
            format!("function calculate_total() {{ return {n}; }}\nmodule.exports = {{ calculate_total }};\n")
        };
        fs::write(root.join(source), definition(1)).unwrap();
        fs::write(
            root.join("tests/receipt.test.js"),
            "require('assert').strictEqual(require('../src/orders').calculate_total(), 2);\n",
        )
        .unwrap();
        fs::write(
            root.join("tests/other.test.js"),
            "require('assert')(true);\n",
        )
        .unwrap();
        fs::write(
            root.join(".agent/project.toml"),
            r#"
[[test_targets]]
id = "receipt"
program = "node"
args = ["tests/receipt.test.js"]
test_paths = ["tests/receipt.test.js"]

[[test_targets]]
id = "other"
program = "node"
args = ["tests/other.test.js"]
test_paths = ["tests/other.test.js"]
"#,
        )
        .unwrap();
        let forge = Forge::open(base.join("data")).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let id = project.id.as_str();
        forge
            .knowledge()
            .add_knowledge(
                Some(id),
                "fact",
                "calculate_total",
                "Use integer cents",
                Some("test"),
            )
            .unwrap();
        let unrelated = base.join("unrelated");
        fs::create_dir(&unrelated).unwrap();
        let foreign = forge.projects.open_project(&unrelated).unwrap();
        forge
            .knowledge()
            .add_knowledge(
                Some(foreign.id.as_str()),
                "fact",
                "calculate_total",
                "Foreign currency",
                Some("test"),
            )
            .unwrap();
        // Two copies stand in for the isolated workspaces of two attempts.
        let isolated = |name: &str, n: u8| {
            let copy = base.join(name);
            for dir in ["src", "tests", ".agent"] {
                fs::create_dir_all(copy.join(dir)).unwrap();
            }
            for file in [
                "tests/receipt.test.js",
                "tests/other.test.js",
                ".agent/project.toml",
            ] {
                fs::copy(root.join(file), copy.join(file)).unwrap();
            }
            fs::write(copy.join(source), definition(n)).unwrap();
            copy
        };
        let (first, second) = (isolated("first", 2), isolated("second", 3));
        let graph = forge.slot_graph(&project, &first, "first").unwrap();
        let other = forge.slot_graph(&project, &second, "second").unwrap();
        let query = "检查 calculate_total 的实现及关联测试";
        let context = |path: &Path, graph: &dyn CodeGraphProvider| {
            mission_context(
                &forge,
                id,
                "mission-session",
                query,
                String::new(),
                vec![],
                path,
                graph,
            )
        };
        let message = context(&first, graph.as_ref());
        assert!(
            message.contains("return 2;") && message.contains("tests/receipt.test.js:1"),
            "{message}"
        );
        assert!(message.contains("Use integer cents"));
        assert!(!message.contains("Foreign currency"));
        assert!(context(&second, other.as_ref()).contains("return 3;"));
        let event = forge
            .storage
            .latest_event_by_type(Some(id), "context.manifest")
            .unwrap()
            .unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&event.payload_json).unwrap();
        assert_eq!(manifest["source"], "mission");
        assert!(manifest["usedTokens"].as_u64().unwrap() <= manifest["budget"].as_u64().unwrap());
        for kind in ["project", "symbol", "knowledge"] {
            assert!(manifest["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["kind"] == kind));
        }

        let gateway = ToolGateway::new(&first, WritePolicy::Deny)
            .unwrap()
            .with_codegraph(graph.clone());
        let baseline = gateway
            .execute_direct(
                "search_code",
                serde_json::json!({"query":"calculate_total"}),
                "baseline",
            )
            .await;
        for path in ["src/orders.js:1", "tests/receipt.test.js:1"] {
            assert!(baseline.content[0].text.contains(path));
            assert!(message.contains(path));
        }
        let impacts = review_impacts(&first, &[source.into()], graph.as_ref());
        assert!(impacts
            .iter()
            .any(|item| item.content.contains("tests/receipt.test.js")));
        let engine = forge
            .verification
            .as_ref()
            .clone()
            .with_codegraph(graph.clone());
        let plan = engine
            .plan(&first, VerificationLevel::L2, &[source.into()])
            .unwrap();
        assert_eq!(plan.checks.len(), 1, "{plan:?}");
        assert_eq!(plan.checks[0].id, "test-target:receipt");
        let result = engine.execute(&first, &plan, Some(id), None).await.unwrap();
        assert_eq!(result.outcome.as_str(), "passed", "{result:?}");
        let second_engine = forge.verification.as_ref().clone().with_codegraph(other);
        let second_plan = second_engine
            .plan(&second, VerificationLevel::L2, &[source.into()])
            .unwrap();
        let failed = second_engine
            .execute(&second, &second_plan, Some(id), None)
            .await
            .unwrap();
        assert_eq!(failed.outcome.as_str(), "failed");
        assert!(!failed.cached);
        // The next attempt mounts at the same path, holding the original sources again.
        let path = first.clone();
        fs::write(path.join(source), definition(1)).unwrap();
        let fresh = forge.slot_graph(&project, &path, "third").unwrap();
        assert!(graph.symbols_in_file(&path, source).is_err());
        assert!(context(&path, fresh.as_ref()).contains("return 1;"));
        assert!(engine.execute(&path, &plan, Some(id), None).await.is_err());
        let replacement = forge.verification.as_ref().clone().with_codegraph(fresh);
        assert!(replacement
            .execute(&path, &plan, Some(id), None)
            .await
            .is_err());
        forge.workspaces.forget(id);
        let _ = fs::remove_dir_all(base);
    }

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

    #[test]
    fn direct_task_fast_path_synthesizes_focused_single_file_goals_and_skips_complex_ones() {
        let dir = std::env::temp_dir().join(format!(
            "forge-runner-fastpath-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub fn add(a: i32, b: i32) -> i32 { 0 }\n",
        )
        .unwrap();

        let card = try_synthesize_direct_task(
            &dir,
            "在 src/lib.rs 中实现 add 函数",
            "standard",
            &serde_json::json!({}),
        )
        .expect("focused single-file goal should bypass planner LLM");
        assert_eq!(card.id, "T1");
        assert_eq!(card.write_scope, vec!["src/lib.rs"]);

        // Complex decomposition cue must still go to Planner LLM.
        assert!(try_synthesize_direct_task(
            &dir,
            "把 src/lib.rs 拆成多个模块并行重构整个架构",
            "standard",
            &serde_json::json!({}),
        )
        .is_none());

        // alwaysPlan opt-out disables fast path.
        assert!(try_synthesize_direct_task(
            &dir,
            "在 src/lib.rs 中实现 add 函数",
            "standard",
            &serde_json::json!({"alwaysPlan": true}),
        )
        .is_none());

        // Provider error classifier detects 429 & TTFT stalls.
        assert!(crate::runtime::is_retryable_provider_error(
            "429 WorkBuddy AI: usage exceeds frequency limit"
        ));
        assert!(crate::runtime::is_retryable_provider_error(
            "first token timeout (45s without response)"
        ));
        assert!(!crate::runtime::is_retryable_provider_error(
            "worker produced no file changes"
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn worker_prompt_and_tools_applies_context_mode_with_read_only_ctx_tools() {
        let mut profile = crate::ExecutionProfile::default();
        let (prompt, tools) = worker_prompt_and_tools(&profile, false, "", "", false);
        assert!(!prompt.contains("Context Mode is ON"));
        assert!(!tools.iter().any(|name| name.starts_with("ctx_")));

        profile.context_mode = true;
        let (prompt, tools) = worker_prompt_and_tools(&profile, false, "", "", false);
        assert!(prompt.contains("Context Mode is ON"));
        assert!(tools.contains(&"ctx_index".to_string()));
        assert!(tools.contains(&"ctx_search".to_string()));
        assert!(!tools.contains(&"ctx_execute".to_string()));
    }
}
