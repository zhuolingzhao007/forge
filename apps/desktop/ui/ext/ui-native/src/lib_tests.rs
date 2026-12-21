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
            approval_policy: Some("ask".into()),
            theme: Some("dark".into()),
            team_max_agents: Some(4),
            team_verify_level: Some("L2".into()),
            context_mode: Some(true),
        };
        save_ui_settings(&dir, &settings).unwrap();
        let loaded = load_ui_settings(&dir);
        assert_eq!(loaded.model.as_deref(), Some("magpie::anyrouter/claude-opus-5-5[1M]"));
        assert_eq!(loaded.project_id.as_deref(), Some("project-1"));
        assert_eq!(loaded.approval_policy.as_deref(), Some("ask"));
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.team_max_agents, Some(4));
        assert_eq!(loaded.team_verify_level.as_deref(), Some("L2"));
        assert_eq!(loaded.context_mode, Some(true));
        let json = settings_json(&loaded);
        assert_eq!(json["model"], "magpie::anyrouter/claude-opus-5-5[1M]");
        assert_eq!(json["approvalPolicy"], "ask");
        assert_eq!(json["teamMaxAgents"], 4);
        assert_eq!(json["teamVerifyLevel"], "L2");
        assert_eq!(json["contextMode"], true);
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
