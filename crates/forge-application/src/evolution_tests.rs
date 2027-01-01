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
    assert!(candidate
        .skills
        .required
        .contains(&"review-changes".to_string()));
    assert_eq!(candidate.source, "evolution-candidate");
    assert_eq!(candidate.parent_revision, Some(before.revision));
    assert_eq!(
        registry
            .active_revision("builtin:general")
            .unwrap()
            .revision,
        before.revision
    );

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
    assert_eq!(
        service.get_proposal(proposal.id.as_str()).unwrap().status,
        "eligible"
    );

    let (promotion, pointer) = service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(promotion.decision, "promoted");
    assert_eq!(pointer.active_revision, candidate_rev);
    assert_eq!(
        registry
            .active_revision("builtin:general")
            .unwrap()
            .revision,
        candidate_rev
    );
    assert_eq!(
        service.get_proposal(proposal.id.as_str()).unwrap().status,
        "promoted"
    );

    let (rollback, pointer2) = service
        .rollback(
            "agent",
            "builtin:general",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert_eq!(rollback.decision, "rolled_back");
    assert_eq!(pointer2.active_revision, before.revision);
    assert_eq!(
        registry
            .active_revision("builtin:general")
            .unwrap()
            .revision,
        before.revision
    );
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
        .record_sample(
            experiment.id.as_str(),
            "f1",
            "baseline",
            0,
            true,
            true,
            true,
            1000,
            json!({}),
            None,
            None,
        )
        .unwrap();
    service
        .record_sample(
            experiment.id.as_str(),
            "f1",
            "candidate",
            0,
            true,
            false,
            false,
            500,
            json!({}),
            None,
            None,
        )
        .unwrap();
    let policy = PromotionPolicy {
        min_paired_samples: 1,
        requires_approval: false,
        ..Default::default()
    };
    let comparison = service
        .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    assert_eq!(comparison.decision, PromotionDecision::Reject);
    assert_eq!(
        service.get_proposal(proposal.id.as_str()).unwrap().status,
        "rejected"
    );
    assert!(service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID
        )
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
    let experiment2 = service
        .create_experiment(proposal2.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
        service
            .record_sample(
                experiment2.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
                None,
                None,
            )
            .unwrap();
    }
    let approval_policy = PromotionPolicy {
        min_paired_samples: 1,
        requires_approval: true,
        ..Default::default()
    };
    let comparison2 = service
        .compare_experiment(
            experiment2.id.as_str(),
            "baseline",
            "candidate",
            &approval_policy,
        )
        .unwrap();
    assert_eq!(comparison2.decision, PromotionDecision::RequireHumanReview);
    assert_eq!(
        service.get_proposal(proposal2.id.as_str()).unwrap().status,
        "awaiting_approval"
    );
    assert!(service
        .promote(
            proposal2.id.as_str(),
            None,
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID
        )
        .is_err());
    let (_, pointer) = service
        .promote(
            proposal2.id.as_str(),
            Some("reviewer"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert!(pointer.active_revision > 1);
    assert_eq!(
        registry
            .get_exact("builtin:general")
            .unwrap()
            .active_revision,
        pointer.active_revision
    );
}

#[test]
fn team_candidate_and_promotion_rollback_work() {
    let (_storage, _registry, service) = setup();
    let teams = TeamService::new(service.storage().clone());
    let members = vec![TeamMemberDefinition {
        slot_id: None, parent_slot: None, max_swarm: None, overrides: None,
        agent_id: AgentId::from("builtin:general"),
        revision: None,
        responsibility: None,
        required: true,
    }];
    teams
        .create_inline(
            "evo-team",
            "Evolution Team",
            None,
            members,
            Some(CoordinationMode::Adaptive),
        )
        .unwrap();
    let proposal = service
        .create_team_candidate(
            None,
            "evo-team",
            "increase active agents",
            &json!({"kind": "set_max_concurrency", "max_active_agents": 6}),
        )
        .unwrap();
    let experiment = service
        .create_experiment(proposal.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 600)] {
        service
            .record_sample(
                experiment.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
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
    service
        .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    assert_eq!(teams.active_revision("evo-team").unwrap().revision, 1);
    let (_, pointer) = service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(pointer.active_revision, 2);
    assert_eq!(
        teams
            .active_revision("evo-team")
            .unwrap()
            .membership_policy
            .max_active_agents,
        6
    );
    service
        .rollback(
            "team",
            "evo-team",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert_eq!(
        teams
            .active_revision("evo-team")
            .unwrap()
            .membership_policy
            .max_active_agents,
        4
    );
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
    let experiment = service
        .create_experiment(proposal.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 900)] {
        service
            .record_sample(
                experiment.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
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
    service
        .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    let knowledge = KnowledgeService::new(service.storage().clone());
    assert!(knowledge.list_experiences(None, 10).unwrap().is_empty());
    let (promotion, pointer) = service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(promotion.target_kind, "knowledge");
    let active = knowledge
        .list_experiences(Some(ExperienceStatus::Active), 10)
        .unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, pointer.target_id);
    service
        .rollback(
            "knowledge",
            &pointer.target_id,
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert!(knowledge
        .list_experiences(Some(ExperienceStatus::Active), 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        knowledge
            .list_experiences(Some(ExperienceStatus::Deprecated), 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn skill_candidate_writes_overlay_only_after_promotion_and_rolls_back() {
    let (_storage, _registry, service) = setup();
    let p1 = service
        .create_skill_candidate(
            None,
            "review-changes",
            "# Review v2\nCheck regressions.",
            Some("id = \"review-changes\"\nversion = \"2.0.0\"\n"),
            "improve review skill",
        )
        .unwrap();
    assert_eq!(p1.candidate_revision, Some(1));
    let overlay = service.data_dir.join("skills/review-changes/SKILL.md");
    assert!(!overlay.exists());
    let e1 = service
        .create_experiment(p1.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 800)] {
        service
            .record_sample(
                e1.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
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
    service
        .compare_experiment(e1.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    service
        .promote(
            p1.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert!(std::fs::read_to_string(&overlay)
        .unwrap()
        .contains("Review v2"));
    let p2 = service
        .create_skill_candidate(
            None,
            "review-changes",
            "# Review v3\nStronger checks.",
            None,
            "second revision",
        )
        .unwrap();
    assert_eq!(p2.candidate_revision, Some(2));
    let e2 = service
        .create_experiment(p2.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
        service
            .record_sample(
                e2.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
                None,
                None,
            )
            .unwrap();
    }
    service
        .compare_experiment(e2.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    service
        .promote(
            p2.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert!(std::fs::read_to_string(&overlay)
        .unwrap()
        .contains("Review v3"));
    service
        .rollback(
            "skill",
            "review-changes",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert!(std::fs::read_to_string(&overlay)
        .unwrap()
        .contains("Review v2"));
    // rollback toggles again because the pointer records previous=old active
    service
        .rollback(
            "skill",
            "review-changes",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert!(std::fs::read_to_string(&overlay)
        .unwrap()
        .contains("Review v3"));

    // first revision of a skill rolls back to the builtin baseline (overlay removed)
    let p3 = service
        .create_skill_candidate(
            None,
            "explore-codebase",
            "# Explore v2\nMap symbols first.",
            None,
            "first overlay",
        )
        .unwrap();
    let e3 = service
        .create_experiment(p3.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 700)] {
        service
            .record_sample(
                e3.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
                None,
                None,
            )
            .unwrap();
    }
    service
        .compare_experiment(e3.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    service
        .promote(
            p3.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    let explore_overlay = service.data_dir.join("skills/explore-codebase/SKILL.md");
    assert!(explore_overlay.exists());
    service
        .rollback(
            "skill",
            "explore-codebase",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert!(!explore_overlay.exists());
}

#[test]
fn generic_config_targets_promote_and_rollback_via_revision_files() {
    let (_storage, _registry, service) = setup();
    for (kind, target) in [
        ("workflow", "default"),
        ("tool", "read_file"),
        ("provider", "cargo"),
        ("context_policy", "global"),
        ("runtime_component", "router"),
    ] {
        let p1 = service
            .create_config_candidate(
                None,
                kind,
                target,
                json!({"version": 1}),
                "first config",
                None,
            )
            .unwrap();
        let e = service
            .create_experiment(p1.id.as_str(), json!({}))
            .unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 900)] {
            service
                .record_sample(
                    e.id.as_str(),
                    "f1",
                    variant,
                    0,
                    true,
                    true,
                    true,
                    duration,
                    json!({}),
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
        service
            .compare_experiment(e.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        service
            .promote(
                p1.id.as_str(),
                Some("tester"),
                GLOBAL_SCOPE_KIND,
                GLOBAL_SCOPE_ID,
            )
            .unwrap();
        assert_eq!(
            service
                .active_config(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
                .unwrap()
                .unwrap()["version"],
            1
        );
        let p2 = service
            .create_config_candidate(
                None,
                kind,
                target,
                json!({"version": 2}),
                "second config",
                None,
            )
            .unwrap();
        let e2 = service
            .create_experiment(p2.id.as_str(), json!({}))
            .unwrap();
        for (variant, duration) in [("baseline", 1000u64), ("candidate", 800)] {
            service
                .record_sample(
                    e2.id.as_str(),
                    "f1",
                    variant,
                    0,
                    true,
                    true,
                    true,
                    duration,
                    json!({}),
                    None,
                    None,
                )
                .unwrap();
        }
        service
            .compare_experiment(e2.id.as_str(), "baseline", "candidate", &policy)
            .unwrap();
        service
            .promote(
                p2.id.as_str(),
                Some("tester"),
                GLOBAL_SCOPE_KIND,
                GLOBAL_SCOPE_ID,
            )
            .unwrap();
        assert_eq!(
            service
                .active_config(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
                .unwrap()
                .unwrap()["version"],
            2
        );
        service
            .rollback(
                kind,
                target,
                GLOBAL_SCOPE_KIND,
                GLOBAL_SCOPE_ID,
                Some("tester"),
            )
            .unwrap();
        assert_eq!(
            service
                .active_config(kind, target, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
                .unwrap()
                .unwrap()["version"],
            1
        );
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

    let report = service
        .auto_evolve(&AutoEvolutionPolicy::default())
        .unwrap();
    assert_eq!(report.created_proposals.len(), 1);
    let proposal = &report.created_proposals[0];
    assert_eq!(proposal.target_kind, EvolutionTargetKind::Knowledge);
    assert_eq!(proposal.status, "proposed");
    assert_eq!(
        proposal.proposed_change["auto_key"],
        json!("repeated_command")
    );
    assert_eq!(
        proposal.proposed_change["title"],
        json!("复用重复命令的结果")
    );
    assert_eq!(proposal.proposed_change["generated_by"], json!("rule"));

    // No experiment evidence: promotion is rejected unless forced with a reason.
    let err = service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains("PROPOSAL_NOT_VALIDATED"), "{err}");
    assert!(service
        .promote_with_override(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            None
        )
        .is_err());
    let (promotion, _) = service
        .promote_with_override(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("reviewed manually"),
        )
        .unwrap();
    assert_eq!(
        promotion.override_reason.as_deref(),
        Some("reviewed manually")
    );
    assert_eq!(promotion.evidence_json["override"], json!(true));

    let second = service
        .auto_evolve(&AutoEvolutionPolicy::default())
        .unwrap();
    assert!(second.created_proposals.is_empty());
    assert_eq!(second.open_opportunities, 0);
}

#[test]
fn auto_evolve_uses_planner_drafts_and_default_target_mapping() {
    let (storage, _registry, service) = setup();
    let base = now_millis() - 10_000;
    for index in 0..2 {
        storage
            .insert_observation(&forge_domain::Observation {
                id: forge_domain::ObservationId::new(),
                kind: forge_domain::ObservationKind::RepeatedFileRead,
                run_id: forge_domain::RunId::from(format!("run-{index}")),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": "src/app.ts read twice"}),
                fingerprint: ContentId::from_bytes(format!("rfr-{index}").as_bytes()),
                context: json!({}),
                metrics: json!({"estimated_ms": 500}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Medium,
                created_at: base + index,
            })
            .unwrap();
    }
    service.aggregate_opportunities().unwrap();

    // Draft inputs expose the suggested target and sample evidence.
    let inputs = service
        .draft_inputs(&AutoEvolutionPolicy::default())
        .unwrap();
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].observation_kind, "repeated_file_read");
    assert_eq!(inputs[0].suggested_target_kind, "context_policy");
    assert!(!inputs[0].evidence.is_empty());

    // Without a draft the deterministic target is a context_policy config candidate.
    let draft = ProposalDraft {
        observation_kind: "repeated_file_read".into(),
        target_kind: Some("skill".into()),
        target_id: None,
        title: "避免重复整读文件".into(),
        rule: "同一文件不要再次整读。".into(),
        hypothesis: "LLM 草稿".into(),
        skill_id: Some("evolved-context-discipline".into()),
        content: None,
        mutation: None,
        config: None,
        risk: Some("low".into()),
        generated_by: Some("llm".into()),
    };
    let report = service
        .auto_evolve_with_drafts(&AutoEvolutionPolicy::default(), &[draft])
        .unwrap();
    assert_eq!(report.created_proposals.len(), 1);
    let proposal = &report.created_proposals[0];
    assert_eq!(proposal.target_kind, EvolutionTargetKind::Skill);
    assert_eq!(
        proposal.target_id.as_deref(),
        Some("evolved-context-discipline")
    );
    assert_eq!(proposal.proposed_change["generated_by"], json!("llm"));
    assert_eq!(
        proposal.proposed_change["auto_key"],
        json!("repeated_file_read")
    );
    assert!(proposal.proposed_change["content"]
        .as_str()
        .unwrap()
        .contains("同一文件不要再次整读"));
    assert_eq!(proposal.status, "candidate");
}

#[test]
fn auto_evolve_falls_back_to_deterministic_draft_when_planner_draft_invalid() {
    let (storage, _registry, service) = setup();
    let base = now_millis() - 10_000;
    for index in 0..2 {
        storage
            .insert_observation(&forge_domain::Observation {
                id: forge_domain::ObservationId::new(),
                kind: forge_domain::ObservationKind::RepeatedFileRead,
                run_id: forge_domain::RunId::from(format!("run-{index}")),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": "read twice"}),
                fingerprint: ContentId::from_bytes(format!("rfr-b-{index}").as_bytes()),
                context: json!({}),
                metrics: json!({}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Medium,
                created_at: base + index,
            })
            .unwrap();
    }
    let broken = ProposalDraft {
        observation_kind: "repeated_file_read".into(),
        target_kind: Some("skill".into()),
        target_id: None,
        title: "   ".into(),
        rule: String::new(),
        hypothesis: String::new(),
        skill_id: None,
        content: None,
        mutation: None,
        config: None,
        risk: None,
        generated_by: Some("llm".into()),
    };
    let report = service
        .auto_evolve_with_drafts(&AutoEvolutionPolicy::default(), &[broken])
        .unwrap();
    assert_eq!(report.created_proposals.len(), 1);
    let proposal = &report.created_proposals[0];
    assert_eq!(proposal.target_kind, EvolutionTargetKind::ContextPolicy);
    assert_eq!(
        proposal.proposed_change["config"]["max_total_tokens"],
        json!(4500)
    );
    assert_eq!(proposal.proposed_change["generated_by"], json!("rule"));
}

#[test]
fn effectiveness_compares_observation_rate_before_and_after_promotion() {
    let (storage, _registry, service) = setup();
    let base = now_millis() - 10_000;
    storage
        .upsert_project(&forge_domain::Project {
            id: forge_domain::ProjectId::from("eff-project"),
            name: "eff".into(),
            root: "/tmp/eff-project".into(),
            created_at: base,
            updated_at: base,
        })
        .unwrap();
    for index in 0..2 {
        let run = forge_domain::Run {
            id: forge_domain::RunId::new(),
            project_id: forge_domain::ProjectId::from("eff-project"),
            request: "before".into(),
            strategy: forge_domain::ExecutionStrategy::Focused,
            status: forge_domain::RunStatus::Completed,
            risk: forge_domain::RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: base + index,
            updated_at: base + index,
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
                subject: json!({"message": "same command twice"}),
                fingerprint: ContentId::from_bytes(format!("eff-cmd-{index}").as_bytes()),
                context: json!({}),
                metrics: json!({"estimated_ms": 700}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Medium,
                created_at: base + index,
            })
            .unwrap();
    }
    let report = service
        .auto_evolve(&AutoEvolutionPolicy::default())
        .unwrap();
    let proposal = &report.created_proposals[0];
    let (promotion, _) = service
        .promote_with_override(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("validated manually"),
        )
        .unwrap();
    assert_eq!(
        promotion.evidence_json["observation_kind"],
        json!("repeated_command")
    );

    // Two observed runs after the promotion (each has a non-target observation row,
    // so their run_id is in the observed-run denominator with 0 target hits).
    for index in 0..2 {
        let created = promotion.created_at + 500 + index;
        let run_id = forge_domain::RunId::new();
        storage
            .insert_run(&forge_domain::Run {
                id: run_id.clone(),
                project_id: forge_domain::ProjectId::from("eff-project"),
                request: "after".into(),
                strategy: forge_domain::ExecutionStrategy::Focused,
                status: forge_domain::RunStatus::Completed,
                risk: forge_domain::RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: created,
                updated_at: created,
            })
            .unwrap();
        storage
            .insert_observation(&forge_domain::Observation {
                id: forge_domain::ObservationId::new(),
                kind: forge_domain::ObservationKind::ExcessiveContext,
                run_id: run_id.clone(),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": "benign context note"}),
                fingerprint: ContentId::from_bytes(format!("eff-other-after-{index}").as_bytes()),
                context: json!({}),
                metrics: json!({}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Low,
                created_at: created,
            })
            .unwrap();
    }
    // Unobserved DB runs after promotion must NOT inflate the denominator.
    for extra in 0..3 {
        let created = promotion.created_at + 900 + extra;
        storage
            .insert_run(&forge_domain::Run {
                id: forge_domain::RunId::new(),
                project_id: forge_domain::ProjectId::from("eff-project"),
                request: "unobserved run".into(),
                strategy: forge_domain::ExecutionStrategy::Focused,
                status: forge_domain::RunStatus::Completed,
                risk: forge_domain::RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: created,
                updated_at: created,
            })
            .unwrap();
    }
    // Mark only one of the two after-runs as having actually injected the experience.
    let after_runs = storage.list_runs(None, 100).unwrap();
    let after_obs = storage
        .list_observations(
            None,
            Some(forge_domain::ObservationKind::ExcessiveContext),
            10,
        )
        .unwrap();
    let applied_run_id = after_obs
        .iter()
        .map(|o| o.run_id.clone())
        .find(|id| after_runs.iter().any(|r| r.id == *id))
        .unwrap();
    storage
        .append_event(forge_store::NewEvent {
            project_id: Some("eff-project".into()),
            run_id: Some(applied_run_id.as_str().to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "evolution.applied".into(),
            payload_json: json!({"experienceIds": [promotion.target_id], "knowledgeIds": []})
                .to_string(),
        })
        .unwrap();
    let rows = service.effectiveness(10).unwrap();
    let row = rows.first().expect("effectiveness row");
    assert_eq!(row.target_kind, "knowledge");
    assert_eq!(row.observation_kind, "repeated_command");
    assert_eq!(row.occurrences_before, 2);
    assert_eq!(row.occurrences_after, 0);
    assert_eq!(row.runs_before, 2);
    assert_eq!(row.runs_after, 2);
    assert_eq!(row.verdict, "improved");
    assert!(row.change_pct.unwrap() <= -20.0);
    assert_eq!(row.status.as_deref(), Some("active"));
    assert!(!row.rollback_recommended);
    assert_eq!(row.applied_runs_after, 1);
    assert_eq!(row.applied_occurrences_after, 0);
    assert_eq!(row.applied_rate_after, Some(0.0));
}

#[test]
fn cooldown_blocks_boundaries_and_rejected_kind_reproposes_with_fresh_evidence() {
    use super::auto::cooldown_blocks;
    assert!(cooldown_blocks(1_000, 2_000, 0, 2, 10_000));
    assert!(!cooldown_blocks(1_000, 2_000, 2, 2, 10_000));
    assert!(!cooldown_blocks(1_000, 11_000, 0, 2, 10_000));

    let (storage, _registry, service) = setup();
    storage
        .upsert_project(&forge_domain::Project {
            id: forge_domain::ProjectId::from("proj-a"),
            name: "proj-a".into(),
            root: "/tmp/proj-a-cooldown".into(),
            created_at: now_millis() - 6_000,
            updated_at: now_millis() - 6_000,
        })
        .unwrap();
    let run_id = forge_domain::RunId::from("proj-a-run-1");
    storage
        .insert_run(&forge_domain::Run {
            id: run_id.clone(),
            project_id: forge_domain::ProjectId::from("proj-a"),
            request: "read same file twice".into(),
            strategy: forge_domain::ExecutionStrategy::Focused,
            status: forge_domain::RunStatus::Completed,
            risk: forge_domain::RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now_millis() - 5_000,
            updated_at: now_millis() - 5_000,
        })
        .unwrap();
    let base = now_millis() - 4_000;
    for index in 0..2 {
        storage
            .insert_observation(&forge_domain::Observation {
                id: forge_domain::ObservationId::new(),
                kind: forge_domain::ObservationKind::RepeatedDiagnostic,
                run_id: run_id.clone(),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": format!("src/config.rs read twice {index}")}),
                fingerprint: ContentId::from_bytes(format!("rfr-seed-{index}").as_bytes()),
                context: json!({"project_id": "proj-a"}),
                metrics: json!({}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Medium,
                created_at: base + index,
            })
            .unwrap();
    }
    service.aggregate_opportunities().unwrap();
    let opps = service.list_opportunities(100).unwrap();
    let report = service
        .auto_propose(&opps, &AutoEvolutionPolicy::default())
        .unwrap();
    assert_eq!(report.created_proposals.len(), 1);
    let p1 = report.created_proposals[0].clone();
    assert_eq!(p1.target_kind, EvolutionTargetKind::Knowledge);
    assert_eq!(p1.proposed_change["scope"]["projectId"], json!("proj-a"));

    service.reject_proposal(p1.id.as_str()).unwrap();
    // Inside cooldown with no new observations: skipped with explicit cooldown reason.
    let skipped = service
        .auto_propose(&opps, &AutoEvolutionPolicy::default())
        .unwrap();
    assert!(skipped.created_proposals.is_empty());
    assert!(
        skipped
            .skip_reasons
            .iter()
            .any(|s| s.kind == "repeated_diagnostic" && s.reason == "cooldown"),
        "{:?}",
        skipped.skip_reasons
    );

    // Fresh observations after rejection meet min_new_obs -> re-propose even in cooldown, linked via revised_from.
    for index in 0..2 {
        storage
            .insert_observation(&forge_domain::Observation {
                id: forge_domain::ObservationId::new(),
                kind: forge_domain::ObservationKind::RepeatedDiagnostic,
                run_id: run_id.clone(),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": format!("src/other.rs read again {index}")}),
                fingerprint: ContentId::from_bytes(format!("rfr-fresh-{index}").as_bytes()),
                context: json!({"project_id": "proj-a"}),
                metrics: json!({}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Medium,
                created_at: p1.updated_at + 50 + index,
            })
            .unwrap();
    }
    let fresh_opps = service.list_opportunities(100).unwrap();
    let reopened = service
        .auto_propose(&fresh_opps, &AutoEvolutionPolicy::default())
        .unwrap();
    assert_eq!(
        reopened.created_proposals.len(),
        1,
        "{:?}",
        reopened.skip_reasons
    );
    assert_eq!(
        reopened.created_proposals[0].proposed_change["revised_from"],
        json!(p1.id.as_str())
    );
}

#[test]
fn knowledge_promote_scope_dedupe_and_inconclusive_override_rules() {
    let (storage, _registry, service) = setup();
    // Rejected cannot be promoted even with override; inconclusive can be adopted with override.
    let p_rej = service
        .create_knowledge_candidate(None, "r1", "rule one unique", json!({}), "h")
        .unwrap();
    service.reject_proposal(p_rej.id.as_str()).unwrap();
    assert!(service
        .promote_with_override(
            p_rej.id.as_str(),
            Some("me"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("try")
        )
        .is_err());

    let p_inc = service
        .create_knowledge_candidate(None, "r-inc", "rule inconclusive unique", json!({}), "h")
        .unwrap();
    storage
        .set_evolution_proposal_status(p_inc.id.as_str(), "inconclusive", now_millis())
        .unwrap();
    assert!(service
        .promote(
            p_inc.id.as_str(),
            Some("me"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID
        )
        .is_err());
    let (inc_promo, _) = service
        .promote_with_options(
            p_inc.id.as_str(),
            Some("me"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("人工审阅后采纳无定论提案"),
            Some(KnowledgeScopeOverride::Project("proj-a".into())),
        )
        .unwrap();
    let exp = storage
        .list_experiences(None, 100)
        .unwrap()
        .into_iter()
        .find(|e| e.id == inc_promo.target_id)
        .unwrap();
    assert_eq!(exp.status, ExperienceStatus::Active);
    assert!(forge_knowledge::experience_in_scope(
        &exp.scope_json,
        Some("proj-a")
    ));
    assert!(!forge_knowledge::experience_in_scope(
        &exp.scope_json,
        Some("proj-b")
    ));

    // Same rule text adopted from another proposal reuses the same experience row (no duplicates).
    let p_same_rule = service
        .create_knowledge_candidate(
            None,
            "r-inc-alt",
            "rule inconclusive unique",
            json!({}),
            "h",
        )
        .unwrap();
    let (p2_promo, _) = service
        .promote_with_options(
            p_same_rule.id.as_str(),
            Some("me"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("same rule"),
            None,
        )
        .unwrap();
    assert_eq!(
        p2_promo.target_id, inc_promo.target_id,
        "same rule must dedupe to same experience"
    );
    let active_same_rule = storage
        .list_experiences(None, 100)
        .unwrap()
        .into_iter()
        .filter(|e| {
            e.rule.trim() == "rule inconclusive unique" && e.status != ExperienceStatus::Deprecated
        })
        .count();
    assert_eq!(active_same_rule, 1);

    // Rollback marks the promoted proposal rolled_back (not permanently promoted).
    service
        .rollback(
            "knowledge",
            &inc_promo.target_id,
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("me"),
        )
        .unwrap();
    let statuses: Vec<String> = service
        .list_proposals(100)
        .unwrap()
        .into_iter()
        .filter(|p| p.id == p_inc.id)
        .map(|p| p.status)
        .collect();
    assert_eq!(statuses, vec!["rolled_back".to_string()]);
}

#[test]
fn promoted_context_policy_config_drives_context_budget() {
    let (_storage, _registry, service) = setup();
    assert_eq!(service.context_budget(6000), 6000);
    let proposal = service
        .create_config_candidate(
            None,
            "context_policy",
            "global",
            json!({"max_total_tokens": 4200}),
            "tighten global context budget",
            None,
        )
        .unwrap();
    let experiment = service
        .create_experiment(proposal.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 800)] {
        service
            .record_sample(
                experiment.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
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
    service
        .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(service.context_budget(6000), 4200);
    service
        .rollback(
            "context_policy",
            "global",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert_eq!(service.context_budget(6000), 6000);
}

#[test]
fn auto_evolve_deterministic_skill_target_for_strategy_observations() {
    let (storage, _registry, service) = setup();
    let base = now_millis() - 10_000;
    for index in 0..2 {
        storage
            .insert_observation(&forge_domain::Observation {
                id: forge_domain::ObservationId::new(),
                kind: forge_domain::ObservationKind::SuccessfulStrategy,
                run_id: forge_domain::RunId::from(format!("strategy-run-{index}")),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": "verified delivery"}),
                fingerprint: ContentId::from_bytes(b"strategy-same"),
                context: json!({}),
                metrics: json!({"tool_calls": 8}),
                evidence: vec![],
                severity: forge_domain::ObservationSeverity::Low,
                created_at: base + index,
            })
            .unwrap();
    }
    let report = service
        .auto_evolve(&AutoEvolutionPolicy::default())
        .unwrap();
    assert_eq!(report.created_proposals.len(), 1);
    let proposal = &report.created_proposals[0];
    assert_eq!(proposal.target_kind, EvolutionTargetKind::Skill);
    assert_eq!(
        proposal.target_id.as_deref(),
        Some("evolved-successful-strategy")
    );
    assert_eq!(proposal.proposed_change["generated_by"], json!("rule"));

    let experiment = service
        .create_experiment(proposal.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 800)] {
        service
            .record_sample(
                experiment.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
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
    service
        .compare_experiment(experiment.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    let overlay = service
        .data_dir
        .join("skills/evolved-successful-strategy/SKILL.md");
    let content = std::fs::read_to_string(&overlay).unwrap();
    assert!(content.contains("复用已验证的交付路径"), "{content}");
    service
        .rollback(
            "skill",
            "evolved-successful-strategy",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    assert!(!overlay.exists());
}

#[test]
fn send_to_lab_forks_workspace_snapshot_into_lab_candidate() {
    let (_storage, _registry, service) = setup();
    let workspace = std::env::temp_dir().join(format!("forge-evo-lab-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(
        workspace.join("Cargo.toml"),
        "[package]\nname = \"ui-native\"\n",
    )
    .unwrap();
    let proposal = service
        .create_config_candidate(
            None,
            "runtime_component",
            "forge",
            json!({"build": "nsh build apps/desktop/ui"}),
            "evaluate a self-built forge runtime bundle",
            None,
        )
        .unwrap();
    let candidate = service
        .send_to_lab(proposal.id.as_str(), &workspace)
        .unwrap();
    assert!(!candidate.base_snapshot_id.is_empty());
    assert_eq!(candidate.status, "created");
    let updated = service.get_proposal(proposal.id.as_str()).unwrap();
    assert_eq!(
        updated.proposed_change["lab_candidate_id"],
        json!(candidate.id.as_str())
    );
    assert_eq!(
        updated.proposed_change["lab_snapshot_id"],
        json!(candidate.base_snapshot_id.as_str())
    );
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn playbook_candidate_promotes_injects_and_rolls_back() {
    let (storage, _registry, service) = setup();
    let now = now_millis();
    storage
        .upsert_project(&forge_domain::Project {
            id: forge_domain::ProjectId::from("proj-pb"),
            name: "pb".into(),
            root: "/tmp/pb".into(),
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    let knowledge = KnowledgeService::new(storage.clone());
    let (exp, _) = knowledge
        .add_experience_candidate(
            "复用命令",
            "相同命令直接复用上一次输出。",
            json!({"projectId": "proj-pb"}),
            json!({}),
        )
        .unwrap();
    knowledge
        .set_experience_status(&exp.id, forge_domain::ExperienceStatus::Active)
        .unwrap();
    let experiences = knowledge.list_experiences(None, 10).unwrap();
    let (content, source_ids) = forge_knowledge::compile_playbook(&experiences);
    assert!(content.contains("相同命令直接复用上一次输出"));
    let proposal = service
        .create_playbook_candidate("proj-pb", "记忆手册", &content, &source_ids, "整理经验")
        .unwrap();
    assert_eq!(proposal.target_kind, EvolutionTargetKind::Playbook);
    assert_eq!(proposal.status, "candidate");
    assert_eq!(proposal.candidate_revision, Some(1));
    assert_eq!(proposal.proposed_change["generated_by"], json!("curator"));
    assert!(service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID
        )
        .is_err());

    let exp1 = service
        .create_experiment(proposal.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 800u64)] {
        service
            .record_sample(
                exp1.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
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
    service
        .compare_experiment(exp1.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    let (promotion, pointer) = service
        .promote(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(promotion.target_kind, "playbook");
    assert_eq!(pointer.active_revision, 1);
    assert_eq!(
        knowledge
            .active_playbook("proj-pb")
            .unwrap()
            .unwrap()
            .revision,
        1
    );
    assert!(storage
        .get_playbook_revision("proj-pb", 1)
        .unwrap()
        .is_some());
    let (fragment, _, _) = knowledge
        .context_fragment_with_refs(Some("proj-pb"), 4)
        .unwrap();
    assert!(
        fragment.contains("Project memory playbook")
            && fragment.contains("相同命令直接复用上一次输出"),
        "{fragment}"
    );

    let (exp2, _) = knowledge
        .add_experience_candidate(
            "编辑前读取",
            "编辑前重新读取文件。",
            json!({"projectId": "proj-pb"}),
            json!({}),
        )
        .unwrap();
    knowledge
        .set_experience_status(&exp2.id, forge_domain::ExperienceStatus::Active)
        .unwrap();
    let experiences2 = knowledge.list_experiences(None, 20).unwrap();
    let (content2, source_ids2) = forge_knowledge::compile_playbook(&experiences2);
    assert!(content2.contains("编辑前重新读取文件"));
    let proposal2 = service
        .create_playbook_candidate(
            "proj-pb",
            "记忆手册 v2",
            &content2,
            &source_ids2,
            "整理经验 v2",
        )
        .unwrap();
    assert_eq!(proposal2.candidate_revision, Some(2));
    let exp3 = service
        .create_experiment(proposal2.id.as_str(), json!({}))
        .unwrap();
    for (variant, duration) in [("baseline", 1000u64), ("candidate", 800u64)] {
        service
            .record_sample(
                exp3.id.as_str(),
                "f1",
                variant,
                0,
                true,
                true,
                true,
                duration,
                json!({}),
                None,
                None,
            )
            .unwrap();
    }
    service
        .compare_experiment(exp3.id.as_str(), "baseline", "candidate", &policy)
        .unwrap();
    service
        .promote(
            proposal2.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    let rev2 = knowledge.active_playbook("proj-pb").unwrap().unwrap();
    assert_eq!(rev2.revision, 2);
    assert!(rev2.content.contains("编辑前重新读取文件"));
    service
        .rollback(
            "playbook",
            "proj-pb",
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some("tester"),
        )
        .unwrap();
    let rev1 = knowledge.active_playbook("proj-pb").unwrap().unwrap();
    assert_eq!(rev1.revision, 1);
    assert!(!rev1.content.contains("编辑前重新读取文件"));
}
