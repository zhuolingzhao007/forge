use super::*;
use forge_store::Storage;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp_root(tag: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "forge-context-tools-{tag}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn params(name: &str, args: Value) -> ToolExecuteParams {
    ToolExecuteParams {
        session_id: "s".into(),
        invocation_id: "i".into(),
        tool_call_id: "c".into(),
        name: name.into(),
        arguments: args,
    }
}

fn context_gateway(root: &Path, policy: WritePolicy) -> (ToolGateway, Arc<Storage>) {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let gateway = ToolGateway::new(root, policy)
        .unwrap()
        .with_storage(storage.clone(), None)
        .with_plugins(crate::PluginTools::builtin_with_enabled(&["context-mode"]));
    (gateway, storage)
}

fn text_of(result: &ToolExecuteResult) -> String {
    result
        .content
        .iter()
        .map(|part| part.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn error_code(result: &ToolExecuteResult) -> String {
    result
        .error
        .as_ref()
        .map(|err| err.code.clone())
        .unwrap_or_default()
}

#[test]
fn session_tool_names_adds_context_tools_only_when_enabled() {
    let off_plugins = crate::PluginTools::builtin_default();
    let off = session_tool_names(&off_plugins);
    assert!(!off.iter().any(|name| name.starts_with("ctx_")));
    let on_plugins = crate::PluginTools::builtin_with_enabled(&["context-mode"]);
    let declared = on_plugins.advertised_tools(true);
    let on = session_tool_names(&on_plugins);
    for name in &declared {
        assert!(on.iter().any(|existing| existing == name), "missing {name}");
    }
    assert_eq!(on.len(), TOOL_NAMES.len() + declared.len());
    let mut restricted = vec!["read_file".to_string(), "search_code".to_string()];
    on_plugins.extend_tools(&mut restricted, false);
    assert!(restricted.contains(&"ctx_index".to_string()));
    assert!(restricted.contains(&"ctx_search".to_string()));
    assert!(restricted.contains(&"ctx_stats".to_string()));
    assert!(!restricted.contains(&"ctx_execute".to_string()));
    assert!(!restricted.contains(&"ctx_batch".to_string()));
    assert!(!restricted.contains(&"ctx_purge".to_string()));
    let mut allowed = vec!["read_file".to_string(), "run_command".to_string()];
    on_plugins.extend_tools(&mut allowed, true);
    for name in &declared {
        assert!(allowed.contains(name));
    }
    // Mission workers get the read-only context tools; execution stays on run_command.
    let mut worker = worker_tool_names(false, false);
    assert!(!worker.iter().any(|name| name.starts_with("ctx_")));
    on_plugins.extend_tools(&mut worker, false);
    assert!(worker.contains(&"ctx_index".to_string()));
    assert!(worker.contains(&"ctx_search".to_string()));
    assert!(!worker.contains(&"ctx_execute".to_string()));
}

#[tokio::test]
async fn context_tools_disabled_by_default_and_index_search_purge_roundtrip() {
    let root = temp_root("index");
    let mut body = String::new();
    for line in 1..=600 {
        body.push_str(&format!("row {line:04} filler content for chunking\n"));
    }
    body.push_str("the unique needle-marker sits near the end\n");
    std::fs::write(root.join("large.log"), &body).unwrap();

    // Default gateway: ctx_* calls are rejected.
    let disabled = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(Arc::new(Storage::open_in_memory().unwrap()), None);
    let denied = disabled.execute(params("ctx_stats", json!({}))).await;
    assert!(!denied.success);
    assert_eq!(error_code(&denied), "CONTEXT_MODE_DISABLED");

    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);
    let indexed = gateway
        .execute(params("ctx_index", json!({"path": "large.log"})))
        .await;
    assert!(indexed.success, "{}", text_of(&indexed));
    let source_id = indexed.metadata["sourceId"].as_str().unwrap().to_string();
    assert!(indexed.metadata["chunks"].as_u64().unwrap() >= 2);
    assert!(text_of(&indexed).contains("indexed \"large.log\""));

    let found = gateway
        .execute(params(
            "ctx_search",
            json!({"query": "needle-marker", "label": "large.log"}),
        ))
        .await;
    assert!(found.success, "{}", text_of(&found));
    let found_text = text_of(&found);
    assert!(found_text.contains("needle-marker"), "{found_text}");
    assert!(found_text.contains("large.log"));
    assert_eq!(found.metadata["matches"].as_u64().unwrap(), 1);

    let stats = gateway.execute(params("ctx_stats", json!({}))).await;
    assert!(stats.success);
    assert!(text_of(&stats).contains("Indexed: 1 source(s)"));
    assert_eq!(stats.metadata["sourceCount"].as_u64().unwrap(), 1);

    // Label mismatch returns no matches without failing.
    let miss = gateway
        .execute(params(
            "ctx_search",
            json!({"query": "needle-marker", "label": "other.log"}),
        ))
        .await;
    assert!(miss.success);
    assert!(text_of(&miss).contains("no matches"));

    // Inline text indexing.
    let inline = gateway
        .execute(params(
            "ctx_index",
            json!({"text": "inline zebra value", "label": "note.txt"}),
        ))
        .await;
    assert!(inline.success, "{}", text_of(&inline));
    let zebra = gateway
        .execute(params("ctx_search", json!({"query": "zebra"})))
        .await;
    assert!(text_of(&zebra).contains("inline zebra value"));

    // Purge one source by id, then everything.
    let purged = gateway
        .execute(params("ctx_purge", json!({"source": source_id})))
        .await;
    assert!(purged.success);
    assert_eq!(purged.metadata["sources"].as_u64().unwrap(), 1);
    assert!(gateway
        .execute(params("ctx_search", json!({"query": "needle-marker"})))
        .await
        .content[0]
        .text
        .contains("no matches"));
    assert!(
        gateway
            .execute(params("ctx_search", json!({"query": "zebra"})))
            .await
            .success
    );

    let purged_all = gateway
        .execute(params("ctx_purge", json!({"all": true})))
        .await;
    assert!(purged_all.success);
    assert_eq!(purged_all.metadata["sources"].as_u64().unwrap(), 1);
    let empty = gateway.execute(params("ctx_stats", json!({}))).await;
    assert!(text_of(&empty).contains("No indexed sources yet"));

    let bad = gateway.execute(params("ctx_purge", json!({}))).await;
    assert!(!bad.success);
    assert_eq!(error_code(&bad), "INVALID_ARGS");

    // Path confinement still applies to ctx_index.
    let escape = gateway
        .execute(params("ctx_index", json!({"path": "../outside.txt"})))
        .await;
    assert!(!escape.success);
    assert_eq!(error_code(&escape), "PERMISSION_DENIED");
    #[cfg(unix)]
    {
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "secret").unwrap();
        std::os::unix::fs::symlink(root.join(".git/config"), root.join("git-link")).unwrap();
        let git_escape = gateway
            .execute(params("ctx_index", json!({"path": "git-link"})))
            .await;
        assert!(!git_escape.success);
        assert_eq!(error_code(&git_escape), "PERMISSION_DENIED");
    }

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn ctx_tools_require_storage_and_respect_policy_and_scope() {
    let root = temp_root("policy");
    let no_storage = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_plugins(crate::PluginTools::builtin_with_enabled(&["context-mode"]));
    let missing = no_storage
        .execute(params("ctx_index", json!({"text": "x"})))
        .await;
    assert!(!missing.success);
    assert_eq!(error_code(&missing), "STORE_ERROR");

    let (read_only, _storage) = context_gateway(&root, WritePolicy::Deny);
    let denied = read_only
        .execute(params(
            "ctx_execute",
            json!({"language": "shell", "code": "printf hi"}),
        ))
        .await;
    assert!(!denied.success);
    assert_eq!(error_code(&denied), "PERMISSION_DENIED");
    let idx_allowed = read_only
        .execute(params("ctx_index", json!({"text": "readonly index"})))
        .await;
    assert!(idx_allowed.success);
    let purge_denied = read_only
        .execute(params("ctx_purge", json!({"all": true})))
        .await;
    assert!(!purge_denied.success);
    assert_eq!(error_code(&purge_denied), "PERMISSION_DENIED");
    let purge_allowed = read_only.execute(params("ctx_purge", json!({}))).await;
    assert!(!purge_allowed.success);
    assert_eq!(error_code(&purge_allowed), "INVALID_ARGS");

    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let scoped = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage, None)
        .with_plugins(crate::PluginTools::builtin_with_enabled(&["context-mode"]))
        .with_write_scope(vec!["allowed/**".into()]);
    let blocked = scoped
        .execute(params(
            "ctx_execute",
            json!({"language": "shell", "code": "sed -i s/a/b/ src/app.ts"}),
        ))
        .await;
    assert!(!blocked.success);
    assert_eq!(error_code(&blocked), "SCOPE_DENIED");
    let batch_blocked = scoped
        .execute(params(
            "ctx_batch",
            json!({"commands": ["cp /tmp/x src/app.ts"], "queries": ["x"]}),
        ))
        .await;
    assert!(!batch_blocked.success);
    assert_eq!(error_code(&batch_blocked), "SCOPE_DENIED");
    let _ = std::fs::remove_dir_all(root);
}

