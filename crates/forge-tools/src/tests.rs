use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp_root(tag: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("forge-tools-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn params(name: &str, args: Value) -> forge_protocol::tools::ToolExecuteParams {
    forge_protocol::tools::ToolExecuteParams {
        session_id: "s".into(),
        invocation_id: "i".into(),
        tool_call_id: "c".into(),
        name: name.into(),
        arguments: args,
    }
}

struct DenyGate;
#[async_trait]
impl ApprovalGate for DenyGate {
    async fn approve(&self, _request: &ApprovalRequest) -> bool {
        false
    }
}

#[tokio::test]
async fn write_edit_roundtrip_with_hash_guard() {
    let root = temp_root("roundtrip");
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let created = gateway
        .execute(params(
            "write_file",
            json!({"path": "a.txt", "content": "hello"}),
        ))
        .await;
    assert!(created.success);
    let read = gateway
        .execute(params("read_file", json!({"path": "a.txt"})))
        .await;
    assert_eq!(read.content[0].text, "hello");
    let hash = read.metadata["sha256"].as_str().unwrap().to_string();

    let edited = gateway
            .execute(params(
                "edit_file",
                json!({"path": "a.txt", "expected_hash": hash, "edits": [{"old_text": "hello", "new_text": "world"}]}),
            ))
            .await;
    assert!(edited.success);
    assert!(edited.metadata["diff"].as_str().unwrap().contains("-hello"));
    assert!(edited.metadata["diff"].as_str().unwrap().contains("+world"));

    let conflict = gateway
            .execute(params(
                "edit_file",
                json!({"path": "a.txt", "expected_hash": hash, "edits": [{"old_text": "world", "new_text": "again"}]}),
            ))
            .await;
    assert!(!conflict.success);
    assert_eq!(conflict.error.unwrap().code, "EDIT_CONFLICT");

    let overwrite = gateway
        .execute(params(
            "write_file",
            json!({"path": "a.txt", "content": "x"}),
        ))
        .await;
    assert_eq!(overwrite.error.unwrap().code, "EDIT_CONFLICT");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn denies_escape_read_only_and_user_rejection() {
    let root = temp_root("guards");
    let outside = temp_root("outside");
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();

    let allow = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let escaped = format!(
        "../{}/secret.txt",
        outside.file_name().unwrap().to_string_lossy()
    );
    let read = allow
        .execute(params("read_file", json!({"path": escaped})))
        .await;
    assert_eq!(read.error.unwrap().code, "PERMISSION_DENIED");

    let read_only = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
    let denied = read_only
        .execute(params(
            "write_file",
            json!({"path": "x.txt", "content": "x"}),
        ))
        .await;
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");

    let ask = ToolGateway::new(&root, WritePolicy::Ask(Arc::new(DenyGate))).unwrap();
    let rejected = ask
        .execute(params(
            "write_file",
            json!({"path": "x.txt", "content": "x"}),
        ))
        .await;
    assert_eq!(rejected.error.unwrap().code, "APPROVAL_DENIED");
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(outside);
}

#[tokio::test]
async fn run_command_and_write_scope_guards() {
    let root = temp_root("cmd");
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_write_scope(vec!["src/**".into()]);
    let ok = gateway
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", "echo hi"]}),
        ))
        .await;
    assert!(ok.success);
    assert!(ok.content[0].text.contains("hi"));
    assert_eq!(ok.metadata["exit_code"], 0);

    let timeout = gateway
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", "sleep 2"], "timeout_seconds": 1}),
        ))
        .await;
    assert_eq!(timeout.error.unwrap().code, "COMMAND_TIMEOUT");

    let allowed = gateway
        .execute(params(
            "write_file",
            json!({"path": "src/a.txt", "content": "ok"}),
        ))
        .await;
    assert!(allowed.success);
    let denied = gateway
        .execute(params(
            "write_file",
            json!({"path": "other.txt", "content": "no"}),
        ))
        .await;
    assert_eq!(denied.error.unwrap().code, "SCOPE_DENIED");

    let read_only = ToolGateway::new(&root, WritePolicy::Deny).unwrap();
    let shell_denied = read_only
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", "echo hi"]}),
        ))
        .await;
    assert_eq!(shell_denied.error.unwrap().code, "PERMISSION_DENIED");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn shell_edit_guard_flags_inline_writes_but_allows_reads_and_builds() {
    let args = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(
        shell_edit_reason("python3", &args(&["-c", "open('x.txt', 'w').write('x')"])).is_some()
    );
    assert!(shell_edit_reason(
        "node",
        &args(&["-e", "require('fs').writeFileSync('x.txt','x')"])
    )
    .is_some());
    assert!(shell_edit_reason("sh", &args(&["-c", "echo hi > other.txt"])).is_some());
    assert!(shell_edit_reason("bash", &args(&["-lc", "printf 'x' > other.txt"])).is_some());
    assert!(shell_edit_reason("bash", &args(&["-lc", "touch other.txt"])).is_some());
    assert!(shell_edit_reason("bash", &args(&["-lc", "echo hi"])).is_none());
    assert!(
        shell_edit_reason("python3", &args(&["-uc", "open('x.txt','w').write('x')"])).is_some()
    );
    assert!(shell_edit_reason("sed", &args(&["-i", "s/a/b/", "other.txt"])).is_some());
    assert!(shell_edit_reason("tee", &args(&["other.txt"])).is_some());
    assert!(shell_edit_reason(
        "python3",
        &args(&["-c", "import json; print(json.load(open('a.json')))"])
    )
    .is_none());
    assert!(shell_edit_reason("python3", &args(&["-c", "print(2 > 1)"])).is_none());
    assert!(shell_edit_reason("python3", &args(&["scripts/gen.py"])).is_none());
    assert!(shell_edit_reason("sh", &args(&["-c", "echo hi"])).is_none());
    assert!(shell_edit_reason("sh", &args(&["-c", "swift test 2>&1"])).is_none());
    assert!(shell_edit_reason("swift", &args(&["build"])).is_none());
}

