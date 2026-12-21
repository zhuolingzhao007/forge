    use super::*;

    fn setup() -> (Arc<Storage>, AgentRegistry, EvolutionService) {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let registry = AgentRegistry::new(storage.clone());
        registry.ensure_builtins().unwrap();
        let dir = std::env::temp_dir().join(format!("forge-evo-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let service = EvolutionService::new(storage.clone(), dir);
        (storage, registry, service)
    }

    #[test]
    fn agent_candidate_stays_inactive_until_promotion_and_rolls_back() {
        let (_storage, registry, service) = setup();
        let before = registry.active_revision("builtin:general").unwrap();
        let proposal = service
            .create_agent_candidate(
                None,
                "builtin:general",
                "add review skill to reduce missed checks",
                &json!({"kind": "enable_skill", "skill": "review-changes"}),
            )
            .unwrap();
        assert_eq!(proposal.baseline_revision, Some(before.revision));
        let candidate_rev = proposal.candidate_revision.unwrap();
        assert_eq!(candidate_rev, before.revision + 1);
        // candidate revision exists but active revision is unchanged
        let candidate = registry.revision("builtin:general", candidate_rev).unwrap();
        assert!(candidate.skills.required.contains(&"review-changes".to_string()));
        assert_eq!(candidate.source, "evolution-candidate");
        assert_eq!(candidate.parent_revision, Some(before.revision));
        assert_eq!(registry.active_revision("builtin:general").unwrap().revision, before.revision);

        let experiment = service
            .create_experiment(proposal.id.as_str(), json!({"paired": true}))
            .unwrap();
        assert_eq!(experiment.status, "planned");
        for (variant, passed, duration) in [("baseline", true, 1000u64), ("candidate", true, 800)] {
            service
                .record_sample(
                    experiment.id.as_str(),
                    "fixture-a",
                    variant,
                    0,
                    true,
                    passed,
                    passed,
                    duration,
                    json!({"model_requests": 4}),
                    None,
                    None,
                )
                .unwrap();
        }
        let policy = PromotionPolicy {
            min_paired_samples: 1,
            requires_approval: false,
            ..Default::default()
        };
        let comparison = service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        assert_eq!(comparison.decision, PromotionDecision::Promote);
        assert_eq!(service.get_proposal(proposal.id.as_str()).unwrap().status, "eligible");

        let (promotion, pointer) = service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(promotion.decision, "promoted");
        assert_eq!(pointer.active_revision, candidate_rev);
        assert_eq!(registry.active_revision("builtin:general").unwrap().revision, candidate_rev);
        assert_eq!(service.get_proposal(proposal.id.as_str()).unwrap().status, "promoted");

        let (rollback, pointer2) = service
            .rollback("agent", "builtin:general", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert_eq!(rollback.decision, "rolled_back");
        assert_eq!(pointer2.active_revision, before.revision);
        assert_eq!(registry.active_revision("builtin:general").unwrap().revision, before.revision);
        assert_eq!(service.list_promotions(10).unwrap().len(), 2);
        assert_eq!(service.list_active_revisions().unwrap().len(), 1);
    }

    #[test]
    fn experiment_with_regression_is_rejected_and_unapproved_needs_approval() {
        let (_storage, registry, service) = setup();
        let proposal = service
            .create_agent_candidate(
                None,
                "builtin:general",
                "context budget tweak",
                &json!({"kind": "set_context_policy", "max_initial_tokens": 8000}),
            )
            .unwrap();
        let experiment = service
            .create_experiment(proposal.id.as_str(), json!({}))
            .unwrap();
        service
            .record_sample(experiment.id.as_str(), "f1", "baseline", 0, true, true, true, 1000, json!({}), None, None)
            .unwrap();
        service
            .record_sample(experiment.id.as_str(), "f1", "candidate", 0, true, false, false, 500, json!({}), None, None)
            .unwrap();
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        let comparison = service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        assert_eq!(comparison.decision, PromotionDecision::Reject);
        assert_eq!(service.get_proposal(proposal.id.as_str()).unwrap().status, "rejected");
        assert!(service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .is_err());

        // candidate that needs approval cannot be promoted without approved_by
        let proposal2 = service
            .create_agent_candidate(
                None,
                "builtin:general",
                "skill disable",
                &json!({"kind": "disable_skill", "skill": "implement-feature"}),
            )
            .unwrap();
        let experiment2 = service.create_experiment(proposal2.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
            service
                .record_sample(experiment2.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None)
                .unwrap();
        }
        let approval_policy = PromotionPolicy { min_paired_samples: 1, requires_approval: true, ..Default::default() };
        let comparison2 = service
            .compare_experiment(experiment2.id.as_str(), "baseline", "candidate", &approval_policy)
            .unwrap();
        assert_eq!(comparison2.decision, PromotionDecision::RequireHumanReview);
        assert_eq!(service.get_proposal(proposal2.id.as_str()).unwrap().status, "awaiting_approval");
        assert!(service
            .promote(proposal2.id.as_str(), None, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .is_err());
        let (_, pointer) = service
            .promote(proposal2.id.as_str(), Some("reviewer"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert!(pointer.active_revision > 1);
        assert_eq!(registry.get_exact("builtin:general").unwrap().active_revision, pointer.active_revision);
    }

    #[test]
    fn team_candidate_and_promotion_rollback_work() {
        let (_storage, _registry, service) = setup();
        let teams = TeamService::new(service.storage().clone());
        let members = vec![TeamMemberDefinition {
            agent_id: AgentId::from("builtin:general"),
            revision: None,
            responsibility: None,
            required: true,
        }];
        teams
            .create_inline("evo-team", "Evolution Team", None, members, Some(CoordinationMode::Adaptive))
            .unwrap();
        let proposal = service
            .create_team_candidate(
                None,
                "evo-team",
                "increase active agents",
                &json!({"kind": "set_max_concurrency", "max_active_agents": 6}),
            )
            .unwrap();
        let experiment = service.create_experiment(proposal.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 600)] {
            service
                .record_sample(experiment.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None)
                .unwrap();
        }
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        assert_eq!(teams.active_revision("evo-team").unwrap().revision, 1);
        let (_, pointer) = service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(pointer.active_revision, 2);
        assert_eq!(teams.active_revision("evo-team").unwrap().membership_policy.max_active_agents, 6);
        service
            .rollback("team", "evo-team", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert_eq!(teams.active_revision("evo-team").unwrap().membership_policy.max_active_agents, 4);
    }

    #[test]
    fn knowledge_candidate_activates_only_on_promotion_and_rolls_back_to_deprecated() {
        let (_storage, _registry, service) = setup();
        let proposal = service
            .create_knowledge_candidate(
                None,
                "nsh test single file",
                "Use scripts/nsh test <file>; never run the full headless suite (it hangs).",
                json!({"project_id": "sanguo", "scope": "project"}),
                "record verified nsh test constraint to avoid hangs",
            )
            .unwrap();
        let experiment = service.create_experiment(proposal.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 900)] {
            service
                .record_sample(experiment.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None)
                .unwrap();
        }
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        service
            .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        let knowledge = KnowledgeService::new(service.storage().clone());
        assert!(knowledge.list_experiences(None, 10).unwrap().is_empty());
        let (promotion, pointer) = service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(promotion.target_kind, "knowledge");
        let active = knowledge.list_experiences(Some(ExperienceStatus::Active), 10).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, pointer.target_id);
        service
            .rollback("knowledge", &pointer.target_id, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert!(knowledge.list_experiences(Some(ExperienceStatus::Active), 10).unwrap().is_empty());
        assert_eq!(knowledge.list_experiences(Some(ExperienceStatus::Deprecated), 10).unwrap().len(), 1);
    }

    #[test]
    fn skill_candidate_writes_overlay_only_after_promotion_and_rolls_back() {
        let (_storage, _registry, service) = setup();
        let p1 = service
            .create_skill_candidate(None, "review-changes", "# Review v2\nCheck regressions.", Some("id = \"review-changes\"\nversion = \"2.0.0\"\n"), "improve review skill")
            .unwrap();
        assert_eq!(p1.candidate_revision, Some(1));
        let overlay = service.data_dir.join("skills/review-changes/SKILL.md");
        assert!(!overlay.exists());
        let e1 = service.create_experiment(p1.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 800)] {
            service.record_sample(e1.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None).unwrap();
        }
        let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
        service.compare_experiment(e1.id.as_str(), "baseline", "candidate", &policy).unwrap();
        service.promote(p1.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap();
        assert!(std::fs::read_to_string(&overlay).unwrap().contains("Review v2"));
        let p2 = service
            .create_skill_candidate(None, "review-changes", "# Review v3\nStronger checks.", None, "second revision")
            .unwrap();
        assert_eq!(p2.candidate_revision, Some(2));
        let e2 = service.create_experiment(p2.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
            service.record_sample(e2.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None).unwrap();
        }
        service.compare_experiment(e2.id.as_str(), "baseline", "candidate", &policy).unwrap();
        service.promote(p2.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap();
        assert!(std::fs::read_to_string(&overlay).unwrap().contains("Review v3"));
        service.rollback("skill", "review-changes", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester")).unwrap();
        assert!(std::fs::read_to_string(&overlay).unwrap().contains("Review v2"));
        // rollback toggles again because the pointer records previous=old active
        service.rollback("skill", "review-changes", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester")).unwrap();
        assert!(std::fs::read_to_string(&overlay).unwrap().contains("Review v3"));

        // first revision of a skill rolls back to the builtin baseline (overlay removed)
        let p3 = service
            .create_skill_candidate(None, "explore-codebase", "# Explore v2\nMap symbols first.", None, "first overlay")
            .unwrap();
        let e3 = service.create_experiment(p3.id.as_str(), json!({})).unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
            service.record_sample(e3.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None).unwrap();
        }
        service.compare_experiment(e3.id.as_str(), "baseline", "candidate", &policy).unwrap();
        service.promote(p3.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap();
        let explore_overlay = service.data_dir.join("skills/explore-codebase/SKILL.md");
        assert!(explore_overlay.exists());
        service.rollback("skill", "explore-codebase", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester")).unwrap();
        assert!(!explore_overlay.exists());
    }

    #[test]
    fn generic_config_targets_promote_and_rollback_via_revision_files() {
        let (_storage, _registry, service) = setup();
        for (kind, target) in [("workflow", "default"), ("tool", "read_file"), ("provider", "cargo"), ("context_policy", "global"), ("runtime_component", "router")] {
            let p1 = service
                .create_config_candidate(None, kind, target, json!({"version": 1}), "first config", None)
                .unwrap();
            let e = service.create_experiment(p1.id.as_str(), json!({})).unwrap();
            for (variant, duration) in [("baseline", 1000u64), ("candidate", 900)] {
                service.record_sample(e.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None).unwrap();
            }
            let policy = PromotionPolicy { min_paired_samples: 1, requires_approval: false, ..Default::default() };
            service.compare_experiment(e.id.as_str(), "baseline", "candidate", &policy).unwrap();
            service.promote(p1.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap();
            assert_eq!(service.active_config(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap().unwrap()["version"], 1);
            let p2 = service
                .create_config_candidate(None, kind, target, json!({"version": 2}), "second config", None)
                .unwrap();
            let e2 = service.create_experiment(p2.id.as_str(), json!({})).unwrap();
            for (variant, duration) in [("baseline", 1000u64), ("candidate", 800)] {
                service.record_sample(e2.id.as_str(), "f1", variant, 0, true, true, true, duration, json!({}), None, None).unwrap();
            }
            service.compare_experiment(e2.id.as_str(), "baseline", "candidate", &policy).unwrap();
            service.promote(p2.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap();
            assert_eq!(service.active_config(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap().unwrap()["version"], 2);
            service.rollback(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester")).unwrap();
            assert_eq!(service.active_config(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap().unwrap()["version"], 1);
        }
    }

    /// The autonomous cycle turns aggregated observations into approval-gated
    /// knowledge proposals, never promotes by itself, and never repeats a kind.
    #[test]
    fn auto_evolve_proposes_each_kind_once_and_needs_a_human_to_promote() {
        let (storage, _registry, service) = setup();
        let now = now_millis();
        let project = forge_domain::Project {
            id: forge_domain::ProjectId::from("auto-evo"),
            name: "auto".into(),
            root: "/tmp/auto-evo".into(),
            created_at: now,
            updated_at: now,
        };
        storage.upsert_project(&project).unwrap();
        for index in 0..2 {
            let run = forge_domain::Run {
                id: forge_domain::RunId::new(),
                project_id: project.id.clone(),
                request: "auto".into(),
                strategy: forge_domain::ExecutionStrategy::Focused,
                status: forge_domain::RunStatus::Completed,
                risk: forge_domain::RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: now,
                updated_at: now,
            };
            storage.insert_run(&run).unwrap();
            storage
                .insert_observation(&forge_domain::Observation {
                    id: forge_domain::ObservationId::new(),
                    kind: forge_domain::ObservationKind::RepeatedCommand,
                    run_id: run.id.clone(),
                    task_id: None,
                    attempt_id: None,
                    agent_instance_id: None,
                    agent_genome: None,
                    subject: json!({"message": "same command ran twice"}),
                    fingerprint: ContentId::from_bytes(format!("auto-cmd-{index}").as_bytes()),
                    context: json!({}),
                    metrics: json!({"estimated_ms": 900}),
                    evidence: vec![],
                    severity: forge_domain::ObservationSeverity::Medium,
                    created_at: now,
                })
                .unwrap();
        }

        let report = service.auto_evolve(&AutoEvolutionPolicy::default()).unwrap();
        assert_eq!(report.created_proposals.len(), 1);
        let proposal = &report.created_proposals[0];
        assert_eq!(proposal.target_kind, EvolutionTargetKind::Knowledge);
        assert_eq!(proposal.status, "awaiting_approval");
        assert_eq!(proposal.proposed_change["auto_key"], json!("repeated_command"));
        assert_eq!(proposal.proposed_change["title"], json!("复用重复命令的结果"));

        service
            .promote(proposal.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();

        let second = service.auto_evolve(&AutoEvolutionPolicy::default()).unwrap();
        assert!(second.created_proposals.is_empty());
        assert_eq!(second.open_opportunities, 0);
    }