struct RecordingGate {
    seen: std::sync::Mutex<Vec<ApprovalRequest>>,
}

#[async_trait]
impl ApprovalGate for RecordingGate {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        self.seen.lock().unwrap().push(request.clone());
        true
    }
}

#[tokio::test]
async fn ctx_approval_requests_include_script_and_commands() {
    let root = temp_root("approval");
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let gate = Arc::new(RecordingGate {
        seen: std::sync::Mutex::new(Vec::new()),
    });
    let gateway = ToolGateway::new(&root, WritePolicy::Ask(gate.clone()))
        .unwrap()
        .with_storage(storage.clone(), None)
        .with_plugins(crate::PluginTools::builtin_with_enabled(&["context-mode"]))
        .with_context_scope("custom-scope");
    let executed = gateway
        .execute(params(
            "ctx_execute",
            json!({"language": "shell", "code": "printf approval-visible-code"}),
        ))
        .await;
    assert!(executed.success, "{}", text_of(&executed));
    let batched = gateway
        .execute(params(
            "ctx_batch",
            json!({"commands": ["printf first-command", "printf second-command"], "queries": ["first-command"]}),
        ))
        .await;
    assert!(batched.success, "{}", text_of(&batched));
    let seen = gate.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(
        seen[0].summary.contains("approval-visible-code"),
        "{}",
        seen[0].summary
    );
    assert!(
        seen[1].summary.contains("first-command"),
        "{}",
        seen[1].summary
    );
    assert!(
        seen[1].summary.contains("second-command"),
        "{}",
        seen[1].summary
    );
    let stored = storage.list_context_sources("custom-scope", 10).unwrap();
    assert!(!stored.is_empty());
    assert!(storage
        .list_context_sources(&root.to_string_lossy(), 10)
        .unwrap()
        .is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn ctx_execute_small_and_large_output_indexing() {
    let root = temp_root("execute");
    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);

    let small = gateway
        .execute(params(
            "ctx_execute",
            json!({"language": "shell", "code": "printf 'small-ok'"}),
        ))
        .await;
    assert!(small.success, "{}", text_of(&small));
    let small_text = text_of(&small);
    assert!(small_text.contains("small-ok"), "{small_text}");
    assert!(small.metadata["context"]["sourceId"].is_string());
    let hit = gateway
        .execute(params("ctx_search", json!({"query": "small-ok"})))
        .await;
    assert!(text_of(&hit).contains("small-ok"));

    let script = "i=0; while [ $i -lt 700 ]; do echo \"row-$i-padding-padding-padding\"; i=$((i+1)); done; echo tail-marker-699";
    let large = gateway
        .execute(params(
            "ctx_execute",
            json!({"language": "shell", "code": script, "intent": "large scan"}),
        ))
        .await;
    assert!(large.success, "{}", text_of(&large));
    let large_text = text_of(&large);
    assert!(
        !large_text.contains("tail-marker-699"),
        "preview should be bounded"
    );
    assert!(
        large_text.contains("output") && large_text.contains("indexed as"),
        "{large_text}"
    );
    assert!(large.metadata["context"]["label"]
        .as_str()
        .unwrap()
        .contains("large scan"));
    let tail = gateway
        .execute(params("ctx_search", json!({"query": "tail-marker-699"})))
        .await;
    assert!(
        text_of(&tail).contains("tail-marker-699"),
        "{}",
        text_of(&tail)
    );

    let failed = gateway
        .execute(params(
            "ctx_execute",
            json!({"language": "shell", "code": "printf 'bad' >&2; exit 3"}),
        ))
        .await;
    assert!(failed.success);
    assert!(text_of(&failed).contains("exit 3"));
    assert!(text_of(&failed).contains("bad"));

    let unsupported = gateway
        .execute(params(
            "ctx_execute",
            json!({"language": "cobol", "code": "x"}),
        ))
        .await;
    assert!(!unsupported.success);
    assert_eq!(error_code(&unsupported), "INVALID_ARGS");

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn ctx_batch_runs_commands_indexes_and_returns_matches() {
    let root = temp_root("batch");
    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);
    let result = gateway
        .execute(params(
            "ctx_batch",
            json!({
                "commands": ["printf 'one cache miss\\n'", "printf 'two feature commit\\n'"],
                "queries": ["cache miss", "feature commit"]
            }),
        ))
        .await;
    assert!(result.success, "{}", text_of(&result));
    let text = text_of(&result);
    assert!(text.contains("one cache miss"), "{text}");
    assert!(text.contains("two feature commit"), "{text}");
    assert_eq!(result.metadata["commands"].as_u64().unwrap(), 2);
    assert!(result.metadata["exitCodes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v == 0));

    let no_match = gateway
        .execute(params(
            "ctx_batch",
            json!({"commands": ["printf 'alpha\\n'"], "queries": ["missing-token"]}),
        ))
        .await;
    assert!(no_match.success);
    assert!(text_of(&no_match).contains("(no matches)"));

    // Command text itself is not indexed as content (only stdout/stderr/errors are).
    let echo_guard = gateway
        .execute(params(
            "ctx_batch",
            json!({"commands": ["true command-only-token"], "queries": ["command-only-token"]}),
        ))
        .await;
    assert!(echo_guard.success, "{}", text_of(&echo_guard));
    assert!(
        text_of(&echo_guard).contains("(no matches)"),
        "{}",
        text_of(&echo_guard)
    );

    // Non-zero exit is reported in the body/metadata even when no query matches it.
    let failing = gateway
        .execute(params(
            "ctx_batch",
            json!({"commands": ["printf 'ok line\\n'", "printf 'boom-line\\n'; exit 4"], "queries": ["ok line"]}),
        ))
        .await;
    assert!(failing.success, "{}", text_of(&failing));
    let fail_text = text_of(&failing);
    assert!(fail_text.contains("1 non-zero/failed"), "{fail_text}");
    assert!(fail_text.contains("exit 4"), "{fail_text}");
    assert_eq!(failing.metadata["failures"].as_array().unwrap().len(), 1);

    let too_many_queries = gateway
        .execute(params(
            "ctx_batch",
            json!({"commands": ["printf x"], "queries": (0..13).map(|i| format!("q{i}")).collect::<Vec<_>>()}),
        ))
        .await;
    assert!(!too_many_queries.success);
    assert_eq!(error_code(&too_many_queries), "INVALID_ARGS");

    let empty = gateway
        .execute(params(
            "ctx_batch",
            json!({"commands": [], "queries": ["q"]}),
        ))
        .await;
    assert!(!empty.success);
    assert_eq!(error_code(&empty), "INVALID_ARGS");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn context_mode_blocks_large_full_read_and_indexes_large_run_command() {
    let root = temp_root("reads");
    let mut big = String::new();
    for line in 1..=900 {
        big.push_str(&format!("line {line:04} abcdefghijklmnopqrstuvwxyz\n"));
    }
    big.push_str("needle-mid-900 present only in the full file\n");
    std::fs::write(root.join("big.txt"), &big).unwrap();
    assert!(big.len() > 16_384);

    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);
    let rejected = gateway
        .execute(params("read_file", json!({"path": "big.txt"})))
        .await;
    assert!(!rejected.success);
    assert_eq!(error_code(&rejected), "CONTEXT_MODE");
    assert!(rejected.error.unwrap().message.contains("ctx_index"));

    let ranged = gateway
        .execute(params(
            "read_file",
            json!({"path": "big.txt", "offset": 1, "limit": 5}),
        ))
        .await;
    assert!(ranged.success);

    // Context Mode off keeps the old full-file read behavior.
    let plain = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    assert!(
        plain
            .execute(params("read_file", json!({"path": "big.txt"})))
            .await
            .success
    );

    let script = "i=0; while [ $i -lt 500 ]; do echo \"logline-$i-padding-padding-padding-padding\"; if [ $i -eq 250 ]; then echo middle-needle-250; fi; i=$((i+1)); done";
    let ran = gateway
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", script]}),
        ))
        .await;
    assert!(ran.success, "{}", text_of(&ran));
    let ran_text = text_of(&ran);
    assert!(
        ran_text.contains("[context-mode] full output"),
        "{ran_text}"
    );
    assert!(
        !ran_text.contains("middle-needle-250"),
        "tail preview should not include the middle marker"
    );
    assert!(ran.metadata["context"]["sourceId"].is_string());
    assert!(
        ran.metadata.get("stdout").is_none(),
        "indexed output must not duplicate stdout in metadata"
    );
    assert!(
        ran.metadata.get("stderr").is_none(),
        "indexed output must not duplicate stderr in metadata"
    );
    let hit = gateway
        .execute(params("ctx_search", json!({"query": "middle-needle-250"})))
        .await;
    assert!(
        text_of(&hit).contains("middle-needle-250"),
        "{}",
        text_of(&hit)
    );

    // Context Mode off: run_command keeps truncating without indexing.
    let plain_ran = plain
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", script]}),
        ))
        .await;
    assert!(plain_ran.success);
    assert!(plain_ran.metadata.get("context").is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn markdown_chunking_starts_at_headings_and_keeps_code_fences_whole() {
    let text = "# Intro\nline one\nline two\n## Details\nbody a\nbody b\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n## End\ntail\n";
    let chunks = crate::tools_context::chunk_text(text, 400);
    assert_eq!(chunks.len(), 3, "{chunks:?}");
    assert!(chunks[0].1.starts_with("# Intro"));
    assert!(chunks[1].1.starts_with("## Details"));
    assert!(chunks[1]
        .1
        .contains("```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n"));
    assert!(chunks[2].1.starts_with("## End"));
}

#[test]
fn markdown_chunking_reopens_fence_when_code_block_exceeds_cap() {
    let mut text = String::from("# Code\n```rust\n");
    for i in 0..20 {
        text.push_str(&format!("let value_{i} = {i};\n"));
    }
    text.push_str("```\n");
    let chunks = crate::tools_context::chunk_text(&text, 80);
    assert!(chunks.len() > 1, "{chunks:?}");
    for (_, chunk) in chunks.iter() {
        assert!(chunk.len() <= 80, "chunk over cap: {}", chunk.len());
    }
    for (_, chunk) in chunks.iter().skip(1) {
        assert!(
            chunk.starts_with("```rust\n"),
            "continuation must reopen fence: {chunk}"
        );
    }
}

#[test]
fn chunk_snippet_is_capped_at_800_bytes() {
    let chunk = forge_store::ContextChunkRecord {
        id: 1,
        source_id: "s".into(),
        label: "big.log".into(),
        scope: "/tmp/project".into(),
        chunk_index: 0,
        start_line: 1,
        content: format!("needle {}", "x".repeat(2000)),
    };
    let snippet = crate::tools_context::chunk_snippet(&chunk, &["needle".into()], 4);
    assert!(snippet.len() <= 803, "snippet too long: {}", snippet.len());
    assert!(snippet.ends_with('…'));
    assert!(snippet.contains("needle"));
}

#[tokio::test]
async fn ctx_resume_doctor_and_url_index_roundtrip() {
    let root = temp_root("resume");
    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);
    std::fs::write(root.join("notes.md"), "# Notes\nresume-needle content\n").unwrap();
    let indexed = gateway
        .execute(params("ctx_index", json!({"path": "notes.md"})))
        .await;
    assert!(indexed.success, "{}", text_of(&indexed));
    let source_id = indexed.metadata["sourceId"].as_str().unwrap().to_string();

    let state = gateway.execute(params("ctx_resume", json!({}))).await;
    assert!(state.success, "{}", text_of(&state));
    let state_text = text_of(&state);
    assert!(state_text.contains("<context_mode_state"));
    assert!(state_text.contains("notes.md"));
    assert!(
        state_text.len() <= 2048,
        "state block too long: {}",
        state_text.len()
    );

    let full = gateway
        .execute(params("ctx_resume", json!({"source": source_id})))
        .await;
    assert!(full.success, "{}", text_of(&full));
    assert!(text_of(&full).contains("resume-needle"));
    let by_label = gateway
        .execute(params("ctx_resume", json!({"seq": "notes.md"})))
        .await;
    assert!(text_of(&by_label).contains("resume-needle"));
    let missing = gateway
        .execute(params("ctx_resume", json!({"source": "nope"})))
        .await;
    assert!(missing.success);
    assert!(text_of(&missing).contains("no indexed source"));

    let doctor = gateway.execute(params("ctx_doctor", json!({}))).await;
    assert!(doctor.success, "{}", text_of(&doctor));
    let doctor_text = text_of(&doctor);
    assert!(doctor_text.contains("Overall: PASS"), "{doctor_text}");
    assert!(
        doctor_text.contains("FTS5 word index: PASS"),
        "{doctor_text}"
    );
    assert!(
        doctor_text.contains("FTS5 trigram index: PASS"),
        "{doctor_text}"
    );
    assert_eq!(doctor.metadata["ok"], true);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn html_to_text_strips_scripts_and_keeps_headings() {
    let html = "<html><head><title>Doc</title><script>var secret = 1;</script></head><body><h1>Hello</h1><p>a &amp; b</p><ul><li>one</li></ul></body></html>";
    let text = crate::tools_context::html_to_text(html);
    assert!(text.contains("# Doc"), "{text}");
    assert!(text.contains("# Hello"), "{text}");
    assert!(text.contains("a & b"), "{text}");
    assert!(text.contains("- one"), "{text}");
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn context_mode_network_hint_blocks_stdout_dumps_only() {
    let hint =
        crate::tools_context::context_mode_network_hint("curl", &["https://example.com".into()]);
    assert!(hint.is_some());
    let hint = crate::tools_context::context_mode_network_hint(
        "wget",
        &["-O".into(), "-".into(), "https://example.com".into()],
    );
    assert!(hint.is_some());
    assert!(crate::tools_context::context_mode_network_hint(
        "curl",
        &[
            "-o".into(),
            "page.html".into(),
            "https://example.com".into()
        ]
    )
    .is_none());
    assert!(crate::tools_context::context_mode_network_hint(
        "wget",
        &[
            "-O".into(),
            "page.html".into(),
            "https://example.com".into()
        ]
    )
    .is_none());
    assert!(crate::tools_context::context_mode_network_hint("echo", &["curl".into()]).is_none());
}

#[tokio::test]
async fn context_mode_blocks_curl_stdout_dump_in_run_command() {
    let root = temp_root("netdeny");
    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);
    let denied = gateway
        .execute(params(
            "run_command",
            json!({"program": "curl", "args": ["https://example.com"]}),
        ))
        .await;
    assert!(!denied.success);
    assert_eq!(error_code(&denied), "CONTEXT_MODE");
    assert!(denied.error.unwrap().message.contains("ctx_index"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn ctx_index_url_fetches_and_indexes_page_text() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = "<html><head><title>Page</title><script>hidden-script-token</script></head><body><h1>Heading</h1><p>url-needle-marker text</p></body></html>";
    let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    let root = temp_root("urlindex");
    let (gateway, _storage) = context_gateway(&root, WritePolicy::Allow);
    let indexed = gateway
        .execute(params(
            "ctx_index",
            json!({"url": format!("http://{addr}/page")}),
        ))
        .await;
    assert!(indexed.success, "{}", text_of(&indexed));
    assert_eq!(indexed.metadata["kind"], "url");
    let hit = gateway
        .execute(params("ctx_search", json!({"query": "url-needle-marker"})))
        .await;
    assert!(
        text_of(&hit).contains("url-needle-marker"),
        "{}",
        text_of(&hit)
    );
    let hidden = gateway
        .execute(params(
            "ctx_search",
            json!({"query": "hidden-script-token"}),
        ))
        .await;
    assert!(
        text_of(&hidden).contains("no matches"),
        "{}",
        text_of(&hidden)
    );
    let _ = std::fs::remove_dir_all(root);
}
