    use super::*;

    fn input(kind: &str) -> ProposalDraftInput {
        ProposalDraftInput {
            observation_kind: kind.into(),
            category: "context".into(),
            occurrences: 3,
            distinct_runs: 2,
            confidence: 0.7,
            suggested_target_kind: "context_policy".into(),
            evidence: vec![],
        }
    }

    #[test]
    fn parse_drafts_strips_fences_and_filters_unknown_kinds() {
        let inputs = vec![input("repeated_file_read")];
        let text = "```json\n[{\"observation_kind\":\"repeated_file_read\",\"target_kind\":\"context_policy\",\"title\":\"收紧预算\",\"rule\":\"只读相关片段\",\"hypothesis\":\"3 次重复读取\",\"config\":{\"max_total_tokens\":4000}},{\"observation_kind\":\"invented\",\"title\":\"x\"}]\n```";
        let drafts = parse_drafts(text, &inputs);
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].observation_kind, "repeated_file_read");
        assert_eq!(drafts[0].generated_by.as_deref(), Some("llm"));
        assert_eq!(drafts[0].config.as_ref().unwrap()["max_total_tokens"], serde_json::json!(4000));
    }

    #[test]
    fn parse_drafts_accepts_wrapped_payload_and_ignores_garbage() {
        let inputs = vec![input("repeated_command")];
        let wrapped = serde_json::json!({
            "drafts": [{
                "observation_kind": "repeated_command",
                "target_kind": "knowledge",
                "title": "复用命令输出",
                "rule": "相同命令直接复用输出"
            }]
        })
        .to_string();
        let drafts = parse_drafts(&wrapped, &inputs);
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].title, "复用命令输出");
        assert!(parse_drafts("not json at all", &inputs).is_empty());
        // duplicate kinds collapse to the first draft
        let dup = "[{\"observation_kind\":\"repeated_command\",\"title\":\"a\"},{\"observation_kind\":\"repeated_command\",\"title\":\"b\"}]";
        let drafts = parse_drafts(dup, &inputs);
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].title, "a");
    }
