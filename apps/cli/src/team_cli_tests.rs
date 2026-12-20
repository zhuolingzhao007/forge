    use super::*;

    #[test]
    fn builder_dispatch_does_not_capture_plan_execution() {
        assert!(is_builder_invocation(&["create".into(), "--id".into(), "x".into()]));
        assert!(is_builder_invocation(&["recommend".into(), "--require".into(), "ui.layout".into()]));
        assert!(!is_builder_invocation(&["--plan".into(), "plan.json".into()]));
        assert!(!is_builder_invocation(&["--workspace".into(), "/tmp/x".into()]));
        assert!(!is_builder_invocation(&[]));
    }

    #[test]
    fn require_parser_accepts_capability_with_optional_level() {
        let req = parse_require("ui.layout").unwrap();
        assert_eq!(req.capability, "ui.layout");
        assert!((req.minimum_level - 0.5).abs() < 1e-6);
        assert!(req.mandatory);
        let req = parse_require("language.rust:0.8").unwrap();
        assert_eq!(req.capability, "language.rust");
        assert!((req.minimum_level - 0.8).abs() < 1e-6);
        let req = parse_require("framework.nsh@0.7").unwrap();
        assert_eq!(req.capability, "framework.nsh");
        assert!((req.minimum_level - 0.7).abs() < 1e-6);
        assert!(parse_require(":0.7").is_err());
    }
