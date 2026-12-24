//! Project-binding behavior tests for evolution targets and consumers.

use super::*;

fn setup() -> (Arc<Storage>, EvolutionService, PathBuf) {
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    AgentRegistry::new(storage.clone())
        .ensure_builtins()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("forge-evo-scope-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let service = EvolutionService::new(storage.clone(), dir.clone());
    (storage, service, dir)
}

fn promote_force(
    service: &EvolutionService,
    proposal_id: &str,
    scope_kind: &str,
    scope_id: &str,
) -> ActiveRevisionPointer {
    let (_, pointer) = service
        .promote_with_options(
            proposal_id,
            Some("tester"),
            scope_kind,
            scope_id,
            true,
            Some("project scope unit test"),
            Some(KnowledgeScopeOverride::Global),
        )
        .unwrap();
    pointer
}

fn seed_project_run(storage: &Storage, pid: &str, run_id: &str) {
    let now = now_millis();
    storage
        .upsert_project(&Project {
            id: ProjectId::from(pid),
            name: format!("proj-{pid}"),
            root: format!("/tmp/{pid}-{}", uuid::Uuid::new_v4()),
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    storage
        .insert_run(&Run {
            id: RunId::from(run_id),
            project_id: ProjectId::from(pid),
            request: "test".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
}

fn insert_obs(storage: &Storage, run_id: &str, fingerprint: &str, created_at: i64) {
    insert_obs_in_project(storage, "", run_id, fingerprint, created_at);
}

fn insert_obs_in_project(
    storage: &Storage,
    project_id: &str,
    run_id: &str,
    fingerprint: &str,
    created_at: i64,
) {
    storage
        .insert_observation(&Observation {
            id: ObservationId::new(),
            kind: ObservationKind::RepeatedCommand,
            run_id: RunId::from(run_id),
            task_id: None,
            attempt_id: None,
            agent_instance_id: None,
            agent_genome: None,
            subject: json!({"message": fingerprint}),
            fingerprint: ContentId::from_bytes(fingerprint.as_bytes()),
            context: if project_id.is_empty() {
                json!({})
            } else {
                json!({"project_id": project_id})
            },
            metrics: json!({"estimated_ms": 120}),
            evidence: vec![],
            severity: ObservationSeverity::Low,
            created_at,
        })
        .unwrap();
}

#[test]
fn context_policy_project_override_beats_global_and_rolls_back() {
    let (_storage, service, dir) = setup();
    let global = service
        .create_config_candidate(
            None,
            "context_policy",
            "global",
            json!({"max_total_tokens": 5000}),
            "global budget",
            None,
        )
        .unwrap();
    promote_force(
        &service,
        global.id.as_str(),
        GLOBAL_SCOPE_KIND,
        GLOBAL_SCOPE_ID,
    );

    let proj = service
        .create_config_candidate(
            None,
            "context_policy",
            "global",
            json!({"max_total_tokens": 3000}),
            "project p1 budget",
            None,
        )
        .unwrap();
    promote_force(&service, proj.id.as_str(), PROJECT_SCOPE_KIND, "p1");

    assert_eq!(service.context_budget_for_project(Some("p1"), 8000), 3000);
    assert_eq!(service.context_budget_for_project(Some("p2"), 8000), 5000);
    assert_eq!(service.context_budget(8000), 5000);

    service
        .rollback(
            "context_policy",
            "global",
            PROJECT_SCOPE_KIND,
            "p1",
            Some("tester"),
        )
        .unwrap();
    assert_eq!(service.context_budget_for_project(Some("p1"), 8000), 5000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skill_project_overlay_isolated_and_rollback_restores_global_only() {
    let (_storage, service, dir) = setup();
    let global = service
        .create_skill_candidate(
            None,
            "proj-skill",
            "---\nname: proj-skill\n---\nGLOBAL V1",
            None,
            "global skill",
        )
        .unwrap();
    promote_force(
        &service,
        global.id.as_str(),
        GLOBAL_SCOPE_KIND,
        GLOBAL_SCOPE_ID,
    );

    let proj = service
        .create_skill_candidate_in_scope(
            None,
            "proj-skill",
            "---\nname: proj-skill\n---\nPROJECT V2",
            None,
            "project skill",
            Some("p1"),
        )
        .unwrap();
    promote_force(&service, proj.id.as_str(), PROJECT_SCOPE_KIND, "p1");

    let proj_file = release::project_skill_overlay_dir(&dir, "p1", "proj-skill")
        .unwrap()
        .join("SKILL.md");
    let global_file = release::skill_overlay_dir(&dir, "proj-skill")
        .unwrap()
        .join("SKILL.md");
    assert!(std::fs::read_to_string(&proj_file)
        .unwrap()
        .contains("PROJECT V2"));
    assert!(std::fs::read_to_string(&global_file)
        .unwrap()
        .contains("GLOBAL V1"));

    service
        .rollback(
            "skill",
            "proj-skill",
            PROJECT_SCOPE_KIND,
            "p1",
            Some("tester"),
        )
        .unwrap();
    assert!(
        !proj_file.exists(),
        "project overlay removed after rollback"
    );
    assert!(std::fs::read_to_string(&global_file)
        .unwrap()
        .contains("GLOBAL V1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn agent_project_override_does_not_change_global_agent_revision() {
    let (_storage, service, dir) = setup();
    let registry = AgentRegistry::new(_storage.clone());
    let before = registry.active_revision("builtin:general").unwrap();
    let proposal = service
        .create_agent_candidate(
            None,
            "builtin:general",
            "project instructions",
            &json!({"kind": "set_instructions", "instructions": "P1-ONLY-INSTRUCTION"}),
        )
        .unwrap();
    promote_force(&service, proposal.id.as_str(), PROJECT_SCOPE_KIND, "p1");

    let p1_rev = service
        .agent_revision_for_project("builtin:general", Some("p1"))
        .unwrap();
    assert!(p1_rev.instructions.contains("P1-ONLY-INSTRUCTION"));
    let p2_rev = service
        .agent_revision_for_project("builtin:general", Some("p2"))
        .unwrap();
    assert!(!p2_rev.instructions.contains("P1-ONLY-INSTRUCTION"));
    assert_eq!(
        registry
            .active_revision("builtin:general")
            .unwrap()
            .revision,
        before.revision
    );

    service
        .rollback(
            "agent",
            "builtin:general",
            PROJECT_SCOPE_KIND,
            "p1",
            Some("tester"),
        )
        .unwrap();
    let after = service
        .agent_revision_for_project("builtin:general", Some("p1"))
        .unwrap();
    assert!(!after.instructions.contains("P1-ONLY-INSTRUCTION"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opportunities_and_auto_proposals_are_project_scoped() {
    let (storage, service, dir) = setup();
    seed_project_run(&storage, "p1", "run-p1");
    seed_project_run(&storage, "p2", "run-p2");
    let now = now_millis();
    insert_obs(&storage, "run-p1", "cmd:cargo test", now - 10);
    insert_obs(&storage, "run-p2", "cmd:cargo test", now - 5);

    let opps = service.aggregate_opportunities().unwrap();
    assert_eq!(
        opps.len(),
        2,
        "same kind+fingerprint in 2 projects → 2 opportunities"
    );
    let p1 = opps.iter().find(|o| o.project_id == "p1").unwrap();
    assert_eq!(p1.occurrence_count, 1);
    assert_eq!(p1.distinct_runs, 1);
    assert!(opps.iter().any(|o| o.project_id == "p2"));

    // Re-aggregating is idempotent (2 rows, not 4).
    let again = service.aggregate_opportunities().unwrap();
    assert_eq!(again.len(), 2);

    let policy = AutoEvolutionPolicy {
        min_occurrences: 1,
        min_confidence: 0.1,
        ..Default::default()
    };
    let report = service.auto_propose(&opps, &policy).unwrap();
    assert_eq!(
        report.created_proposals.len(),
        2,
        "project A proposal must not block project B: {:?}",
        report.skip_reasons
    );
    let projects: BTreeSet<String> = report
        .created_proposals
        .iter()
        .filter_map(|p| {
            p.proposed_change
                .get("project_scope_id")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .collect();
    assert_eq!(
        projects,
        BTreeSet::from(["p1".to_string(), "p2".to_string()])
    );

    // Global dedupe within the same project still blocks duplicates.
    let second = service.auto_propose(&opps, &policy).unwrap();
    assert_eq!(second.created_proposals.len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn effectiveness_for_project_counts_only_that_projects_runs() {
    let (storage, service, dir) = setup();
    seed_project_run(&storage, "p1", "run-p1-eff");
    seed_project_run(&storage, "p2", "run-p2-eff");
    let t0 = now_millis() - 60_000;
    // Before promotion window: p1 had 4 runs with waste; p2 has 0.
    for i in 0..4 {
        insert_obs_in_project(
            &storage,
            "p1",
            &format!("run-p1-before-{i}"),
            &format!("before-{i}"),
            t0 + i,
        );
    }
    let proposal = service
        .create_knowledge_candidate(
            None,
            "p1 only rule",
            "avoid duplicate commands",
            json!({"projectId": "p1", "observation_kind": "repeated_command"}),
            "test",
        )
        .unwrap();
    promote_force(&service, proposal.id.as_str(), PROJECT_SCOPE_KIND, "p1");
    let promo_time = now_millis();
    // After promotion: 4 runs in p2 (other project!) and 2 in p1.
    for i in 0..4 {
        insert_obs_in_project(
            &storage,
            "p2",
            &format!("run-p2-after-{i}"),
            &format!("after-p2-{i}"),
            promo_time + 10 + i,
        );
    }
    for i in 0..2 {
        insert_obs_in_project(
            &storage,
            "p1",
            &format!("run-p1-after-{i}"),
            &format!("after-p1-{i}"),
            promo_time + 20 + i,
        );
    }

    let rows = service.effectiveness_for_project(Some("p1"), 50).unwrap();
    let row = rows.iter().find(|r| r.title == "p1 only rule").unwrap();
    assert_eq!(
        row.runs_before, 4,
        "runs_before counts only p1's 4 before runs"
    );
    assert_eq!(
        row.runs_after, 2,
        "runs_after counts only p1's 2 after runs, not p2's 4"
    );
    assert_eq!(row.occurrences_before, 4);
    assert_eq!(row.occurrences_after, 2);
    let _ = std::fs::remove_dir_all(&dir);
}
