    use super::*;

    fn temp_fixture(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-eval-indep-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(dir.join("source")).unwrap();
        std::fs::create_dir_all(dir.join("evaluator")).unwrap();
        std::fs::write(dir.join("source/input.txt"), "abc").unwrap();
        std::fs::write(
            dir.join("evaluator/check.py"),
            "import pathlib, sys\nw=pathlib.Path(sys.argv[1])\nsys.exit(0 if (w/'output.txt').read_text().strip()=='ok' else 1)\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("fixture.toml"),
            r#"[fixture]
id = "indep-smoke"
version = "1.0.0"
category = "test"

[repository]
source = "source"

[evaluation]
independent = true
required_checks = ["behavior"]
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("evaluator.toml"),
            "[[commands]]\nid = \"behavior\"\nprogram = \"python3\"\nargs = [\"{evaluator}/check.py\", \"{workspace}\"]\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn fixture_request_text_is_loaded_from_toml_without_request_file() {
        let dir = temp_fixture("prompt-text");
        std::fs::write(
            dir.join("fixture.toml"),
            "[fixture]\nid = \"indep-prompt\"\n[request]\ntext = 'inline prompt body'\n",
        )
        .unwrap();
        let fixture = load_independent_fixture(&dir).unwrap();
        assert_eq!(fixture.request_text.as_deref(), Some("inline prompt body"));
        assert!(fixture.request_file.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn independent_evaluator_separates_execution_from_acceptance() {
        let dir = temp_fixture("runner");
        let fixture = load_independent_fixture(&dir).unwrap();
        assert!(!fixture.evaluator_fingerprint.is_empty());
        let workspace = dir.join("workspace");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        assert!(!workspace.join("evaluator").exists());
        let evaluator = CommandIndependentEvaluator;
        // untouched baseline: execution succeeded but acceptance fails
        let baseline = evaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace: workspace.clone(),
                variant_id: "baseline".into(),
                prompt: String::new(),
                execution_success: true,
            })
            .await
            .unwrap();
        assert!(baseline.execution_success);
        assert!(!baseline.checks_passed);
        assert!(!baseline.task_success);

        // candidate writes expected output
        std::fs::write(workspace.join("output.txt"), "ok").unwrap();
        // execution failure is separate from passing checks
        let failed_exec = evaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace: workspace.clone(),
                variant_id: "candidate".into(),
                prompt: String::new(),
                execution_success: false,
            })
            .await
            .unwrap();
        assert!(!failed_exec.execution_success);
        assert!(failed_exec.checks_passed);
        assert!(!failed_exec.task_success);

        let candidate = evaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace,
                variant_id: "candidate".into(),
                prompt: String::new(),
                execution_success: true,
            })
            .await
            .unwrap();
        assert!(candidate.checks_passed);
        assert!(candidate.task_success);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prepare_requires_force_for_non_empty_workspace() {
        let dir = temp_fixture("prepare-safe");
        let fixture = load_independent_fixture(&dir).unwrap();
        let workspace = dir.join("ws");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        assert!(workspace.join("input.txt").exists());
        let err = prepare_fixture_workspace(&fixture, &workspace).unwrap_err();
        assert!(err.contains("not empty"));
        prepare_fixture_workspace_with(&fixture, &workspace, true).unwrap();
        assert!(workspace.join("input.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn sample(fixture: &str, variant: &str, rep: u32, passed: bool, duration: u64) -> EvaluationSample {
        EvaluationSample {
            fixture_id: fixture.into(),
            variant_id: variant.into(),
            repetition: rep,
            execution_success: true,
            checks_passed: passed,
            task_success: passed,
            duration_ms: duration,
            metrics: BTreeMap::from([("model_requests".to_string(), 10.0)]),
        }
    }

    #[test]
    fn paired_comparison_promotes_faster_non_regressing_candidate() {
        let samples = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, true, 800),
            sample("f2", "baseline", 0, true, 1200),
            sample("f2", "candidate", 0, true, 900),
        ];
        let policy = PromotionPolicy { requires_approval: false, ..Default::default() };
        let comparison = compare_evaluations("baseline", "candidate", &samples, &policy);
        assert_eq!(comparison.quality.pairs, 2);
        assert_eq!(comparison.quality.regressions, 0);
        assert!(comparison.quality.quality_noninferiority_confirmed);
        assert!(comparison.primary_benefit_confirmed);
        assert_eq!(comparison.decision, PromotionDecision::Promote);
    }

    #[test]
    fn promotion_gate_rejects_regressions_and_requests_samples_or_approval() {
        let regressed = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, false, 500),
        ];
        let policy = PromotionPolicy { requires_approval: false, min_paired_samples: 1, ..Default::default() };
        assert_eq!(compare_evaluations("baseline", "candidate", &regressed, &policy).decision, PromotionDecision::Reject);

        let one_pair = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, true, 500),
        ];
        let strict = PromotionPolicy { requires_approval: false, min_paired_samples: 3, ..Default::default() };
        assert_eq!(compare_evaluations("baseline", "candidate", &one_pair, &strict).decision, PromotionDecision::RequireMoreSamples);

        let approval = PromotionPolicy { requires_approval: true, min_paired_samples: 1, ..Default::default() };
        assert_eq!(
            compare_evaluations("baseline", "candidate", &one_pair, &approval).decision,
            PromotionDecision::RequireHumanReview
        );

        let no_improvement = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, true, 990),
        ];
        assert_eq!(
            compare_evaluations("baseline", "candidate", &no_improvement, &policy).decision,
            PromotionDecision::Reject
        );

        let empty: Vec<EvaluationSample> = Vec::new();
        assert_eq!(
            compare_evaluations("baseline", "candidate", &empty, &policy).decision,
            PromotionDecision::Inconclusive
        );
    }

    fn apply_reference_candidate(fixture_id: &str, workspace: &Path) {
        match fixture_id {
            "large-json" => {
                let data: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(workspace.join("baye_data.json")).unwrap()).unwrap();
                let generals = data["generals"].as_array().unwrap();
                let summary = serde_json::json!({
                    "count": generals.len(),
                    "first_name": generals[0]["name"],
                });
                std::fs::write(workspace.join("summary.json"), summary.to_string()).unwrap();
            }
            "repeated-file-queries" => {
                let a = std::fs::read_to_string(workspace.join("notes/a.txt")).unwrap();
                let b = std::fs::read_to_string(workspace.join("notes/b.txt")).unwrap();
                std::fs::write(workspace.join("result.txt"), format!("{}\n{}\n", a.trim(), b.trim())).unwrap();
            }
            "symbol-exploration" => {
                let context = serde_json::json!({
                    "symbol": "OrdersSheet",
                    "consumers": ["src/screen.ts"],
                    "tests": ["src/orders.test.ts"],
                });
                std::fs::write(workspace.join("context.json"), context.to_string()).unwrap();
            }
            "concurrent-edits" => {
                std::fs::write(workspace.join("src/a.txt"), "A2").unwrap();
                std::fs::write(workspace.join("src/b.txt"), "B2").unwrap();
            }
            "interrupted-file-modification" => {
                std::fs::write(
                    workspace.join("state.json"),
                    serde_json::json!({"version": 2, "status": "recovered"}).to_string(),
                )
                .unwrap();
                let _ = std::fs::remove_file(workspace.join("partial.tmp"));
            }
            "runtime-protocol-compat" => {
                let tools: Vec<String> =
                    serde_json::from_str(&std::fs::read_to_string(workspace.join("tools.json")).unwrap()).unwrap();
                let compat = serde_json::json!({
                    "tool_count": tools.len(),
                    "has_engineering_context": tools.iter().any(|t| t == "engineering_context"),
                    "tools": tools,
                });
                std::fs::write(workspace.join("compat.json"), compat.to_string()).unwrap();
            }
            other => panic!("unknown fixture {other}"),
        }
    }

    #[tokio::test]
    async fn checked_in_foundation_fixtures_fail_baseline_and_pass_candidate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/fixtures/foundation");
        let evaluator = CommandIndependentEvaluator;
        let expected = [
            "large-json",
            "repeated-file-queries",
            "symbol-exploration",
            "concurrent-edits",
            "interrupted-file-modification",
            "runtime-protocol-compat",
        ];
        for id in expected {
            let fixture = load_independent_fixture(&root.join(id))
                .unwrap_or_else(|e| panic!("load fixture {id}: {e}"));
            assert!(fixture.required_checks.contains(&"behavior".to_string()));
            assert!(fixture.request_text.as_deref().is_some_and(|t| !t.is_empty()));
            let workspace = std::env::temp_dir().join(format!(
                "forge-eval-found-{}-{}",
                id,
                uuid::Uuid::new_v4()
            ));
            prepare_fixture_workspace(&fixture, &workspace).unwrap();
            assert!(!workspace.join("evaluator").exists(), "evaluator must not be copied into workspace");
            let baseline = evaluator
                .evaluate(&EvaluationRequest {
                    fixture: fixture.clone(),
                    workspace: workspace.clone(),
                    variant_id: "baseline".into(),
                    prompt: String::new(),
                    execution_success: true,
                })
                .await
                .unwrap();
            assert!(baseline.execution_success);
            assert!(!baseline.checks_passed, "baseline for {id} should fail acceptance");
            assert!(!baseline.task_success);

            apply_reference_candidate(id, &workspace);
            let candidate = evaluator
                .evaluate(&EvaluationRequest {
                    fixture: fixture.clone(),
                    workspace: workspace.clone(),
                    variant_id: "candidate".into(),
                    prompt: String::new(),
                    execution_success: true,
                })
                .await
                .unwrap();
            assert!(
                candidate.checks_passed,
                "candidate for {id} failed checks: {:?}",
                candidate.checks
            );
            assert!(candidate.task_success);
            let _ = std::fs::remove_dir_all(workspace);
        }
    }
