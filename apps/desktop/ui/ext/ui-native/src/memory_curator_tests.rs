    use super::*;

    #[test]
    fn parses_plain_and_fenced_playbook_json() {
        let plain = serde_json::json!({
            "title": "项目手册",
            "content": "## 读取\n- 先读再写",
        })
        .to_string();
        let parsed = parse_curated_playbook(&plain).unwrap();
        assert_eq!(parsed.title, "项目手册");
        assert_eq!(parsed.content, "## 读取\n- 先读再写");

        let fenced = format!("```json\n{}\n```", serde_json::json!({
            "title": "Fenced",
            "content": "## A\n- b",
        }));
        let parsed = parse_curated_playbook(&fenced).unwrap();
        assert_eq!(parsed.title, "Fenced");
        assert_eq!(parsed.content, "## A\n- b");

        let prose = format!(
            "Here you go:\n{}\nDone.",
            serde_json::json!({"title": "Prose", "content": "- rule"})
        );
        assert_eq!(parse_curated_playbook(&prose).unwrap().title, "Prose");
    }

    #[test]
    fn rejects_invalid_or_oversized_playbooks() {
        assert!(parse_curated_playbook("no json here").is_err());
        assert!(parse_curated_playbook(r#"{"title":"","content":"x"}"#).is_err());
        assert!(parse_curated_playbook(r#"{"title":"T","content":"  "}"#).is_err());
        assert!(parse_curated_playbook(r#"{"title":"T"}"#).is_err());
        let huge = serde_json::json!({"title": "T", "content": "x".repeat(6001)}).to_string();
        assert!(parse_curated_playbook(&huge).is_err());
    }
