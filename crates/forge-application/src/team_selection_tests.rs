    use super::*;
    use std::sync::Arc;

    fn candidate(id: &str, caps: &[(&str, f32)], quality: f64, cost: f64, _tier: &str) -> AgentCandidate {
        AgentCandidate {
            agent_id: AgentId::from(id),
            revision: 1,
            display_name: id.to_string(),
            capabilities: caps
                .iter()
                .map(|(cap, level)| CapabilityBinding {
                    capability: (*cap).to_string(),
                    declared_level: Some(*level),
                    measured_level: None,
                    confidence: 0.8,
                    evaluation_count: 0,
                    evidence: vec![],
                })
                .collect(),
            skills: vec![],
            confidence: 0.8,
            historical_quality: quality,
            project_affinity: 0.5,
            context_reuse: 0.5,
            expected_cost: cost,
            expected_delay: 0.5,
        }
    }

    fn req(cap: &str, level: f32, mandatory: bool) -> CapabilityRequirement {
        CapabilityRequirement {
            capability: cap.into(),
            minimum_level: level,
            importance: 1.0,
            mandatory,
            estimated_work_ms: 1000,
        }
    }

    #[test]
    fn complementary_agents_cover_frontend_and_backend() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0), ("engineering.implementation", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("framework.nsh", 1.0), ("ui.layout", 1.0), ("ui.reactive", 1.0)], 0.8, 0.6, "strong"),
            candidate("qa", &[("engineering.testing", 1.0)], 0.6, 0.3, "fast"),
        ];
        let requirements = vec![
            req("language.rust", 0.7, true),
            req("ui.layout", 0.7, true),
        ];
        let result = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: None, max_total_ms: None },
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert!(result.uncovered.is_empty());
        let ids: Vec<&str> = result.members.iter().map(|m| m.agent_id.as_str()).collect();
        assert!(ids.contains(&"rust"));
        assert!(ids.contains(&"nsh"));
        assert!(!ids.contains(&"qa"));
        assert_eq!(result.members.len(), 2);
        assert!(!result.alternatives.is_empty());
    }

    #[test]
    fn pinned_and_excluded_are_respected_and_incomplete_is_reported() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.6, "strong"),
        ];
        let requirements = vec![req("language.rust", 0.5, true), req("ui.layout", 0.5, true)];
        let pinned = vec![AgentId::from("rust")];
        let result = select_team(
            &requirements,
            &pinned,
            &[],
            &SelectionBudget::default(),
            TeamSelectionMode::Minimal,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert!(result.members.iter().any(|m| m.agent_id.as_str() == "rust"));

        let excluded = vec![AgentId::from("nsh")];
        let result = select_team(
            &requirements,
            &[],
            &excluded,
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(!result.complete);
        assert_eq!(result.uncovered.len(), 1);
        assert_eq!(result.uncovered[0].capability, "ui.layout");
        assert!(result.members.iter().all(|m| m.agent_id.as_str() != "nsh"));

        let err = select_team(
            &requirements,
            &pinned,
            &pinned,
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("pinned and excluded"));
    }

    #[test]
    fn simple_requirement_selects_minimal_single_agent_not_whole_team() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0), ("engineering.testing", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.6, "strong"),
        ];
        let requirements = vec![req("language.rust", 0.8, true)];
        let result = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: None, max_total_ms: None },
            TeamSelectionMode::Minimal,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert_eq!(result.members.len(), 1);
        assert_eq!(result.members[0].agent_id.as_str(), "rust");
        // balanced mode should also not pad the team
        let balanced = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert_eq!(balanced.members.len(), 1);
    }

    #[test]
    fn max_agents_and_cost_budget_prevent_over_budget_teams() {
        let candidates = vec![
            candidate("rust", &[("language.rust", 1.0)], 0.8, 0.4, "standard"),
            candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.6, "strong"),
        ];
        let requirements = vec![req("language.rust", 0.5, true), req("ui.layout", 0.5, true)];
        let capped_agents = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 1, max_cost: None, max_total_ms: None },
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(!capped_agents.complete);
        assert_eq!(capped_agents.members.len(), 1);
        assert_eq!(capped_agents.uncovered.len(), 1);

        let capped_cost = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: Some(0.8), max_total_ms: None },
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(!capped_cost.complete);

        let enough_budget = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget { max_agents: 4, max_cost: Some(1.0), max_total_ms: Some(5000) },
            TeamSelectionMode::Fastest,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(enough_budget.complete);
        assert_eq!(enough_budget.members.len(), 2);
        assert_eq!(enough_budget.estimated_duration_ms, Some(1000));
    }

    #[test]
    fn optional_only_requirements_still_select_covering_agents() {
        let candidates = vec![candidate("nsh", &[("ui.layout", 1.0)], 0.8, 0.5, "standard")];
        let requirements = vec![req("ui.layout", 0.5, false)];
        let result = select_team(
            &requirements,
            &[],
            &[],
            &SelectionBudget::default(),
            TeamSelectionMode::Balanced,
            &candidates,
            &default_weights(),
        )
        .unwrap();
        assert!(result.complete);
        assert_eq!(result.members.len(), 1);
        assert_eq!(result.members[0].agent_id.as_str(), "nsh");
    }

    #[test]
    fn capability_hierarchy_and_minimum_level_are_enforced() {
        let nsh = candidate("nsh", &[("ui.layout", 0.7), ("platform.ios", 0.9)], 0.8, 0.5, "standard");
        assert!(satisfied_level(&nsh, &req("ui", 0.5, true)).is_some());
        assert!(satisfied_level(&nsh, &req("ui.layout", 0.6, true)).is_some());
        assert!(satisfied_level(&nsh, &req("ui.layout", 0.9, true)).is_none());
        assert!(satisfied_level(&nsh, &req("platform", 0.8, true)).is_some());
        assert!(satisfied_level(&nsh, &req("language.rust", 0.1, true)).is_none());
    }

    #[test]
    fn service_recommend_reads_registered_agents() {
        let dir = std::env::temp_dir().join(format!(
            "forge-select-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Arc::new(forge_store::Storage::open(dir.join("forge.db")).unwrap());
        AgentRegistry::new(storage.clone()).ensure_builtins().unwrap();
        let service = TeamService::new(storage);
        let requirements = vec![
            req("framework.nsh", 0.5, true),
            req("language.rust", 0.5, true),
            req("engineering.performance", 0.5, true),
        ];
        let result = service
            .recommend(
                &requirements,
                &[],
                &[],
                SelectionBudget { max_agents: 3, max_cost: None, max_total_ms: None },
                TeamSelectionMode::Balanced,
                &default_weights(),
            )
            .unwrap();
        assert!(result.complete);
        let ids: Vec<&str> = result.members.iter().map(|m| m.agent_id.as_str()).collect();
        assert!(ids.contains(&"builtin:nsh-engineer"));
        assert!(ids.contains(&"builtin:rust-engineer"));
        let _ = std::fs::remove_dir_all(dir);
    }