#[tokio::test]
async fn scoped_run_command_blocks_shell_redirection_edits() {
    let root = temp_root("cmd-scope-edit");
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_write_scope(vec!["src/**".into()]);
    let blocked = gateway
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", "echo hi > other.txt"]}),
        ))
        .await;
    assert_eq!(blocked.error.unwrap().code, "SCOPE_DENIED");
    assert!(
        !root.join("other.txt").exists(),
        "blocked command must not run"
    );
    let unscoped = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let allowed = unscoped
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", "echo hi > other.txt"]}),
        ))
        .await;
    assert!(allowed.success);
    assert!(root.join("other.txt").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn read_file_chunks_large_files_by_default() {
    let root = temp_root("chunked-read");
    let content: String = (1..=620)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(root.join("big.txt"), &content).unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let first = gateway
        .execute(params("read_file", json!({"path": "big.txt"})))
        .await;
    assert!(first.success);
    assert_eq!(first.content[0].text.lines().count(), DEFAULT_READ_LINES);
    assert!(first.content[0].text.starts_with("line 1\n"));
    assert!(first.content[0].text.ends_with("line 500"));
    assert_eq!(first.metadata["totalLines"], 620);
    assert_eq!(first.metadata["startLine"], 1);
    assert_eq!(first.metadata["endLine"], 500);
    assert_eq!(first.metadata["truncated"], true);
    assert_eq!(first.metadata["nextOffset"], 501);

    let rest = gateway
        .execute(params(
            "read_file",
            json!({"path": "big.txt", "offset": 501}),
        ))
        .await;
    assert!(rest.success);
    assert!(rest.content[0].text.starts_with("line 501\n"));
    assert!(rest.content[0].text.ends_with("line 620"));
    assert_eq!(rest.metadata["endLine"], 620);
    assert_eq!(rest.metadata["truncated"], false);
    assert_eq!(rest.metadata["sha256"], first.metadata["sha256"]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn lists_and_searches_files() {
    let root = temp_root("search");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "fn answer() -> u32 { 42 }\n").unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let list = gateway.execute(params("list_files", json!({}))).await;
    assert!(list.success);
    assert!(list.content[0].text.contains("src/lib.rs"));
    let search = gateway
        .execute(params("search_code", json!({"query": "answer"})))
        .await;
    assert!(search.content[0].text.contains("src/lib.rs:1:"));
    let alternatives = gateway
        .execute(params("search_code", json!({"query": "missing\\|answer"})))
        .await;
    assert!(alternatives.content[0].text.contains("src/lib.rs:1:"));
    let none = gateway
        .execute(params("search_code", json!({"query": "missing_symbol"})))
        .await;
    assert!(none.content[0].text.contains("No matches"));
    let full = gateway
        .execute(params("read_file", json!({"path": "src/lib.rs"})))
        .await;
    let expected_hash = full.metadata["sha256"].as_str().unwrap().to_string();
    let ranged = gateway
        .execute(params(
            "read_file",
            json!({"path": "src/lib.rs", "offset": 1, "limit": 1}),
        ))
        .await;
    assert_eq!(ranged.content[0].text, "fn answer() -> u32 { 42 }");
    assert_eq!(ranged.metadata["startLine"], 1);
    assert_eq!(ranged.metadata["endLine"], 1);
    assert_eq!(ranged.metadata["totalLines"], 1);
    assert_eq!(ranged.metadata["sha256"], expected_hash);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn read_file_caps_huge_single_line_output() {
    let root = temp_root("huge-line");
    let content = "x".repeat(50_000);
    std::fs::write(root.join("min.json"), &content).unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let read = gateway
        .execute(params("read_file", json!({"path": "min.json"})))
        .await;
    assert!(read.success);
    assert_eq!(read.content[0].text.chars().count(), MAX_READ_CHARS);
    assert_eq!(read.metadata["truncated"], true);
    assert_eq!(read.metadata["charCapped"], true);
    assert_eq!(read.metadata["endLine"], 1);
    assert_eq!(read.metadata["nextOffset"], 2);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn runtime_tool_limits_change_budget_without_relaxing_policy() {
    let root = temp_root("runtime-tool-limits");
    let content = "x".repeat(50_000);
    std::fs::write(root.join("min.json"), &content).unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_sandbox_tier(SandboxTier::Strict)
        .with_runtime_tool_limits(999_999, 999_999);
    // max_read_chars clamps to 32_000 (not 999_999) and sandbox tier is untouched.
    let read = gateway
        .execute(params("read_file", json!({"path": "min.json"})))
        .await;
    assert!(read.success);
    assert_eq!(read.content[0].text.chars().count(), 32_000);

    // A smaller budget also takes effect.
    let gateway2 = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_runtime_tool_limits(4_000, 30);
    let read2 = gateway2
        .execute(params("read_file", json!({"path": "min.json"})))
        .await;
    assert_eq!(read2.content[0].text.chars().count(), 4_000);

    // WritePolicy::Deny still denies writes even with runtime limits set (no policy relaxation).
    let deny_gateway = ToolGateway::new(&root, WritePolicy::Deny)
        .unwrap()
        .with_runtime_tool_limits(8_000, 30);
    let denied = deny_gateway
        .execute(params(
            "write_file",
            json!({"path": "x.txt", "content": "hi"}),
        ))
        .await;
    assert!(
        !denied.success,
        "WritePolicy::Deny must not be bypassed by runtime tool limits"
    );
    let _ = std::fs::remove_dir_all(root);
}
#[tokio::test]
async fn records_large_utf8_tool_results_without_panicking() {
    let root = temp_root("utf8");
    std::fs::write(root.join("big.txt"), "中文内容".repeat(2000)).unwrap();
    let storage = Arc::new(forge_store::Storage::open_in_memory().unwrap());
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage, None);
    let read = gateway
        .execute(params("read_file", json!({"path": "big.txt"})))
        .await;
    assert!(read.success);
    assert!(read.content[0].text.contains("中文内容"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn skips_generated_dirs_and_binary_assets_when_listing_and_searching() {
    let root = temp_root("skipbuild");
    std::fs::create_dir_all(root.join(".build/checkouts/many")).unwrap();
    for i in 0..600 {
        std::fs::write(
            root.join(format!(".build/checkouts/many/f{i}.swift")),
            "func hidden() {}\n",
        )
        .unwrap();
    }
    std::fs::create_dir_all(root.join("Sources/Core")).unwrap();
    std::fs::write(
        root.join("Sources/Core/Game.swift"),
        "func runAITurn() {}\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("Sources/App/Resources/art")).unwrap();
    std::fs::write(
        root.join("Sources/App/Resources/art/map.jpg"),
        [0xff, 0xd8, 0xff],
    )
    .unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let list = gateway.execute(params("list_files", json!({}))).await;
    assert!(list.content[0].text.contains("Sources/Core/Game.swift"));
    assert!(!list.content[0].text.contains(".build"));
    assert!(!list.content[0].text.contains("map.jpg"));
    let search = gateway
        .execute(params("search_code", json!({"query": "runAITurn"})))
        .await;
    assert!(search.content[0]
        .text
        .contains("Sources/Core/Game.swift:1:"));
    let hidden = gateway
        .execute(params("search_code", json!({"query": "hidden"})))
        .await;
    assert!(hidden.content[0].text.contains("No matches"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn source_tools_inspect_query_and_batch_reads() {
    let root = temp_root("source-tools");
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let padding = "x".repeat(4000);
    let data = json!({
        "city": {"name": "LuoYang", "population": 100000, "note": padding},
        "officers": [{"id": 1, "name": "Cao Cao"}, {"id": 2, "name": "Liu Bei"}]
    });
    std::fs::write(root.join("data/big.json"), data.to_string()).unwrap();
    std::fs::write(root.join("src/a.rs"), "pub fn alpha() -> u32 {\n    40 + 2\n}\n\nfn private_helper() {}\n\npub struct Army { pub size: u32 }\n").unwrap();
    std::fs::write(
        root.join("src/b.ts"),
        "export function beta() { return 1; }\n",
    )
    .unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();

    let inspect = gateway
        .execute(params("inspect_file", json!({"path": "data/big.json"})))
        .await;
    assert!(inspect.success, "{inspect:?}");
    assert_eq!(inspect.metadata["minified"], true);
    assert!(inspect.content[0].text.contains("query_json"));
    assert!(inspect.content[0].text.len() < data.to_string().len());

    let queried = gateway
        .execute(params(
            "query_json",
            json!({"path": "data/big.json", "query": "luoyang"}),
        ))
        .await;
    assert!(queried.success, "{queried:?}");
    assert!(queried.content[0].text.contains("/city/name"));
    assert!(queried.content[0].text.contains("LuoYang"));
    assert!(queried.content[0].text.len() < data.to_string().len() / 2);
    let pointed = gateway
        .execute(params(
            "query_json",
            json!({"path": "data/big.json", "pointer": "/officers/1/name"}),
        ))
        .await;
    assert!(pointed.content[0].text.contains("Liu Bei"));
    let missing = gateway
        .execute(params(
            "query_json",
            json!({"path": "data/big.json", "pointer": "/nope"}),
        ))
        .await;
    assert_eq!(missing.error.unwrap().code, "NOT_FOUND");

    let batch = gateway
        .execute(params(
            "read_files",
            json!({"paths": [{"path": "src/a.rs", "limit": 2}, {"path": "src/b.ts"}]}),
        ))
        .await;
    assert!(batch.success, "{batch:?}");
    assert!(batch.content[0].text.contains("=== src/a.rs ==="));
    assert!(batch.content[0].text.contains("pub fn alpha"));
    assert!(batch.content[0].text.contains("=== src/b.ts ==="));
    assert_eq!(
        batch.metadata["files"][0]["sha256"].as_str().unwrap().len(),
        64
    );

    let ranges = gateway
        .execute(params(
            "read_ranges",
            json!({"ranges": [{"path": "src/a.rs", "start_line": 2, "end_line": 3}]}),
        ))
        .await;
    assert!(ranges.success, "{ranges:?}");
    assert!(ranges.content[0].text.contains("2:     40 + 2"));
    assert!(ranges.content[0].text.contains("3: }"));

    let outline = gateway
        .execute(params("get_file_outline", json!({"path": "src/a.rs"})))
        .await;
    assert!(outline.success, "{outline:?}");
    assert!(outline.content[0].text.contains("alpha"));
    assert!(outline.content[0].text.contains("Army"));

    let symbols = gateway
        .execute(params(
            "read_symbols",
            json!({"path": "src/a.rs", "symbols": ["alpha"]}),
        ))
        .await;
    assert!(symbols.success, "{symbols:?}");
    assert!(symbols.content[0].text.contains("40 + 2"));
    assert!(!symbols.content[0].text.contains("private_helper"));

    let api = gateway
        .execute(params("get_public_api", json!({"path": "src"})))
        .await;
    assert!(api.success, "{api:?}");
    assert!(api.content[0].text.contains("pub fn alpha"));
    assert!(api.content[0].text.contains("beta"));
    assert!(!api.content[0].text.contains("private_helper"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn repeated_read_is_deduplicated_until_forced_or_changed() {
    let root = temp_root("dedup");
    std::fs::write(root.join("notes.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let first = gateway
        .execute(params("read_file", json!({"path": "notes.txt"})))
        .await;
    assert!(first.success);
    assert!(first.content[0].text.contains("beta"));
    let hash = first.metadata["sha256"].as_str().unwrap().to_string();
    let second = gateway
        .execute(params("read_file", json!({"path": "notes.txt"})))
        .await;
    assert!(second.success);
    assert!(second.content[0].text.starts_with("[unchanged read]"));
    assert_eq!(second.metadata["deduplicated"], true);
    assert_eq!(second.metadata["sha256"], hash);
    let forced = gateway
        .execute(params(
            "read_file",
            json!({"path": "notes.txt", "force": true}),
        ))
        .await;
    assert!(forced.content[0].text.contains("beta"));
    // a different session still receives the content
    let mut other = params("read_file", json!({"path": "notes.txt"}));
    other.session_id = "other-session".into();
    let other_read = gateway.execute(other).await;
    assert!(other_read.content[0].text.contains("beta"));
    // an edit changes the hash so the next read returns fresh content
    let written = gateway
        .execute(params(
            "write_file",
            json!({"path": "notes.txt", "content": "updated\n", "expected_hash": hash}),
        ))
        .await;
    assert!(written.success);
    let after = gateway
        .execute(params("read_file", json!({"path": "notes.txt"})))
        .await;
    assert!(after.content[0].text.contains("updated"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn references_are_read_only_and_commands_are_validated() {
    let root = temp_root("refs");
    std::fs::create_dir_all(root.join(".ref/legacy/src")).unwrap();
    std::fs::write(
        root.join(".ref/legacy/src/game.c"),
        "int main() { return 0; }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join(".agent")).unwrap();
    std::fs::write(
        root.join(".agent/project.toml"),
        "[[references]]\nid = \"legacy\"\npath = \".ref/legacy\"\nkind = \"source\"\n",
    )
    .unwrap();
    let config = forge_environment::load_config(&root).unwrap();
    let refs = forge_environment::ReferenceRegistry::from_config(&root, &config).unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_environment(
            config,
            Some(refs),
            forge_environment::ProcessSupervisor::in_memory(),
            None,
        );

    let listing = gateway
        .execute(params("read_reference", json!({"id": "legacy"})))
        .await;
    assert!(listing.success, "{listing:?}");
    assert!(listing.content[0].text.contains("src/game.c"));
    let file = gateway
        .execute(params(
            "read_reference",
            json!({"id": "legacy", "path": "src/game.c"}),
        ))
        .await;
    assert!(file.success, "{file:?}");
    assert!(file.content[0].text.contains("int main()"));
    let escape = gateway
        .execute(params(
            "read_reference",
            json!({"id": "legacy", "path": "../secret"}),
        ))
        .await;
    assert_eq!(escape.error.unwrap().code, "NOT_FOUND");

    let denied = gateway
        .execute(params(
            "write_file",
            json!({"path": ".ref/legacy/new.c", "content": "x"}),
        ))
        .await;
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
    let read = gateway
        .execute(params(
            "read_file",
            json!({"path": ".ref/legacy/src/game.c"}),
        ))
        .await;
    let hash = read.metadata["sha256"].as_str().unwrap().to_string();
    let edit_denied = gateway
            .execute(params("edit_file", json!({"path": ".ref/legacy/src/game.c", "expected_hash": hash, "edits": [{"old_text": "0", "new_text": "1"}]})))
            .await;
    assert_eq!(edit_denied.error.unwrap().code, "PERMISSION_DENIED");

    let invalid = gateway
        .execute(params(
            "run_command",
            json!({"program": "nsh", "args": ["test", "--target", "ios", "--width", "402"]}),
        ))
        .await;
    assert_eq!(invalid.error.unwrap().code, "INVALID_ARGS");
    let cache = gateway
        .execute(params(
            "run_command",
            json!({"program": "sh", "args": ["-c", "mv ~/.cargo/targets/shared-deps /tmp/x"]}),
        ))
        .await;
    assert_eq!(cache.error.unwrap().code, "PERMISSION_DENIED");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn repeated_failing_commands_are_blocked_until_an_edit_resets_the_probe_ledger() {
    let root = temp_root("probe-limit");
    std::fs::write(root.join("file.txt"), "v1\n").unwrap();
    let gateway = ToolGateway::new(&root, WritePolicy::Allow).unwrap();
    let failing = json!({"program": "sh", "args": ["-c", "exit 2"]});
    for _ in 0..3 {
        let out = gateway
            .execute(params("run_command", failing.clone()))
            .await;
        assert_eq!(out.metadata["exit_code"], 2);
    }
    let blocked = gateway
        .execute(params("run_command", failing.clone()))
        .await;
    assert_eq!(blocked.error.unwrap().code, "PROBE_LIMIT");

    let read = gateway
        .execute(params("read_file", json!({"path": "file.txt"})))
        .await;
    let hash = read.metadata["sha256"].as_str().unwrap().to_string();
    let edit = gateway
            .execute(params("edit_file", json!({"path": "file.txt", "expected_hash": hash, "edits": [{"old_text": "v1", "new_text": "v2"}]})))
            .await;
    assert!(edit.success);
    let allowed = gateway.execute(params("run_command", failing)).await;
    assert_eq!(
        allowed.metadata["exit_code"], 2,
        "an edit resets probe limits: {allowed:?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

struct AnswerGate;
#[async_trait]
impl UserQuestionGate for AnswerGate {
    async fn ask(&self, request: &UserQuestionRequest) -> String {
        assert_eq!(request.question, "Which option?");
        assert_eq!(request.options, vec!["A".to_string(), "B".to_string()]);
        assert!(request.allow_free_text);
        "Option B".into()
    }
}

#[tokio::test]
async fn ask_user_requires_question_and_returns_gate_answer_or_fallback() {
    let root = temp_root("ask-user");
    let invalid = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .execute(params("ask_user", json!({"question": "  "})))
        .await;
    assert_eq!(invalid.error.unwrap().code, "INVALID_ARGUMENT");

    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_question_gate(Arc::new(AnswerGate));
    let answered = gateway
        .execute(params(
            "ask_user",
            json!({"question": "Which option?", "options": ["A", "B"]}),
        ))
        .await;
    assert!(answered.success);
    assert!(answered.content[0].text.contains("Option B"));
    assert_eq!(answered.metadata["answer"], "Option B");

    let fallback = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .execute(params("ask_user", json!({"question": "Which option?"})))
        .await;
    assert!(fallback.success);
    assert!(fallback.content[0].text.contains("no interactive user"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn checkpoint_dir_records_pre_edit_backups_once_per_file() {
    let root = temp_root("checkpoint-root");
    let store = temp_root("checkpoint-store");
    let storage = Arc::new(forge_store::Storage::open_in_memory().unwrap());
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage, Some(forge_domain::RunId::from("run-1")))
        .with_checkpoint_dir(store.clone());
    let created = gateway
        .execute(params(
            "write_file",
            json!({"path": "new.txt", "content": "v1"}),
        ))
        .await;
    assert!(created.success);
    let read = gateway
        .execute(params("read_file", json!({"path": "new.txt"})))
        .await;
    let hash = read.metadata["sha256"].as_str().unwrap().to_string();
    let edited = gateway
            .execute(params(
                "edit_file",
                json!({"path": "new.txt", "expected_hash": hash, "edits": [{"old_text": "v1", "new_text": "v2"}]}),
            ))
            .await;
    assert!(edited.success);
    let read = gateway
        .execute(params("read_file", json!({"path": "new.txt"})))
        .await;
    let hash = read.metadata["sha256"].as_str().unwrap().to_string();
    let edited_again = gateway
            .execute(params(
                "edit_file",
                json!({"path": "new.txt", "expected_hash": hash, "edits": [{"old_text": "v2", "new_text": "v3"}]}),
            ))
            .await;
    assert!(edited_again.success);

    let run_dir = store.join("run-1");
    let manifest: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(run_dir.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest.len(), 1, "one entry per file: {manifest:?}");
    assert_eq!(manifest[0]["path"], "new.txt");
    assert_eq!(manifest[0]["existed"], false);
    let history: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(run_dir.join("history.json")).unwrap())
            .unwrap();
    assert_eq!(history.len(), 3, "one entry per write: {history:?}");
    assert_eq!(history[0]["step"], 1);
    assert_eq!(history[0]["existed"], false);
    assert_eq!(history[0]["tool"], "write_file");
    assert_eq!(history[1]["step"], 2);
    assert_eq!(history[1]["existed"], true);
    assert_eq!(history[1]["tool"], "edit_file");
    assert_eq!(
        std::fs::read_to_string(run_dir.join("history/2.bak")).unwrap(),
        "v1"
    );
    assert_eq!(
        std::fs::read_to_string(run_dir.join("history/3.bak")).unwrap(),
        "v2"
    );
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(store);
}

struct DelayedApproveGate;
#[async_trait]
impl ApprovalGate for DelayedApproveGate {
    async fn approve(&self, _request: &ApprovalRequest) -> bool {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        true
    }
}

#[tokio::test]
async fn parallel_same_file_edits_never_silently_overwrite_each_other() {
    let root = temp_root("parallel-edit-lock");
    std::fs::write(root.join("shared.txt"), "line-a\nline-b\n").unwrap();
    let gateway = Arc::new(
        ToolGateway::new(&root, WritePolicy::Ask(Arc::new(DelayedApproveGate))).unwrap(),
    );
    let read = gateway
        .execute(params("read_file", json!({"path": "shared.txt"})))
        .await;
    let hash = read.metadata["sha256"].as_str().unwrap().to_string();

    let g1 = gateway.clone();
    let g2 = gateway.clone();
    let h1 = hash.clone();
    let h2 = hash.clone();
    let (r1, r2) = tokio::join!(
        g1.execute(params(
            "edit_file",
            json!({"path": "shared.txt", "expected_hash": h1, "edits": [{"old_text": "line-a", "new_text": "LINE-A"}]}),
        )),
        g2.execute(params(
            "edit_file",
            json!({"path": "shared.txt", "expected_hash": h2, "edits": [{"old_text": "line-b", "new_text": "LINE-B"}]}),
        )),
    );
    assert_ne!(
        r1.success, r2.success,
        "exactly one concurrent edit with the same hash must succeed and the other must fail with EDIT_CONFLICT: r1={r1:?} r2={r2:?}"
    );
    let failed = if !r1.success { r1 } else { r2 };
    assert_eq!(failed.error.unwrap().code, "EDIT_CONFLICT");

    // clear_read_ledger forces fresh read after compaction.
    gateway.clear_read_ledger("s1");
    let reread = gateway
        .execute(params("read_file", json!({"path": "shared.txt"})))
        .await;
    assert!(reread.success);
    assert_ne!(reread.metadata["deduplicated"], json!(true));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn worker_tool_names_keeps_core_set_lean_and_excludes_forbidden_tools() {
    let base = worker_tool_names(false, false);
    assert!(base.len() <= 8, "worker toolset should stay lean: {base:?}");
    for graph_tool in ["codegraph_context", "codegraph_impact", "engineering_context"] {
        assert!(!base.iter().any(|t| t == graph_tool), "codegraph tools are plugin-provided: {base:?}");
        assert!(
            !readonly_mission_tool_names().iter().any(|t| t == graph_tool),
            "readonly base excludes plugin tools"
        );
    }
    let plugins = PluginTools::builtin_default();
    let mut with_plugins = base.clone();
    plugins.extend_tools(&mut with_plugins, false);
    for graph_tool in ["codegraph_context", "codegraph_impact", "engineering_context"] {
        assert!(with_plugins.iter().any(|t| t == graph_tool), "enabled codegraph plugin adds {graph_tool}");
    }
    for required in ["read_file", "edit_file", "write_file", "search_code", "list_files", "run_command"] {
        assert!(base.iter().any(|t| t == required), "missing core tool {required}");
    }
    for forbidden in ["submit_plan", "ask_user", "screenshot", "web_search", "mcp_call", "team_publish"] {
        assert!(!base.iter().any(|t| t == forbidden), "unexpected bloated tool {forbidden}");
    }
    let with_extras = worker_tool_names(true, true);
    assert!(with_extras.iter().any(|t| t == "mcp_call"));
    assert!(with_extras.iter().any(|t| t == "memory_search"));
}

struct PlanGate {
    approved: bool,
}
#[async_trait]
impl PlanApprovalGate for PlanGate {
    async fn review(&self, plan: &Value, run_id: Option<&str>) -> PlanDecision {
        assert_eq!(plan["objective"], "Ship feature");
        assert_eq!(run_id, Some("run-plan"));
        PlanDecision {
            approved: self.approved,
            feedback: if self.approved {
                String::new()
            } else {
                "split the task".into()
            },
        }
    }
}

#[tokio::test]
async fn submit_plan_waits_for_gate_decision_and_records_only_approved_plans() {
    let root = temp_root("plan-gate");
    let storage = Arc::new(forge_store::Storage::open_in_memory().unwrap());
    let plan = json!({
        "objective": "Ship feature",
        "acceptanceCriteria": [],
        "tasks": [{
            "localId": "a",
            "objective": "Do A",
            "dependsOn": [],
            "skills": [],
            "writeScope": ["src/**"],
            "acceptanceIds": []
        }]
    });
    let reject = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage.clone(), Some(forge_domain::RunId::from("run-plan")))
        .with_plan_gate(Arc::new(PlanGate { approved: false }));
    let rejected = reject.execute(params("submit_plan", plan.clone())).await;
    assert_eq!(rejected.error.unwrap().code, "PLAN_REJECTED");
    assert!(storage.latest_plan_revision("run-plan").unwrap().is_none());

    let approve = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage.clone(), Some(forge_domain::RunId::from("run-plan")))
        .with_plan_gate(Arc::new(PlanGate { approved: true }));
    let accepted = approve.execute(params("submit_plan", plan)).await;
    assert!(accepted.success);
    assert_eq!(accepted.metadata["approved"], true);
    assert!(storage.latest_plan_revision("run-plan").unwrap().is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn workspace_files_skips_build_dirs_and_returns_sorted_relative_paths() {
    let root = temp_root("workspace-files");
    std::fs::create_dir_all(root.join("src/nested")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir_all(root.join("target/debug")).unwrap();
    std::fs::write(root.join("src/b.rs"), "b").unwrap();
    std::fs::write(root.join("src/nested/a.ts"), "a").unwrap();
    std::fs::write(root.join("README.md"), "# r").unwrap();
    std::fs::write(root.join("image.png"), "x").unwrap();
    std::fs::write(root.join("node_modules/pkg/index.js"), "x").unwrap();
    std::fs::write(root.join("target/debug/app"), "x").unwrap();
    let files = workspace_files(&root, 100);
    assert_eq!(files, vec!["README.md", "src/b.rs", "src/nested/a.ts"]);
    assert_eq!(workspace_files(&root, 1), vec!["README.md"]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn approved_delegation_reports_the_committed_revision_and_fences_late_tools() {
    use std::sync::atomic::AtomicBool;

    struct Delegate {
        storage: Arc<Storage>,
        dispatched: AtomicBool,
    }

    #[async_trait]
    impl PlanApprovalGate for Delegate {
        async fn review(&self, _: &Value, _: Option<&str>) -> PlanDecision {
            PlanDecision {
                approved: true,
                feedback: String::new(),
            }
        }

        async fn after_approval(
            &self,
            plan: &forge_domain::planning::ProposedPlan,
            revision: i64,
        ) -> Result<Option<Value>, String> {
            let (saved, raw) = self
                .storage
                .latest_plan_revision("parent")
                .unwrap()
                .unwrap();
            assert_eq!(saved, revision);
            assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), json!(plan));
            assert!(!self.dispatched.swap(true, Ordering::SeqCst));
            Ok(Some(json!({"status":"completed", "missionId":"child"})))
        }

        fn tools_closed(&self) -> bool {
            self.dispatched.load(Ordering::SeqCst)
        }
    }

    let root = temp_root("delegation");
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let gateway = ToolGateway::new(&root, WritePolicy::Allow)
        .unwrap()
        .with_storage(storage.clone(), Some(forge_domain::RunId::from("parent")))
        .with_plan_gate(Arc::new(Delegate {
            storage,
            dispatched: AtomicBool::new(false),
        }));
    let plan = json!({"objective":"Build", "acceptanceCriteria":[],
        "tasks":[{"localId":"A", "objective":"Build A", "writeScope":["a.rs"]}]});
    let done = gateway.execute(params("submit_plan", plan.clone())).await;
    assert_eq!(done.metadata["delegation"]["missionId"], "child");
    let duplicate = gateway.execute(params("submit_plan", plan)).await;
    assert_eq!(duplicate.error.unwrap().code, "TURN_DELEGATED");
    let late = gateway
        .execute(params(
            "write_file",
            json!({"path":"a.rs", "content":"repeat"}),
        ))
        .await;
    assert_eq!(late.error.unwrap().code, "TURN_DELEGATED");
    assert!(!root.join("a.rs").exists());
    let _ = std::fs::remove_dir_all(root);
}
