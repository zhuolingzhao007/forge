use crate::compact::compact_thread_route;
use crate::instructions::workspace_instruction_files;
use crate::ui_live::{insert_live_run, pending_approvals, pending_plans, pending_questions};
use forge_protocol::desktop::decode;
use forge_store::NewEvent;
use crate::ui_live::ApprovalDecision;
    use super::*;

    #[test]
    fn summarizes_tool_arguments_for_rows() {
        assert_eq!(summarize_args("read_file", &json!({"path": "src/lib.rs"})), "src/lib.rs");
        assert_eq!(
            summarize_args("edit_file", &json!({"path": "src/lib.rs", "edits": [{"old_text":"a","new_text":"b"}]})),
            "src/lib.rs · 1 edit"
        );
        assert_eq!(summarize_args("edit_file", &json!({"path": "a.rs", "edits": [{}, {}]})), "a.rs · 2 edits");
        assert_eq!(summarize_args("search_code", &json!({"query": "fn main", "path": "src"})), "\"fn main\" src");
        assert_eq!(summarize_args("list_files", &json!({})), ".");
        assert_eq!(summarize_args("run_command", &json!({"program": "cargo", "args": ["test"]})), "cargo test");
        assert_eq!(
            summarize_args("read_files", &json!({"paths": [{"path": "a.rs"}, {"path": "b.rs"}]})),
            "a.rs +1"
        );
        assert_eq!(
            summarize_args("read_ranges", &json!({"ranges": [{"path": "a.rs", "start_line": 10, "end_line": 20}]})),
            "a.rs:10-20"
        );
        assert_eq!(
            summarize_args("query_json", &json!({"path": "data.json", "query": "orders"})),
            "data.json · \"orders\""
        );
        assert_eq!(
            summarize_args("read_symbols", &json!({"path": "lib.rs", "symbols": ["foo", "bar"]})),
            "lib.rs · foo, bar"
        );
        assert_eq!(summarize_args("codegraph_context", &json!({"symbol": "login"})), "login");
        assert_eq!(
            summarize_args("read_reference", &json!({"id": "sanguo", "path": "src/game.ts"})),
            "sanguo · src/game.ts"
        );
        assert_eq!(
            summarize_args("ctx_execute", &json!({"language": "shell", "code": "printf hi"})),
            "shell · printf hi"
        );
        assert_eq!(
            summarize_args("ctx_execute", &json!({"language": "python", "code": "print(1)", "intent": "count rows"})),
            "python · count rows"
        );
        assert_eq!(
            summarize_args("ctx_batch", &json!({"commands": ["a", "b"], "queries": ["cache miss"]})),
            "2 commands · \"cache miss\""
        );
        assert_eq!(summarize_args("ctx_index", &json!({"path": "large.log"})), "large.log");
        assert_eq!(summarize_args("ctx_index", &json!({"text": "x", "label": "note"})), "note");
        assert_eq!(summarize_args("ctx_search", &json!({"query": "needle", "label": "log"})), "\"needle\" log");
        assert_eq!(summarize_args("ctx_purge", &json!({"all": true})), "all sources");
    }

    #[test]
    fn icon_markup_draws_with_current_color() {
        let folder = icon_markup("folder");
        assert!(folder.starts_with("<svg"));
        assert!(folder.contains("stroke=\"currentColor\""));
        assert!(folder.contains("<path"));
        assert!(icon_markup("does-not-exist").contains("<circle"));
        assert!(icon_markup("trash-2").contains("<line"));
        assert!(icon_markup("sparkles").contains("<path"));
    }

    #[test]
    fn ui_settings_round_trip() {
        let dir = std::env::temp_dir().join(format!("forge-ui-settings-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = UiSettings {
            model: Some("magpie::anyrouter/claude-opus-5-5[1M]".into()),
            project_id: Some("project-1".into()),
            theme: Some("dark".into()),
            show_shortcut_hints: Some(true),
            thinking_level: Some("high".into()),
            sandbox_tier: Some("strict".into()),
            onboarding_done: Some(true),
            mission_confirm_mode: None,
            ..UiSettings::default()
        };
        save_ui_settings(&dir, &settings).unwrap();
        let loaded = load_ui_settings(&dir);
        assert_eq!(loaded.model.as_deref(), Some("magpie::anyrouter/claude-opus-5-5[1M]"));
        assert_eq!(loaded.project_id.as_deref(), Some("project-1"));
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.show_shortcut_hints, Some(true));
        assert_eq!(loaded.thinking_level.as_deref(), Some("high"));
        assert_eq!(loaded.sandbox_tier.as_deref(), Some("strict"));
        assert_eq!(loaded.onboarding_done, Some(true));
        let json = settings_json(&loaded, true);
        assert_eq!(json["model"], "magpie::anyrouter/claude-opus-5-5[1M]");
        assert_eq!(json["contextMode"], true);
        assert_eq!(json["showShortcutHints"], true);
        assert_eq!(json["thinkingLevel"], "high");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn events_policy_uses_persisted_thread_for_incomplete_run() {
        let base = std::env::temp_dir().join(format!("forge-events-policy-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let first = forge
            .runs
            .create_run(&project.id, "first", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        let second = forge
            .runs
            .create_run(&project.id, "follow-up", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        forge.storage.set_run_thread_id(first.id.as_str(), first.id.as_str()).unwrap();
        forge.storage.set_run_thread_id(second.id.as_str(), first.id.as_str()).unwrap();
        save_thread_policy(&data_dir, first.id.as_str(), "readonly").unwrap();
        // The second run has no agent.transcript event yet (in-flight / interrupted).
        let detail: Value = serde_json::from_str(&events_json(&forge, second.id.as_str()).unwrap()).unwrap();
        assert_eq!(detail["approvalPolicy"], "readonly");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn start_run_rejects_unsafe_thread_id() {
        let base = std::env::temp_dir().join(format!("forge-start-run-thread-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let err = start_run(
            &data_dir,
            decode(&json!({"workspace": root.to_string_lossy(), "prompt": "hi", "threadId": "../escape"})).unwrap(),
        );
        assert!(err.is_err());
        let err = start_run(
            &data_dir,
            decode(&json!({"workspace": root.to_string_lossy(), "prompt": "hi", "thinkingLevel": "max"})).unwrap(),
        );
        assert!(err.is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn events_expose_conversation_model_and_thinking() {
        let base = std::env::temp_dir().join(format!("forge-events-model-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "model restore", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        forge.storage.set_run_thread_id(run.id.as_str(), run.id.as_str()).unwrap();
        forge
            .storage
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "agent.transcript".into(),
                payload_json: json!({
                    "text": "ok",
                    "sessionId": format!("session-{}", run.id),
                    "threadId": run.id.to_string(),
                    "modelRef": {"provider": "magpie", "id": "workbuddy-ai/deepseek-v4.1-flash"},
                    "thinkingLevel": "high",
                })
                .to_string(),
            })
            .unwrap();
        let detail: Value = serde_json::from_str(&events_json(&forge, run.id.as_str()).unwrap()).unwrap();
        assert_eq!(detail["modelRef"]["provider"], "magpie");
        assert_eq!(detail["modelRef"]["id"], "workbuddy-ai/deepseek-v4.1-flash");
        assert_eq!(detail["thinkingLevel"], "high");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn thread_policy_round_trip_and_validation() {
        let dir = std::env::temp_dir().join(format!("forge-thread-policy-{}", now_ms()));
        assert_eq!(load_thread_policy(&dir, "thread-1"), "allow");
        save_thread_policy(&dir, "thread-1", "ask").unwrap();
        assert_eq!(load_thread_policy(&dir, "thread-1"), "ask");
        assert_eq!(load_thread_policy(&dir, "thread-2"), "allow");
        assert!(save_thread_policy(&dir, "thread-1", "bogus").is_err());
        assert!(save_thread_policy(&dir, "../escape", "ask").is_err());
        save_thread_policy(&dir, "thread-1", "readonly").unwrap();
        assert_eq!(load_thread_policy(&dir, "thread-1"), "readonly");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn approval_gate_waits_for_user_decision() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let run_id = format!("approval-test-{}", now_ms());
            let gate = UiApprovalGate { run_id: run_id.clone(), data_dir: None, thread_id: None };
            let req = ApprovalRequest {
                tool: "write_file".into(),
                path: Some("src/main.rs".into()),
                summary: "write src/main.rs".into(),
                run_id: Some(run_id.clone()),
                detail: None,
            };
            let handle = tokio::spawn(async move { gate.approve(&req).await });
            let mut id = None;
            for _ in 0..100 {
                if let Ok(map) = pending_approvals().lock() {
                    if let Some((key, _)) = map.iter().find(|(_, entry)| entry.run_id == run_id) {
                        id = Some(key.clone());
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let id = id.expect("pending approval registered");
            let entry = pending_approvals().lock().unwrap().remove(&id).unwrap();
            entry.sender.send(ApprovalDecision { allow: true, remember: false }).unwrap();
            assert!(handle.await.unwrap());
        });
    }

    #[test]
    fn open_path_allows_project_roots_and_files_but_not_outside() {
        let root = Path::new("/tmp/forge-project");
        let data = Path::new("/tmp/forge-data");
        let roots = vec![root.to_path_buf()];
        assert!(open_path_allowed(data, data, &roots));
        assert!(open_path_allowed(root, data, &roots));
        assert!(open_path_allowed(&root.join("src/lib.rs"), data, &roots));
        assert!(!open_path_allowed(Path::new("/tmp/forge-project-other/x"), data, &roots));
        assert!(!open_path_allowed(Path::new("/etc/passwd"), data, &roots));
        // Prefix match must be path-component aware, not string-prefix.
        assert!(!open_path_allowed(Path::new("/tmp/forge-project-evil/x"), data, &roots));
    }

    #[test]
    fn live_poll_filters_snapshots_and_repeats_terminal_frames() {
        let id = "live-poll-test";
        insert_live_run(id, "sid".into(), "thread".into(), "running");
        let poll = |body: Value| -> Value {
            serde_json::from_str(&handle("/live", &body.to_string()).unwrap()).unwrap()
        };
        let initial = poll(json!({}));
        let revision = &initial["runs"][id]["revision"];
        assert!(revision.is_number());
        assert_eq!(poll(json!({"runIds": []}))["runs"], json!({}));
        let query = json!({"runIds": [id, "missing"], "since": {(id): revision}});
        let idle = poll(query.clone());
        assert_eq!(idle["runs"], json!({}));
        assert!(idle["unchanged"][id].is_number());
        assert!(idle["unchanged"].get("missing").is_none());

        update_live(id, |run| run.push_text("result"));
        let changed = poll(query.clone());
        assert_eq!(changed["runs"][id]["text"], "result");
        update_live(id, |run| {
            run.running = false;
            run.save_failed = true;
        });
        let mut retry = query.clone();
        retry["since"][id] = poll(query)["runs"][id]["revision"].clone();
        let finished = poll(retry);
        assert_eq!(finished["runs"][id]["saveFailed"], true);
        live_map().lock().unwrap().remove(id);
        assert!(handle("/live", r#"{"runIds":[false]}"#).is_err());
    }

    #[test]
    fn live_run_segments_keep_chronological_order() {
        let mut live = LiveRun::new("session-1".into(), "thread-1".into());
        live.push_text("first ");
        live.push_text("part");
        live.push_thinking("reasoning");
        live.push_tool(LiveTool {
            id: "call-1".into(),
            name: "read_file".into(),
            arg: "src/lib.rs".into(),
            state: "running".into(),
            duration_ms: 0,
            started_at_ms: 0,
            output: String::new(),
            error: String::new(),
            diff: String::new(),
            path: String::new(),
        });
        live.push_text("second");
        let segments = live.segments_json();
        assert_eq!(segments.len(), 4);
        assert_eq!(segments[0], json!({"type": "text", "text": "first part"}));
        assert_eq!(segments[1], json!({"type": "thinking", "text": "reasoning"}));
        assert_eq!(segments[2]["type"], "tool");
        assert_eq!(segments[2]["toolCallId"], "call-1");
        assert_eq!(segments[2]["name"], "read_file");
        assert_eq!(segments[3], json!({"type": "text", "text": "second"}));
        assert_eq!(live.text, "first partsecond");
        assert_eq!(live.json()["segments"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn events_expose_transcript_segments_and_tool_call_ids() {
        let base = std::env::temp_dir().join(format!("forge-events-segments-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "segments", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        forge.storage.set_run_thread_id(run.id.as_str(), run.id.as_str()).unwrap();
        forge
            .storage
            .insert_tool_call(&forge_store::ToolCallRecord {
                id: "tc-1".into(),
                session_id: "session-x".into(),
                run_id: Some(run.id.to_string()),
                invocation_id: Some("inv-1".into()),
                tool_call_id: Some("call-1".into()),
                name: "read_file".into(),
                arguments_json: json!({"path": "src/lib.rs"}).to_string(),
                result_json: json!({"content": [{"type": "text", "text": "ok"}], "metadata": {}}).to_string(),
                success: true,
                duration_ms: 12,
                created_at: 1,
            })
            .unwrap();
        forge
            .storage
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "agent.transcript".into(),
                payload_json: json!({
                    "text": "firstsecond",
                    "segments": [
                        {"type": "text", "text": "first"},
                        {"type": "tool", "toolCallId": "call-1", "name": "read_file", "arg": "src/lib.rs"},
                        {"type": "text", "text": "second"}
                    ],
                    "sessionId": format!("session-{}", run.id),
                    "threadId": run.id.to_string(),
                    "thinkingLevel": "medium",
                })
                .to_string(),
            })
            .unwrap();
        let detail: Value = serde_json::from_str(&events_json(&forge, run.id.as_str()).unwrap()).unwrap();
        assert_eq!(detail["segments"].as_array().unwrap().len(), 3);
        assert_eq!(detail["segments"][1]["toolCallId"], "call-1");
        assert_eq!(detail["toolCalls"][0]["toolCallId"], "call-1");
        assert_eq!(detail["transcript"], "firstsecond");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn workspace_instructions_load_project_rules_in_order_and_cap_size() {
        let dir = std::env::temp_dir().join(format!("forge-project-rules-{}", now_ms()));
        std::fs::create_dir_all(dir.join(".agent")).unwrap();
        std::fs::write(dir.join("AGENTS.md"), "Use two-space indent.\n").unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "Always run tests.\n").unwrap();
        std::fs::write(dir.join(".agent/memory.md"), "Known pitfall: cache.\n").unwrap();
        let rules = crate::instructions::workspace_instructions(&dir);
        assert_eq!(
            rules.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
            vec!["AGENTS.md", "CLAUDE.md", ".agent/memory.md"]
        );
        assert!(rules[0].1.contains("two-space"));
        let items = crate::instructions::project_instruction_items(&dir, 85);
        assert_eq!(items.len(), 3);
        assert!(items[0].content.contains("Project instructions from AGENTS.md"));

        // Duplicate content is skipped and oversized files are bounded.
        std::fs::write(dir.join("CLAUDE.md"), "Use two-space indent.\n").unwrap();
        std::fs::write(dir.join(".agent/memory.md"), "x".repeat(20_000)).unwrap();
        let capped = crate::instructions::workspace_instructions(&dir);
        assert_eq!(capped.len(), 2);
        let total: usize = capped.iter().map(|(_, body)| body.chars().count()).sum();
        assert!(total <= 16_002, "instructions exceeded cap: {total}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_instruction_files_are_relevant_selected_compressed_and_indexed() {
        let dir = std::env::temp_dir().join(format!("forge-nested-rules-{}", now_ms()));
        std::fs::create_dir_all(dir.join("packages/foo/src")).unwrap();
        std::fs::create_dir_all(dir.join("packages/bar")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/x")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("AGENTS.md"), "Root rule: use pnpm.\n").unwrap();
        let mut foo = String::from("# Foo package\nUse React.\n");
        for i in 0..200 {
            foo.push_str(&format!("example line {i}: some verbose description.\n"));
        }
        foo.push_str("禁止直接修改 dist 目录。\n");
        std::fs::write(dir.join("packages/foo/AGENTS.md"), &foo).unwrap();
        std::fs::write(dir.join("packages/bar/CLAUDE.md"), "# Bar\n必须写测试。\n").unwrap();
        std::fs::write(dir.join("node_modules/x/AGENTS.md"), "should be ignored\n").unwrap();
        std::fs::write(dir.join(".git/AGENTS.md"), "should be ignored\n").unwrap();

        let all: Vec<String> = handlers::workspace_instruction_files(&dir).into_iter().map(|f| f.name).collect();
        assert!(all.contains(&"AGENTS.md".to_string()));
        assert!(all.contains(&"packages/foo/AGENTS.md".to_string()));
        assert!(all.contains(&"packages/bar/CLAUDE.md".to_string()));
        assert!(!all.iter().any(|n| n.contains("node_modules") || n.starts_with(".git")));

        let foo_only = handlers::workspace_instruction_files_for(&dir, &["packages/foo/src/a.ts".to_string()]);
        let names: Vec<String> = foo_only.iter().map(|f| f.name.clone()).collect();
        assert!(names.contains(&"packages/foo/AGENTS.md".to_string()));
        assert!(!names.contains(&"packages/bar/CLAUDE.md".to_string()));
        let foo_file = foo_only.iter().find(|f| f.name == "packages/foo/AGENTS.md").unwrap();
        assert!(foo_file.truncated);
        assert!(foo_file.injected_chars <= crate::instructions::MAX_NESTED_FILE_CHARS);
        let _ = handlers::extract_relevant_paths("src/lib.rs");
        assert!(foo_file.content.contains("禁止直接修改 dist 目录"), "compressed rules keep normative lines: {}", foo_file.content);
        assert!(foo_file.content.contains("# Foo package"));
        assert!(!foo_file.content.contains("example line 100"), "verbose examples should be dropped");

        let glob = handlers::workspace_instruction_files_for(&dir, &["packages/foo/**".to_string()]);
        assert!(glob.iter().any(|f| f.name == "packages/foo/AGENTS.md"));

        let index = handlers::nested_instruction_index(&dir).expect("nested index");
        assert!(index.contains("packages/foo/AGENTS.md"));
        assert!(index.contains("packages/bar/CLAUDE.md"));
        assert!(!index.contains("node_modules"));

        let prompt = "请修改 packages/foo/src/a.ts 里的组件";
        let items = handlers::project_instruction_items_for(&dir, prompt, 85);
        assert!(items.iter().any(|i| i.id == "project-instructions:packages/foo/AGENTS.md"));
        assert!(items.iter().any(|i| i.id == "project-instructions-index"));
        assert!(!items.iter().any(|i| i.id == "project-instructions:packages/bar/CLAUDE.md"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn smart_compress_rules_falls_back_when_normative_lines_do_not_fit() {
        let text = "x".repeat(2000);
        let (content, truncated, mode) = crate::instructions::smart_compress_rules(&text, 200);
        assert!(truncated);
        assert_eq!(mode, "head_tail");
        assert_leq_chars(&content, 200);
    }

    fn assert_leq_chars(s: &str, max: usize) {
        assert!(s.chars().count() <= max, "len={} max={max}", s.chars().count());
    }

    #[test]
    fn compact_route_validates_thread_and_session() {
        let base = std::env::temp_dir().join(format!("forge-compact-route-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "compact me", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        forge.storage.set_run_thread_id(run.id.as_str(), run.id.as_str()).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            assert!(compact_thread_route(&data_dir, &json!({})).await.is_err());
            assert!(compact_thread_route(&data_dir, &json!({"threadId": "../escape"})).await.is_err());
            assert!(compact_thread_route(&data_dir, &json!({"threadId": "missing"})).await.is_err());
            let err = compact_thread_route(&data_dir, &json!({"threadId": run.id.to_string()}))
                .await
                .unwrap_err();
            assert!(err.contains("会话"), "unexpected error: {err}");
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn events_expose_context_usage_and_manual_compaction_segments() {
        let base = std::env::temp_dir().join(format!("forge-events-compaction-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "compact events", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        forge.storage.set_run_thread_id(run.id.as_str(), run.id.as_str()).unwrap();
        forge
            .storage
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "agent.transcript".into(),
                payload_json: json!({
                    "text": "hello",
                    "segments": [
                        {"type": "text", "text": "hello"},
                        {"type": "compaction", "reason": "threshold", "tokensBefore": 9000, "summary": "auto", "done": true}
                    ],
                    "contextUsage": {"tokens": 1200, "contextWindow": 100000, "percent": 1.2},
                    "sessionId": format!("session-{}", run.id),
                    "threadId": run.id.to_string(),
                    "thinkingLevel": "medium",
                })
                .to_string(),
            })
            .unwrap();
        let detail: Value = serde_json::from_str(&events_json(&forge, run.id.as_str()).unwrap()).unwrap();
        assert_eq!(detail["segments"][1]["type"], "compaction");
        assert_eq!(detail["segments"][1]["tokensBefore"], 9000);
        assert_eq!(detail["contextUsage"]["percent"], 1.2);

        forge
            .storage
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "thread.compacted".into(),
                payload_json: json!({
                    "segment": {"type": "compaction", "reason": "manual", "tokensBefore": 50000, "summary": "manual summary", "done": true},
                    "contextUsage": {"tokens": null, "contextWindow": 100000, "percent": null}
                })
                .to_string(),
            })
            .unwrap();
        let detail: Value = serde_json::from_str(&events_json(&forge, run.id.as_str()).unwrap()).unwrap();
        assert_eq!(detail["segments"].as_array().unwrap().len(), 3);
        assert_eq!(detail["segments"][2]["reason"], "manual");
        assert_eq!(detail["segments"][2]["summary"], "manual summary");
        assert!(detail["contextUsage"]["tokens"].is_null());
        assert_eq!(detail["contextUsage"]["contextWindow"], 100000);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn question_gate_waits_for_user_answer() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let run_id = format!("question-test-{}", now_ms());
            insert_live_run(&run_id, "session-q".into(), run_id.clone(), "executing");
            let gate = UiQuestionGate { run_id: run_id.clone() };
            let req = UserQuestionRequest {
                question: "Which option?".into(),
                options: vec!["A".into(), "B".into()],
                allow_free_text: true,
                run_id: Some(run_id.clone()),
            };
            let handle = tokio::spawn(async move { gate.ask(&req).await });
            let mut id = None;
            for _ in 0..100 {
                if let Ok(map) = pending_questions().lock() {
                    if let Some((key, _)) = map.iter().find(|(_, entry)| entry.run_id == run_id) {
                        id = Some(key.clone());
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let id = id.expect("pending question registered");
            assert!(live_map().lock().unwrap().get(&run_id).unwrap().pending_question.is_some());
            assert!(answer_pending_question(&id, "B".into()));
            assert_eq!(handle.await.unwrap(), "B");
            assert!(live_map().lock().unwrap().get(&run_id).unwrap().pending_question.is_none());
            live_map().lock().unwrap().remove(&run_id);
        });
    }

    #[test]
    fn plan_gate_waits_for_user_approval_or_rejects_with_feedback() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let run_id = format!("plan-gate-test-{}", now_ms());
            insert_live_run(&run_id, "session-p".into(), run_id.clone(), "executing");
            let plan = json!({"objective": "Ship", "acceptanceCriteria": [], "tasks": []});
            let gate = UiPlanGate { run_id: run_id.clone() };
            let handle = tokio::spawn(async move { gate.review(&plan, Some("run")).await });
            let mut id = None;
            for _ in 0..100 {
                if let Ok(map) = pending_plans().lock() {
                    if let Some((key, _)) = map.iter().find(|(_, entry)| entry.run_id == run_id) {
                        id = Some(key.clone());
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let id = id.expect("pending plan registered");
            assert!(live_map().lock().unwrap().get(&run_id).unwrap().pending_plan.is_some());
            assert!(decide_pending_plan(&id, true, String::new()));
            let decision = handle.await.unwrap();
            assert!(decision.approved);
            assert!(live_map().lock().unwrap().get(&run_id).unwrap().pending_plan.is_none());
            live_map().lock().unwrap().remove(&run_id);
        });
    }

    #[test]
    fn undo_route_restores_existing_files_and_deletes_new_ones() {
        let base = std::env::temp_dir().join(format!("forge-undo-route-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("existing.txt"), "changed").unwrap();
        std::fs::write(root.join("created.txt"), "created").unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "edit files", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        let run_dir = data_dir.join("checkpoints").join(run.id.as_str());
        std::fs::create_dir_all(run_dir.join("files")).unwrap();
        std::fs::write(run_dir.join("files/existing.txt"), "original").unwrap();
        std::fs::write(
            run_dir.join("manifest.json"),
            json!([
                {"path": "existing.txt", "existed": true},
                {"path": "created.txt", "existed": false}
            ])
            .to_string(),
        )
        .unwrap();
        let out: Value = serde_json::from_str(
            &undo_run_route(&data_dir, &json!({"runId": run.id.as_str()})).unwrap(),
        )
        .unwrap();
        assert_eq!(out["restored"], 1);
        assert_eq!(out["removed"], 1);
        assert_eq!(std::fs::read_to_string(root.join("existing.txt")).unwrap(), "original");
        assert!(!root.join("created.txt").exists());
        assert!(!run_dir.exists());
        assert!(undo_run_route(&data_dir, &json!({"runId": "../escape"})).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn undo_route_partial_paths_restore_only_selected_files_and_keep_manifest() {
        let base = std::env::temp_dir().join(format!("forge-undo-partial-{}", now_ms()));
        let root = base.join("project");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "a-changed").unwrap();
        std::fs::write(root.join("b.txt"), "b-changed").unwrap();
        std::fs::write(root.join("c.txt"), "c-created").unwrap();
        let forge = forge_for(&data_dir).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let run = forge
            .runs
            .create_run(&project.id, "edit files", ExecutionStrategy::Focused, RiskLevel::Low, None)
            .unwrap();
        let run_dir = data_dir.join("checkpoints").join(run.id.as_str());
        std::fs::create_dir_all(run_dir.join("files")).unwrap();
        std::fs::write(run_dir.join("files/a.txt"), "a-original").unwrap();
        std::fs::write(run_dir.join("files/b.txt"), "b-original").unwrap();
        let manifest = json!([
            {"path": "a.txt", "existed": true},
            {"path": "b.txt", "existed": true},
            {"path": "c.txt", "existed": false}
        ]);
        std::fs::write(run_dir.join("manifest.json"), manifest.to_string()).unwrap();

        assert!(undo_run_route(&data_dir, &json!({"runId": run.id.as_str(), "paths": "../escape"})).is_err());
        assert!(undo_run_route(&data_dir, &json!({"runId": run.id.as_str(), "paths": []})).is_err());
        assert!(undo_run_route(&data_dir, &json!({"runId": run.id.as_str(), "paths": "a.txt"})).is_err());

        let out: Value = serde_json::from_str(
            &undo_run_route(&data_dir, &json!({"runId": run.id.as_str(), "paths": ["a.txt"]})).unwrap(),
        )
        .unwrap();
        assert_eq!(out["restored"], 1);
        assert_eq!(out["removed"], 0);
        assert_eq!(out["remaining"], 2);
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "a-original");
        assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "b-changed");
        assert!(root.join("c.txt").exists());
        assert!(!run_dir.join("files/a.txt").exists());
        assert!(run_dir.join("files/b.txt").exists());
        let kept: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(run_dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(kept.len(), 2);
        assert!(undo_run_route(&data_dir, &json!({"runId": run.id.as_str(), "paths": ["a.txt"]})).is_err());

        let out: Value = serde_json::from_str(
            &undo_run_route(&data_dir, &json!({"runId": run.id.as_str()})).unwrap(),
        )
        .unwrap();
        assert_eq!(out["restored"], 1);
        assert_eq!(out["removed"], 1);
        assert_eq!(out["remaining"], 0);
        assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "b-original");
        assert!(!root.join("c.txt").exists());
        assert!(!run_dir.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn workspace_instructions_keep_head_and_newest_tail_when_truncated() {
        let dir = std::env::temp_dir().join(format!("forge-project-rules-tail-{}", now_ms()));
        std::fs::create_dir_all(dir.join(".agent")).unwrap();
        let long = format!("HEAD-MARKER\n{}\nTAIL-MARKER latest lesson", "x".repeat(20_000));
        std::fs::write(dir.join(".agent/memory.md"), &long).unwrap();
        let files = workspace_instruction_files(&dir);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.name, ".agent/memory.md");
        assert!(file.truncated);
        assert_eq!(file.mode, "head_tail");
        assert_eq!(file.total_chars, long.chars().count());
        assert!(file.injected_chars <= crate::instructions::MAX_INSTRUCTION_FILE_CHARS);
        assert!(file.content.contains("HEAD-MARKER"));
        assert!(file.content.contains("TAIL-MARKER"));
        assert!(file.content.contains("中间省略"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_instructions_use_index_and_recent_entries_when_oversized() {
        let dir = std::env::temp_dir().join(format!("forge-memory-index-{}", now_ms()));
        std::fs::create_dir_all(dir.join(".agent")).unwrap();
        let mut text = String::from("# 项目记忆\n\n说明行\n\n## 规则\n\n");
        let filler = "详细说明".repeat(40);
        for i in 0..50 {
            text.push_str(&format!(
                "- [2026-01-{:02} ×1] 规则-{:02}：{filler} OLD-FULL-BODY-{i:02}。来源：test\n",
                (i % 28) + 1,
                i
            ));
        }
        std::fs::write(dir.join(".agent/memory.md"), &text).unwrap();
        let files = workspace_instruction_files(&dir);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.mode, "index_recent");
        assert!(file.truncated);
        assert_eq!(file.indexed_entries, 50);
        assert!(file.recent_entries >= 1 && file.recent_entries < 50, "recent={}", file.recent_entries);
        assert!(file.injected_chars <= crate::instructions::MAX_INSTRUCTION_FILE_CHARS, "injected={}", file.injected_chars);
        assert!(file.content.contains("### Memory index"));
        assert!(file.content.contains("规则-00"), "index should list the oldest entry");
        assert!(file.content.contains("规则-49"), "index should list the newest entry");
        assert!(file.content.contains("read_file") && file.content.contains("@.agent/memory.md"));
        assert!(file.content.contains("OLD-FULL-BODY-49"), "newest entry is inlined in full");
        assert!(!file.content.contains("OLD-FULL-BODY-00"), "oldest entry body is not inlined");
        assert!(crate::instructions::workspace_instructions(&dir)[0].1.contains("OLD-FULL-BODY-49"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn packaged_resources_lookup_finds_contents_resources_layout() {
        let base = std::env::temp_dir().join(format!("forge-bundle-lookup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let macos_dir = base.join("Forge.app/Contents/MacOS");
        std::fs::create_dir_all(&macos_dir).unwrap();
        let pi_dir = base.join("Forge.app/Contents/Resources/runtime/pi");
        std::fs::create_dir_all(&pi_dir).unwrap();
        assert_eq!(
            find_ancestor_dir(&macos_dir, "Resources/runtime/pi", 5).as_deref(),
            Some(pi_dir.as_path())
        );
        assert_eq!(find_ancestor_dir(&macos_dir, "runtime/pi", 5), None);
        let _ = std::fs::remove_dir_all(&base);
    }
