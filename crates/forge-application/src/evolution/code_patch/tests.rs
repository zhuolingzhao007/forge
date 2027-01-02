    use super::*;

    #[test]
    fn patch_path_validator_blocks_escape_and_sensitive_paths() {
        for ok in [
            "crates/forge-application/src/evolution/replay.rs",
            "runtime/pi/src/runtime.ts",
            "apps/desktop/ui/src/components/Sidebar.tsx",
            "apps/desktop/ui/ext/ui-native/src/engineering.rs",
        ] {
            assert!(validate_patch_path(ok).is_ok(), "should allow {ok}");
        }
        for bad in [
            "/etc/passwd",
            "../Cargo.toml",
            "crates/../../migrations/0001.sql",
            ".git/HEAD",
            "migrations/0028_evil.sql",
            ".env",
            ".env.production",
            "crates/foo/.secret",
            "Cargo.toml",
            "Cargo.lock",
            "crates/forge-tools/Cargo.toml",
            "scripts/build.sh",
            "target/debug/build-output",
            "resources/skills/x/SKILL.md",
            "runtime/pi/../package.json",
        ] {
            assert!(validate_patch_path(bad).is_err(), "must reject {bad}");
        }
    }

    #[test]
    fn sandbox_build_spec_is_offline_and_sandboxed() {
        let spec = sandbox_code_build_spec();
        assert!(spec.sandbox);
        assert!(!spec.allow_network);
        assert!(spec.args.iter().any(|a| a == "--offline"));
        assert!(spec.args.iter().any(|a| a == "--no-run"));
        assert!(spec.args.iter().any(|a| a == "apps/desktop/ui/ext/ui-native/Cargo.toml"));
        assert!(spec.binary_rel.is_none());
    }

    #[test]
    fn create_code_patch_proposal_persists_and_rejects_bad_patch() {
        let dir =
            std::env::temp_dir().join(format!("forge-code-prop-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = crate::Forge::open(&dir).unwrap();
        let evo = forge.evolution();
        let bad = CodePatchSpec {
            summary: "x".into(),
            forge_repo: None,
            files: vec![CodePatchFile {
                path: "migrations/1.sql".into(),
                content: "drop".into(),
                expected_blake3: None,
            }],
        };
        assert!(evo
            .create_code_patch_proposal(None, None, "h", &bad, Path::new("/tmp"))
            .is_err());

        let good = CodePatchSpec {
            summary: "改进项目列表".into(),
            forge_repo: None,
            files: vec![CodePatchFile {
                path: "apps/desktop/ui/ext/ui-native/src/history.rs".into(),
                content: "fn history() {}\n".into(),
                expected_blake3: None,
            }],
        };
        let p = evo
            .create_code_patch_proposal(None, None, "验证自举提案", &good, Path::new("/tmp"))
            .unwrap();
        assert_eq!(p.target_kind, EvolutionTargetKind::RuntimeComponent);
        assert_eq!(p.status, "candidate");
        assert_eq!(p.risk, "high");
        let parsed = parse_code_patch(&p.proposed_change).unwrap();
        assert_eq!(parsed.files[0].path, "apps/desktop/ui/ext/ui-native/src/history.rs");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn selftest_fixture_loads() {
        let dir = std::env::temp_dir().join(format!(
            "forge-selftest-fix-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = crate::Forge::open(&dir).unwrap();
        let fixture = forge.evolution().forge_selftest_fixture().unwrap();
        assert_eq!(fixture.id, "forge-selftest");
        assert!(fixture.evaluator_dir != fixture.source_dir);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Real Seatbelt-sandboxed offline build of the desktop test host from an isolated slot.
    #[test]
    #[ignore = "runs a real multi-minute sandboxed cargo build"]
    fn real_sandbox_forge_build() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let dir = std::env::temp_dir()
                .join(format!("forge-real-sbx-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            let forge = crate::Forge::open(&dir).unwrap();
            let evo = forge.evolution();
            let repo_root = find_forge_repo_root(&dir, None).unwrap();
            eprintln!("[selftest] repo_root={}", repo_root.display());

            let rel = "crates/forge-application/src/app.rs";
            let abs = repo_root.join(rel);
            let orig = std::fs::read_to_string(&abs).unwrap();
            let patched = orig.replace(
                "pub fn default_data_dir() -> PathBuf {",
                "// self-bootstrap e2e marker\npub fn default_data_dir() -> PathBuf {",
            );
            assert_ne!(patched, orig);
            let spec = CodePatchSpec {
                summary: "e2e marker".into(),
                forge_repo: Some(repo_root.to_string_lossy().into_owned()),
                files: vec![CodePatchFile {
                    path: rel.into(),
                    content: patched,
                    expected_blake3: Some(blake3::hash(orig.as_bytes()).to_hex().to_string()),
                }],
            };
            let p = evo
                .create_code_patch_proposal(
                    None,
                    Some("e2e sandbox build"),
                    "verify sandbox build",
                    &spec,
                    &repo_root,
                )
                .unwrap();
            let (cand, diffs, _) = evo
                .prepare_code_candidate(p.id.as_str(), None, "e2e")
                .unwrap();
            assert_eq!(diffs.len(), 1);
            assert_eq!(
                std::fs::read_to_string(&abs).unwrap(),
                orig,
                "live repo untouched"
            );
            let slot = PathBuf::from(&cand.slot_path);
            assert!(std::fs::read_to_string(slot.join(rel))
                .unwrap()
                .contains("self-bootstrap e2e marker"));

            let lab = LabService::new(forge.storage.clone(), &dir);
            let started = std::time::Instant::now();
            let built = lab
                .build_candidate(cand.id.as_str(), sandbox_code_build_spec())
                .await
                .unwrap();
            eprintln!(
                "[selftest] build status={} elapsed={:?} exit={:?}",
                built.status,
                started.elapsed(),
                built.manifest["build"]["exit_code"]
            );
            if built.status != "built" {
                eprintln!(
                    "[selftest] stderr_tail=\n{}",
                    built.manifest["build"]["stderr_tail"]
                );
                eprintln!(
                    "[selftest] stdout_tail=\n{}",
                    built.manifest["build"]["stdout_tail"]
                );
                panic!("sandbox build failed");
            }
            let bin = crate::lab::desktop_test_path(&built).unwrap();
            assert!(bin.is_file());
            let fixture = evo.forge_selftest_fixture().unwrap();
            let ws = dir.join("ws-check");
            forge_evaluation::prepare_fixture_workspace(&fixture, &ws).unwrap();
            let subject = DesktopContractSubject {
                binary_path: bin,
                subject_id: "candidate".into(),
                kind: SubjectKind::Candidate,
            };
            let eval = crate::LabHarness
                .evaluate(&subject, &fixture, &ws, "selftest")
                .await
                .unwrap();
            eprintln!(
                "[selftest] LabHarness task_success={} checks_passed={} checks={:?}",
                eval.outcome.task_success, eval.outcome.checks_passed, eval.outcome.checks
            );
            assert!(
                eval.outcome.checks_passed,
                "independent selftest checks must pass"
            );
            eprintln!("[selftest] ALL PASSED in {:?}", started.elapsed());
            let _ = std::fs::remove_dir_all(dir);
        });
    }
