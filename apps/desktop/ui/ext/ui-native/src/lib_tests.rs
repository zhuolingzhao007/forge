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
    }

    #[test]
    fn ui_settings_round_trip() {
        let dir = std::env::temp_dir().join(format!("forge-ui-settings-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = UiSettings {
            model: Some("magpie::anyrouter/claude-opus-5-5[1M]".into()),
            project_id: Some("project-1".into()),
            theme: Some("dark".into()),
            team_max_agents: Some(4),
            team_verify_level: Some("L2".into()),
            context_mode: Some(true),
            show_shortcut_hints: Some(true),
            thinking_level: Some("high".into()),
        };
        save_ui_settings(&dir, &settings).unwrap();
        let loaded = load_ui_settings(&dir);
        assert_eq!(loaded.model.as_deref(), Some("magpie::anyrouter/claude-opus-5-5[1M]"));
        assert_eq!(loaded.project_id.as_deref(), Some("project-1"));
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.team_max_agents, Some(4));
        assert_eq!(loaded.team_verify_level.as_deref(), Some("L2"));
        assert_eq!(loaded.context_mode, Some(true));
        assert_eq!(loaded.show_shortcut_hints, Some(true));
        assert_eq!(loaded.thinking_level.as_deref(), Some("high"));
        let json = settings_json(&loaded);
        assert_eq!(json["model"], "magpie::anyrouter/claude-opus-5-5[1M]");
        assert_eq!(json["teamMaxAgents"], 4);
        assert_eq!(json["teamVerifyLevel"], "L2");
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
            &json!({"workspace": root.to_string_lossy(), "prompt": "hi", "threadId": "../escape"}),
        );
        assert!(err.is_err());
        let err = start_run(
            &data_dir,
            &json!({"workspace": root.to_string_lossy(), "prompt": "hi", "thinkingLevel": "max"}),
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
            let gate = UiApprovalGate { run_id: run_id.clone(), task_id: None };
            let req = ApprovalRequest {
                tool: "write_file".into(),
                path: Some("src/main.rs".into()),
                summary: "write src/main.rs".into(),
                run_id: Some(run_id.clone()),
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
            entry.sender.send(true).unwrap();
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
