    use super::*;
    use serde_json::json;

    fn seed_observations(storage: &Storage) {
        let now = now_millis();
        let project = Project {
            id: ProjectId::from("p1"),
            name: "evo".into(),
            root: "/tmp/evo".into(),
            created_at: now,
            updated_at: now,
        };
        storage.upsert_project(&project).unwrap();
        let fp = ContentId::from_bytes(b"repeated_read:a.ts");
        for _ in 0..2 {
            let run = Run {
                id: RunId::new(),
                project_id: project.id.clone(),
                request: "obs".into(),
                strategy: ExecutionStrategy::Focused,
                status: RunStatus::Completed,
                risk: RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: now,
                updated_at: now,
            };
            storage.insert_run(&run).unwrap();
            let obs = Observation {
                id: ObservationId::new(),
                kind: ObservationKind::RepeatedFileRead,
                run_id: run.id.clone(),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"path": "a.ts"}),
                fingerprint: fp,
                context: json!({}),
                metrics: json!({"count": 1, "estimated_ms": 50}),
                evidence: vec![],
                severity: ObservationSeverity::Medium,
                created_at: now,
            };
            storage.insert_observation(&obs).unwrap();
        }
    }

    #[test]
    fn observation_aggregation_and_proposal_experiment_store_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        seed_observations(&storage);
        let opportunities = storage.aggregate_opportunities().unwrap();
        assert_eq!(opportunities.len(), 1);
        let opp = &opportunities[0];
        assert_eq!(opp.occurrence_count, 2);
        assert_eq!(opp.distinct_runs, 2);
        assert_eq!(opp.category, "context");
        assert!(opp.estimated_benefit["avoided_ms"].as_u64().unwrap() >= 100);
        // aggregation is idempotent by opportunity key
        let again = storage.aggregate_opportunities().unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].id, opp.id);

        let now = now_millis();
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: Some(opp.id.clone()),
            target_kind: EvolutionTargetKind::Agent,
            target_id: Some("builtin:general".into()),
            baseline_revision: Some(1),
            candidate_revision: Some(2),
            hypothesis: "reduce repeated reads".into(),
            proposed_change: json!({"mutation": {"kind": "enable_skill", "skill": "review-changes"}}),
            risk: "low".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        storage.insert_evolution_proposal(&proposal).unwrap();
        assert_eq!(storage.get_evolution_proposal(proposal.id.as_str()).unwrap().unwrap(), proposal);

        let experiment = EvolutionExperiment {
            id: ExperimentId::new(),
            proposal_id: proposal.id.clone(),
            specification: json!({"paired": true}),
            baseline_fingerprint: "base".into(),
            evaluator_fingerprint: "eval".into(),
            status: "planned".into(),
            started_at: None,
            finished_at: None,
            created_at: now,
            updated_at: now,
        };
        storage.insert_evolution_experiment(&experiment).unwrap();
        let sample = EvolutionSampleRecord {
            id: "s1".into(),
            experiment_id: experiment.id.clone(),
            fixture_id: "f1".into(),
            variant_id: "candidate".into(),
            repetition: 0,
            execution_success: true,
            checks_passed: true,
            task_success: true,
            duration_ms: 120,
            metrics: json!({"model_requests": 2}),
            environment_fingerprint: "env".into(),
            runtime_fingerprint: "rt".into(),
            created_at: now,
        };
        storage.upsert_evolution_sample(&sample).unwrap();
        // upsert same unique key updates instead of duplicating
        let mut sample2 = sample.clone();
        sample2.duration_ms = 90;
        storage.upsert_evolution_sample(&sample2).unwrap();
        let samples = storage.list_evolution_samples(experiment.id.as_str()).unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].duration_ms, 90);

        let pointer = ActiveRevisionPointer {
            target_kind: "agent".into(),
            target_id: "builtin:general".into(),
            scope_kind: "global".into(),
            scope_id: "*".into(),
            active_revision: 2,
            previous_revision: Some(1),
            generation: 1,
            updated_at: now,
        };
        storage.set_active_revision(&pointer).unwrap();
        assert_eq!(
            storage.get_active_revision("agent", "builtin:general", "global", "*").unwrap().unwrap(),
            pointer
        );
        let promotion = PromotionRecord {
            id: PromotionId::new(),
            target_kind: "agent".into(),
            target_id: "builtin:general".into(),
            old_revision: Some(1),
            new_revision: Some(2),
            decision: "promoted".into(),
            approved_by: Some("tester".into()),
            created_at: now,
            rolled_back_at: None,
            override_reason: Some("manual test override".into()),
            evidence_json: serde_json::json!({"experiment_id": "exp-1"}),
        };
        storage.insert_promotion(&promotion).unwrap();
        let stored = storage.list_promotions(10).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].override_reason.as_deref(), Some("manual test override"));
        assert_eq!(stored[0].evidence_json["experiment_id"], serde_json::json!("exp-1"));
        assert!(storage.mark_latest_promotion_rolled_back("agent", "builtin:general", now).unwrap());
        assert!(storage.list_promotions(10).unwrap()[0].rolled_back_at.is_some());
    }
