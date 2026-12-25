use super::*;
use crate::cli_support::*;
use forge_application::Forge;

use forge_domain::*;

use forge_tools::{ToolGateway, WritePolicy};
use forge_verification::VerificationOutcome;

use forge_runtime::ToolHandler;

use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use std::sync::atomic::{AtomicU64, Ordering};

#[test]
fn team_isolation_defaults_to_slot_and_maps_legacy_worktree() {
    assert_eq!(crate::team_run::default_isolation(), "slot");
    assert_eq!(crate::team_run::normalize_isolation("").unwrap(), "slot");
    assert_eq!(
        crate::team_run::normalize_isolation("worktree").unwrap(),
        "slot"
    );
    assert_eq!(
        crate::team_run::normalize_isolation("slot").unwrap(),
        "slot"
    );
    assert_eq!(
        crate::team_run::normalize_isolation("layerfs").unwrap(),
        "layerfs"
    );
    assert_eq!(
        crate::team_run::normalize_isolation("shared").unwrap(),
        "shared"
    );
    assert!(crate::team_run::normalize_isolation("container").is_err());

    // Unified CLI accepts --goal and --isolation without --plan.
    let goal_args = crate::team_run::parse_team_args(vec![
        "--goal".into(),
        "add health endpoint".into(),
        "--isolation".into(),
        "slot".into(),
        "--json".into(),
    ])
    .unwrap();
    assert_eq!(goal_args.goal.as_deref(), Some("add health endpoint"));
    assert_eq!(goal_args.isolation.as_deref(), Some("slot"));
    assert!(goal_args.json);

    // plan_to_mission_cards preserves non-frozen contract deps and marks verify:L5 deterministic.
    let plan: crate::team_run::PlanFile = serde_json::from_value(json!({
        "contracts": [
            {"id": "api", "owner": "T1", "version": "1", "paths": ["src/api.rs"], "frozen": false},
            {"id": "stable", "owner": "T0", "version": "1", "paths": ["src/types.rs"], "frozen": true}
        ],
        "tasks": [
            {"id": "T1", "objective": "implement api", "write_scope": ["src/api.rs"]},
            {"id": "T2", "objective": "call api", "write_scope": ["src/client.rs"], "consumes": ["api", "stable"]},
            {"id": "T3", "objective": "run L5 checks", "kind": "verify", "skills": ["verify:L5"]}
        ]
    }))
    .unwrap();
    let cards = crate::team_run::plan_to_mission_cards(&plan, None).unwrap();
    assert_eq!(cards.len(), 3);
    assert_eq!(cards[1].depends_on, vec!["T1"]);
    assert_eq!(cards[2].kind, "verify");
    assert_eq!(cards[2].verify_level, 5);
    assert_eq!(cards[2].est["deterministicVerify"], json!(true));
}

#[tokio::test]
async fn shift_left_verify_runs_checks_before_merge_and_skips_when_no_checks() {
    let dir = temp_data_dir("shift-left-verify");
    let engine = forge_verification::VerificationEngine::new(None).with_cache(false);
    // No project config => no discovered checks => skipped (Ok(None)).
    let skipped =
        crate::team_run::shift_left_verify(&engine, &dir, VerificationLevel::L2, &[], "p", "r")
            .await;
    assert_eq!(skipped, Ok(None));

    std::fs::create_dir_all(dir.join(".agent")).unwrap();
    std::fs::write(
            dir.join(".agent/project.toml"),
            "[[commands]]\nid = \"ok\"\ncapability = \"test\"\nprogram = \"sh\"\nargs = [\"-c\", \"exit 0\"]\n",
        )
        .unwrap();
    let passed =
        crate::team_run::shift_left_verify(&engine, &dir, VerificationLevel::L2, &[], "p", "r")
            .await;
    assert_eq!(
        passed,
        Ok(None),
        "passing check should return None: {passed:?}"
    );

    std::fs::write(
            dir.join(".agent/project.toml"),
            "[[commands]]\nid = \"bad\"\ncapability = \"test\"\nprogram = \"sh\"\nargs = [\"-c\", \"exit 1\"]\n",
        )
        .unwrap();
    let failed =
        crate::team_run::shift_left_verify(&engine, &dir, VerificationLevel::L2, &[], "p", "r")
            .await;
    let msg = failed
        .expect("check should fail")
        .expect("failure feedback expected");
    assert!(
        msg.contains("shift-left verification L2 failed"),
        "msg: {msg}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

fn temp_data_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("forge-cli-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn run_and_team_args_parse_context_mode() {
    let args = parse_run_args(vec!["--context-mode".into(), "do it".into()]).unwrap();
    assert!(args.context_mode);
    assert!(!parse_run_args(vec!["do it".into()]).unwrap().context_mode);
    let team = crate::team_run::parse_team_args(vec![
        "--plan".into(),
        "plan.json".into(),
        "--context-mode".into(),
    ])
    .unwrap();
    assert!(team.context_mode);
    let team_off =
        crate::team_run::parse_team_args(vec!["--plan".into(), "plan.json".into()]).unwrap();
    assert!(!team_off.context_mode);
}

#[test]
fn resume_run_args_allow_missing_prompt_and_team_plan() {
    let run = parse_run_args(vec!["--resume-run".into(), "run-1".into()]).unwrap();
    assert_eq!(run.resume_run.as_deref(), Some("run-1"));
    assert!(run.prompt.is_empty());
    let team =
        crate::team_run::parse_team_args(vec!["--resume-run".into(), "run-1".into()]).unwrap();
    assert_eq!(team.resume_run.as_deref(), Some("run-1"));
    assert!(team.plan_path.as_os_str().is_empty());
    assert!(parse_run_args(vec!["--resume-run".into()]).is_err());
    assert!(crate::team_run::parse_team_args(vec!["--resume-run".into()]).is_err());
    assert!(
        parse_run_args(vec![
            "--resume-run".into(),
            "r".into(),
            "extra prompt".into()
        ])
        .unwrap()
        .prompt
            == "extra prompt"
    );
}

#[test]
fn persisted_task_statuses_preserve_succeeded_and_reset_interrupted() {
    let mut graph = TaskGraph::new();
    for id in ["a", "b", "c"] {
        graph
            .add_task(Task {
                id: TaskId::from(id),
                run_id: RunId::from("r"),
                objective: id.into(),
                kind: TaskKind::Implement,
                status: TaskStatus::Pending,
                dependencies: vec![],
                profile: "worker".into(),
                skills: vec![],
                scope: FileScope::default(),
                isolation: "shared".into(),
                risk: RiskLevel::Low,
                acceptance: vec![],
                resources: vec![],
                revision: 0,
            })
            .unwrap();
    }
    let persisted = HashMap::from([
        ("a".to_string(), "succeeded".to_string()),
        ("b".to_string(), "running".to_string()),
        ("c".to_string(), "failed".to_string()),
    ]);
    crate::team_run::apply_persisted_task_statuses(&mut graph, &persisted);
    assert_eq!(
        graph.tasks[&TaskId::from("a")].status,
        TaskStatus::Succeeded
    );
    assert_eq!(graph.tasks[&TaskId::from("b")].status, TaskStatus::Pending);
    assert_eq!(graph.tasks[&TaskId::from("c")].status, TaskStatus::Pending);
}

#[tokio::test]
async fn recover_marks_paused_and_preserves_resume_state_and_checkpoints() {
    let dir = temp_data_dir("recover-state");
    let workspace = dir.join("ws");
    std::fs::create_dir_all(&workspace).unwrap();
    let forge = Forge::open(&dir).unwrap();
    let project = forge.projects.open_project(&workspace).unwrap();
    let run = forge
        .runs
        .create_run(
            &project.id,
            "long task",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    let mut loaded = forge.storage.get_run(run.id.as_str()).unwrap().unwrap();
    forge
        .runs
        .transition(&mut loaded, RunStatus::Executing)
        .unwrap();
    let recovery = forge.recovery();
    recovery
        .start_run(
            run.id.as_str(),
            "run",
            Some("session-1"),
            &workspace.to_string_lossy(),
            None,
            0,
            &json!({"workspace": workspace, "prompt": "long task"}),
        )
        .unwrap();
    recovery
        .checkpoint(
            run.id.as_str(),
            Some(1),
            "tool_started",
            None,
            Some("session-1"),
            None,
            &json!({"tool": "read_file"}),
        )
        .unwrap();
    let mut guard = recovery
        .acquire_lease(run.id.as_str(), "pid:test", None, 60_000)
        .unwrap();
    let code = cmd_recover(vec![
        "--data-dir".into(),
        dir.to_string_lossy().into_owned(),
        "--mark-paused".into(),
    ])
    .await
    .unwrap();
    assert_eq!(code, 0);
    // A live lease means the run is still executing: mark-paused must skip it.
    let still_running = forge.storage.get_run(run.id.as_str()).unwrap().unwrap();
    assert_eq!(still_running.status, RunStatus::Executing);
    assert!(recovery.get_lease(run.id.as_str()).unwrap().is_some());
    guard.release();
    let code = cmd_recover(vec![
        "--data-dir".into(),
        dir.to_string_lossy().into_owned(),
        "--mark-paused".into(),
    ])
    .await
    .unwrap();
    assert_eq!(code, 0);
    let paused = forge.storage.get_run(run.id.as_str()).unwrap().unwrap();
    assert_eq!(paused.status, RunStatus::Paused);
    let state = recovery.get_state(run.id.as_str()).unwrap().unwrap();
    assert_eq!(state.status, "paused");
    assert_eq!(state.phase, "paused");
    assert!(recovery.get_lease(run.id.as_str()).unwrap().is_none());
    assert!(
        recovery
            .list_checkpoints(run.id.as_str(), 10)
            .unwrap()
            .len()
            >= 3
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resolves_remembered_model_and_honors_explicit_override() {
    let dir = temp_data_dir("model");
    std::fs::write(
        dir.join("ui-settings.json"),
        r#"{"model":"magpie::mistral/deepseek-v4-1-flash-1017"}"#,
    )
    .unwrap();
    assert_eq!(
        remembered_model(&dir),
        Some(("magpie".into(), "mistral/deepseek-v4-1-flash-1017".into()))
    );
    let remembered = resolve_run_model(None, None, &dir).unwrap().unwrap();
    assert_eq!(remembered.provider, "magpie");
    assert_eq!(remembered.id, "mistral/deepseek-v4-1-flash-1017");

    let explicit = resolve_run_model(Some("magpie"), Some("mistral/mistral-5-flash"), &dir)
        .unwrap()
        .unwrap();
    assert_eq!(explicit.id, "mistral/mistral-5-flash");
    assert!(resolve_run_model(Some("magpie"), None, &dir).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ignores_missing_auto_or_malformed_remembered_model() {
    let dir = temp_data_dir("model-none");
    assert_eq!(remembered_model(&dir), None);
    std::fs::write(dir.join("ui-settings.json"), r#"{"model":"auto"}"#).unwrap();
    assert_eq!(remembered_model(&dir), None);
    std::fs::write(
        dir.join("ui-settings.json"),
        r#"{"model":"magpie-without-separator"}"#,
    )
    .unwrap();
    assert_eq!(remembered_model(&dir), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reads_remembered_context_mode_and_thinking_level() {
    let dir = temp_data_dir("remembered-flags");
    assert!(!remembered_context_mode(&dir));
    assert_eq!(remembered_thinking_level(&dir), None);
    std::fs::write(
        dir.join("ui-settings.json"),
        r#"{"contextMode":true,"thinkingLevel":"high"}"#,
    )
    .unwrap();
    assert!(remembered_context_mode(&dir));
    assert_eq!(remembered_thinking_level(&dir).as_deref(), Some("high"));
    std::fs::write(
        dir.join("ui-settings.json"),
        r#"{"contextMode":"yes","thinkingLevel":"max"}"#,
    )
    .unwrap();
    assert!(!remembered_context_mode(&dir));
    assert_eq!(remembered_thinking_level(&dir), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn prefers_final_worker_turn_for_handoff_summary() {
    assert_eq!(
        pick_worker_summary(" final summary \n", "draft\nfinal summary", "completed"),
        "final summary"
    );
    assert_eq!(
        pick_worker_summary("   ", "all text", "completed"),
        "all text"
    );
    assert_eq!(pick_worker_summary("", "  ", "failed"), "failed");
}

#[test]
fn worker_reported_blocked_or_failed_overrides_completion() {
    assert_eq!(
        apply_submitted_status(TaskStatus::Succeeded, Some("completed")),
        TaskStatus::Succeeded
    );
    assert_eq!(
        apply_submitted_status(TaskStatus::Succeeded, Some("blocked")),
        TaskStatus::Blocked
    );
    assert_eq!(
        apply_submitted_status(TaskStatus::Succeeded, Some("failed")),
        TaskStatus::Failed
    );
    assert_eq!(
        apply_submitted_status(TaskStatus::Failed, Some("blocked")),
        TaskStatus::Failed
    );
}

#[test]
fn implement_task_requires_a_successful_file_edit() {
    let mut task = Task {
        id: TaskId::from("t"),
        run_id: RunId::from("r"),
        objective: "edit".into(),
        kind: TaskKind::Implement,
        status: TaskStatus::Pending,
        dependencies: Vec::new(),
        profile: "worker".into(),
        skills: Vec::new(),
        scope: FileScope {
            read: vec!["**".into()],
            write: vec!["src/**".into()],
            exclude: vec![],
            protected: vec![],
        },
        isolation: "shared".into(),
        risk: RiskLevel::Low,
        acceptance: Vec::new(),
        resources: Vec::new(),
        revision: 0,
    };
    assert!(completed_without_edits(&task, 0));
    assert!(!completed_without_edits(&task, 1));
    task.kind = TaskKind::Verify;
    assert!(!completed_without_edits(&task, 0));
    task.kind = TaskKind::Implement;
    task.scope.write.clear();
    assert!(!completed_without_edits(&task, 0));
}

#[test]
fn plan_file_parses_contracts_consumes_and_acceptance() {
    let plan: PlanFile = serde_json::from_str(
            r#"{
              "contracts": [{"id":"api","owner":"backend","version":"v1","paths":["src/api/**"],"frozen":true,"consumers":[]}],
              "tasks": [
                {"id":"backend","objective":"build api","write_scope":["src/api/**"]},
                {"id":"ui","objective":"build ui","consumes":["api"],"affinity":"frontend","acceptance":["panel renders"]}
              ]
            }"#,
        )
        .unwrap();
    assert_eq!(plan.contracts.len(), 1);
    assert_eq!(plan.tasks[1].consumes, vec!["api"]);
    assert_eq!(plan.tasks[1].affinity.as_deref(), Some("frontend"));
    assert_eq!(plan.tasks[1].acceptance, vec!["panel renders"]);
    let registry = forge_intelligence::ContractRegistry::from_plan(&plan.contracts).unwrap();
    assert_eq!(registry.ready_ids(), vec!["api"]);
}

#[test]
fn plan_performance_lint_flags_deep_chains_and_missing_write_scope() {
    let mut plan = PlanFile {
        contracts: vec![],
        tasks: (0..6)
            .map(|i| PlanTask {
                id: format!("t{i}"),
                objective: format!("task {i}"),
                depends_on: if i == 0 {
                    vec![]
                } else {
                    vec![format!("t{}", i - 1)]
                },
                kind: Some("implement".into()),
                skills: vec![],
                write_scope: if i == 5 {
                    vec![]
                } else {
                    vec![format!("src/t{i}.rs")]
                },
                resources: vec![],
                isolation: "shared".into(),
                consumes: vec![],
                affinity: None,
                acceptance: vec![],
                agent: None,
            })
            .collect(),
    };
    let mut graph = TaskGraph::new();
    for pt in &plan.tasks {
        graph
            .add_task(Task {
                id: TaskId::from(pt.id.as_str()),
                run_id: RunId::from("r"),
                objective: pt.objective.clone(),
                kind: TaskKind::Implement,
                status: TaskStatus::Pending,
                dependencies: pt
                    .depends_on
                    .iter()
                    .map(|d| TaskId::from(d.as_str()))
                    .collect(),
                profile: "worker".into(),
                skills: vec![],
                scope: FileScope {
                    read: vec!["**".into()],
                    write: pt.write_scope.clone(),
                    exclude: vec![],
                    protected: vec![],
                },
                isolation: "shared".into(),
                risk: RiskLevel::Low,
                acceptance: vec![],
                resources: vec![],
                revision: 0,
            })
            .unwrap();
    }
    let warnings = plan_performance_lint(&graph, &plan);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("critical path depth is 6")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("without a write scope")),
        "{warnings:?}"
    );
    plan.tasks.clear();
    assert!(plan_performance_lint(&graph, &plan)
        .iter()
        .any(|w| w.contains("critical path depth is 6")));
}

#[test]
fn analytics_dispatch_requires_uuid_run_ids_and_does_not_swallow_prompts() {
    let id = RunId::new().as_str().to_string();
    assert!(is_run_analytics_invocation(&["profile".into(), id.clone()]));
    assert!(is_run_analytics_invocation(&[
        "timeline".into(),
        id.clone(),
        "--json".into()
    ]));
    assert!(is_run_analytics_invocation(&[
        "compare".into(),
        id.clone(),
        id.clone()
    ]));
    assert!(!is_run_analytics_invocation(&[
        "profile".into(),
        "the".into(),
        "database".into(),
        "queries".into()
    ]));
    assert!(!is_run_analytics_invocation(&[
        "compare".into(),
        id.clone()
    ]));
    assert!(!is_run_analytics_invocation(&[
        "fix".into(),
        "the".into(),
        "build".into()
    ]));
}

#[test]
fn profile_analytics_handles_a_run_without_any_spans() {
    let dir = temp_data_dir("analytics-empty");
    let workspace = dir.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let forge = Forge::open(&dir).unwrap();
    let project = forge.projects.open_project(&workspace).unwrap();
    let run = forge
        .runs
        .create_run(
            &project.id,
            "empty",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    let code = cmd_run_analytics(vec![
        "profile".into(),
        run.id.as_str().to_string(),
        "--data-dir".into(),
        dir.to_string_lossy().into_owned(),
        "--json".into(),
    ])
    .unwrap();
    assert_eq!(code, 0);
    let waste = cmd_run_analytics(vec![
        "waste".into(),
        run.id.as_str().to_string(),
        "--data-dir".into(),
        dir.to_string_lossy().into_owned(),
    ]);
    assert!(waste.is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn agent_model_policy_sits_between_cli_override_and_remembered_model() {
    let dir = temp_data_dir("agent-model");
    std::fs::write(
        dir.join("ui-settings.json"),
        r#"{"model":"magpie::remembered/model"}"#,
    )
    .unwrap();
    let from_agent =
        resolve_run_model_with_agent(None, None, &dir, Some(("magpie", "mistral/agent-model")))
            .unwrap()
            .unwrap();
    assert_eq!(from_agent.id, "mistral/agent-model");
    let explicit = resolve_run_model_with_agent(
        Some("magpie"),
        Some("mistral/cli-model"),
        &dir,
        Some(("magpie", "mistral/agent-model")),
    )
    .unwrap()
    .unwrap();
    assert_eq!(explicit.id, "mistral/cli-model");
    let remembered = resolve_run_model_with_agent(None, None, &dir, None)
        .unwrap()
        .unwrap();
    assert_eq!(remembered.id, "remembered/model");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn plan_file_parses_explicit_task_agent() {
    let plan: PlanFile = serde_json::from_str(
            r#"{"tasks":[{"id":"t1","objective":"ui","agent":"nsh-engineer","kind":"implement","write_scope":["src/**"]}]}"#,
        )
        .unwrap();
    assert_eq!(plan.tasks[0].agent.as_deref(), Some("nsh-engineer"));
    let defaulted: PlanFile =
        serde_json::from_str(r#"{"tasks":[{"id":"t1","objective":"ui"}]}"#).unwrap();
    assert!(defaulted.tasks[0].agent.is_none());
}

#[test]
fn team_task_assignment_prefers_matching_capability_and_balances_load() {
    let mut contexts = HashMap::new();
    contexts.insert(
        "builtin:rust-engineer".to_string(),
        AgentRunContext {
            agent_id: "builtin:rust-engineer".into(),
            agent_revision: 1,
            content_hash: "test-hash-rust".into(),
            instance_id: Some("ai-rust".into()),
            display_name: "Rust Engineer".into(),
            instructions: "rust".into(),
            model_provider: None,
            model_model: None,
            tools: vec![],
            capabilities: vec!["language.rust".into(), "engineering.implementation".into()],
            skills: vec!["implement-feature".into()],
        },
    );
    contexts.insert(
        "builtin:nsh-engineer".to_string(),
        AgentRunContext {
            agent_id: "builtin:nsh-engineer".into(),
            agent_revision: 1,
            content_hash: "test-hash-nsh".into(),
            instance_id: Some("ai-nsh".into()),
            display_name: "NSH Engineer".into(),
            instructions: "nsh".into(),
            model_provider: None,
            model_model: None,
            tools: vec![],
            capabilities: vec!["framework.nsh".into(), "ui.layout".into()],
            skills: vec!["implement-feature".into()],
        },
    );
    let order = vec![
        "builtin:rust-engineer".to_string(),
        "builtin:nsh-engineer".to_string(),
    ];
    let loads = HashMap::new();
    let ui_task = PlanTask {
        id: "ui".into(),
        objective: "layout".into(),
        depends_on: vec![],
        kind: Some("implement".into()),
        skills: vec!["ui.layout".into()],
        write_scope: vec!["src/ui/**".into()],
        resources: vec![],
        isolation: "shared".into(),
        consumes: vec![],
        affinity: None,
        acceptance: vec![],
        agent: None,
    };
    let chosen = choose_member_for_task(&ui_task, &order, &contexts, &loads).unwrap();
    assert_eq!(chosen.agent_id, "builtin:nsh-engineer");

    // With equal affinity, the member with the lower current load wins.
    let generic_task = PlanTask {
        skills: vec![],
        objective: "generic".into(),
        ..ui_task.clone()
    };
    let mut loaded = HashMap::new();
    loaded.insert("builtin:rust-engineer".to_string(), 2usize);
    let chosen = choose_member_for_task(&generic_task, &order, &contexts, &loaded).unwrap();
    assert_eq!(chosen.agent_id, "builtin:nsh-engineer");
}

#[tokio::test]
async fn advanced_foundation_vertical_slice() {
    use forge_evaluation::{
        compare_evaluations, load_independent_fixture, CommandIndependentEvaluator,
        EvaluationRequest, EvaluationSample, IndependentEvaluator, PromotionPolicy,
    };
    let dir = temp_data_dir("adv-vertical");
    let data_dir = dir.join("data");
    let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../benchmarks/fixtures/foundation/symbol-exploration");
    let fixture = load_independent_fixture(&fixture_dir).unwrap();
    let project_root = dir.join("project");
    forge_evaluation::prepare_fixture_workspace(&fixture, &project_root).unwrap();
    std::fs::create_dir_all(project_root.join(".agent")).unwrap();
    std::fs::write(
            project_root.join(".agent/project.toml"),
            "[[commands]]\nid=\"check\"\ncapability=\"type-check\"\nprogram=\"sh\"\nargs=[\"-c\", \"grep -q OrdersSheet src/orders.ts\"]\n",
        )
        .unwrap();
    let forge = Forge::open(&data_dir).unwrap();
    let project = forge.projects.open_project(&project_root).unwrap();

    // 2. Capture the current effective source snapshot (including dirty/untracked files).
    let object_store = forge_artifacts::ObjectStore::new(&data_dir, forge.storage.clone());
    let start = object_store
        .capture_snapshot(
            &project.id,
            &project_root,
            &forge_artifacts::CaptureOptions::default(),
        )
        .unwrap();
    assert!(object_store.verify_snapshot(start.id.as_str()).unwrap().ok);

    // 3. Query relevant code through Engineering Graph context.
    let graph = forge_codegraph::EngineeringGraphService::local();
    let context = graph
        .context(&project_root, &["OrdersSheet".to_string()], 2, Some(1200))
        .unwrap();
    assert_eq!(context.results[0].symbol.name, "OrdersSheet");
    assert!(context.results[0]
        .consumers
        .iter()
        .any(|r| r.path == "src/screen.ts"));
    assert_eq!(
        context.metadata.freshness,
        forge_codegraph::GraphFreshness::Current
    );

    // 4. Start an agent run with a frozen execution manifest.
    let run = forge
        .runs
        .create_run(
            &project.id,
            "wire OrdersSheet usage",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    let mut manifest = ExecutionManifest::new(run.id.clone(), "0.1.0");
    manifest.agent = Some(AgentRevisionRef {
        agent_id: AgentId::from("builtin:general"),
        revision: 1,
        content_hash: "test-agent-hash".into(),
    });
    manifest.agents = manifest.agent.clone().into_iter().collect();
    manifest.model = Some(ModelIdentity {
        provider: "test".into(),
        id: "mock".into(),
    });
    manifest.skills = vec![SkillRevisionRef {
        skill_id: "implement-feature".into(),
        version: "1.0.0".into(),
    }];
    manifest.tools = vec![ToolRevisionRef {
        name: "read_file".into(),
        version: "0.1.0".into(),
    }];
    manifest.project_snapshot = Some(start.id.clone());
    manifest.policy_fingerprint =
        forge_application::policy_fingerprint(&json!({"read_only": false}));
    manifest.pi_sdk_version = Some("0.73.1".into());
    manifest.context_manifest = None;
    manifest.unavailable = vec!["context manifest artifact not persisted".into()];
    let stored_manifest = forge.manifests().record(manifest.seal()).unwrap();
    let loaded = forge.manifests().get(run.id.as_str()).unwrap().unwrap();
    assert_eq!(loaded.fingerprint, stored_manifest.fingerprint);
    assert_eq!(loaded.project_snapshot.as_ref(), Some(&start.id));

    // Baseline independent evaluation fails before the agent changes anything.
    let baseline = CommandIndependentEvaluator
        .evaluate(&EvaluationRequest {
            fixture: fixture.clone(),
            workspace: project_root.clone(),
            variant_id: "baseline".into(),
            prompt: String::new(),
            execution_success: true,
        })
        .await
        .unwrap();
    assert!(baseline.execution_success && !baseline.checks_passed && !baseline.task_success);

    // 5. Authorized source change through ToolGateway (hash guard + write scope).
    let gateway = ToolGateway::new(&project_root, WritePolicy::Allow)
        .unwrap()
        .with_storage(forge.storage.clone(), Some(run.id.clone()));
    let read = |id: &str| forge_protocol::tools::ToolExecuteParams {
        session_id: "s".into(),
        invocation_id: "i".into(),
        tool_call_id: id.into(),
        name: "read_file".into(),
        arguments: json!({"path": "src/orders.ts"}),
    };
    let first = gateway.execute(read("r1")).await;
    let second = gateway.execute(read("r2")).await;
    assert!(first.success && second.success);
    let write = gateway
            .execute(forge_protocol::tools::ToolExecuteParams {
                session_id: "s".into(),
                invocation_id: "i".into(),
                tool_call_id: "w1".into(),
                name: "write_file".into(),
                arguments: json!({
                    "path": "src/usage.ts",
                    "content": "import { OrdersSheet } from './orders';\nexport function renderUsage() { return OrdersSheet({}); }\n"
                }),
            })
            .await;
    assert!(write.success, "write failed: {:?}", write.error);
    let context_json = json!({
        "symbol": context.results[0].symbol.name,
        "consumers": ["src/screen.ts"],
        "tests": ["src/orders.test.ts"],
    });
    let context_write = gateway
        .execute(forge_protocol::tools::ToolExecuteParams {
            session_id: "s".into(),
            invocation_id: "i".into(),
            tool_call_id: "w2".into(),
            name: "write_file".into(),
            arguments: json!({"path": "context.json", "content": context_json.to_string()}),
        })
        .await;
    assert!(
        context_write.success,
        "context write failed: {:?}",
        context_write.error
    );

    // 6. Capture the new snapshot and compute the ChangeSet.
    let end = object_store
        .capture_snapshot(
            &project.id,
            &project_root,
            &forge_artifacts::CaptureOptions {
                mode: SnapshotCaptureMode::Incremental,
                include_ignored: false,
                parent: Some(start.id.clone()),
            },
        )
        .unwrap();
    let diff = object_store
        .diff_snapshots(start.id.as_str(), end.id.as_str())
        .unwrap();
    assert!(diff
        .changes
        .iter()
        .any(|c| c.path == "src/usage.ts" && c.kind == SnapshotChangeKind::Created));
    assert!(diff
        .changes
        .iter()
        .any(|c| c.path == "context.json" && c.kind == SnapshotChangeKind::Created));
    assert!(object_store
        .verify_snapshot(end.id.as_str())
        .unwrap()
        .missing
        .is_empty());

    // 7. Execute targeted verification.
    let plan = forge
        .verification
        .plan(&project_root, VerificationLevel::L1, &[])
        .unwrap();
    let verified = forge
        .verification
        .execute(
            &project_root,
            &plan,
            Some(project.id.as_str()),
            Some(run.id.as_str()),
        )
        .await
        .unwrap();
    assert_eq!(verified.outcome, VerificationOutcome::Passed);

    // 8. Persist structured execution observations (duplicate read -> observation).
    let observations = forge.observations().collect_run(run.id.as_str()).unwrap();
    assert!(
        observations
            .iter()
            .any(|o| o.kind == ObservationKind::RepeatedFileRead),
        "expected repeated read observation, got {:?}",
        observations.iter().map(|o| o.kind).collect::<Vec<_>>()
    );
    assert!(
        forge
            .storage
            .list_observations(Some(run.id.as_str()), None, 50)
            .unwrap()
            .len()
            >= 1
    );

    // 9. Compare baseline vs candidate with the independent evaluator.
    let candidate = CommandIndependentEvaluator
        .evaluate(&EvaluationRequest {
            fixture: fixture.clone(),
            workspace: project_root.clone(),
            variant_id: "candidate".into(),
            prompt: String::new(),
            execution_success: true,
        })
        .await
        .unwrap();
    assert!(
        candidate.task_success,
        "candidate checks failed: {:?}",
        candidate.checks
    );
    let samples = vec![
        EvaluationSample::from(&baseline),
        EvaluationSample::from(&candidate),
    ];
    let comparison = compare_evaluations(
        "baseline",
        "candidate",
        &samples,
        &PromotionPolicy {
            min_paired_samples: 1,
            requires_approval: false,
            ..Default::default()
        },
    );
    assert_eq!(comparison.quality.improvements, 1);
    assert_eq!(comparison.quality.regressions, 0);
    assert!(comparison.quality.quality_noninferiority_confirmed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn evolution_cli_smoke_gate_promote_and_rollback() {
    let dir = temp_data_dir("evo-cli");
    let data_dir = dir.join("data");
    let data = data_dir.to_string_lossy().to_string();
    let forge = Forge::open(&data_dir).unwrap();
    let proposal = forge
        .evolution()
        .create_agent_candidate(
            None,
            "builtin:general",
            "enable review skill to reduce missed checks",
            &json!({"kind": "enable_skill", "skill": "review-changes"}),
        )
        .unwrap();
    let experiment = forge
        .evolution()
        .create_experiment(proposal.id.as_str(), json!({"paired": true}))
        .unwrap();
    for (variant, duration) in [("baseline", "1000"), ("candidate", "700")] {
        let code = evolution_cli::cmd_evolution(vec![
            "experiment".into(),
            "sample".into(),
            experiment.id.to_string(),
            "--fixture".into(),
            "f1".into(),
            "--variant".into(),
            variant.into(),
            "--duration-ms".into(),
            duration.into(),
            "--data-dir".into(),
            data.clone(),
        ])
        .unwrap();
        assert_eq!(code, 0);
    }
    evolution_cli::cmd_evolution(vec![
        "experiment".into(),
        "compare".into(),
        experiment.id.to_string(),
        "--baseline".into(),
        "baseline".into(),
        "--candidate".into(),
        "candidate".into(),
        "--min-samples".into(),
        "1".into(),
        "--no-approval".into(),
        "--json".into(),
        "--data-dir".into(),
        data.clone(),
    ])
    .unwrap();
    assert_eq!(
        forge
            .evolution()
            .get_proposal(proposal.id.as_str())
            .unwrap()
            .status,
        "eligible"
    );
    evolution_cli::cmd_evolution(vec![
        "promote".into(),
        proposal.id.to_string(),
        "--approved-by".into(),
        "tester".into(),
        "--data-dir".into(),
        data.clone(),
    ])
    .unwrap();
    assert_eq!(
        forge
            .agents()
            .active_revision("builtin:general")
            .unwrap()
            .revision,
        2
    );
    evolution_cli::cmd_evolution(vec![
        "rollback".into(),
        "--target-kind".into(),
        "agent".into(),
        "--target-id".into(),
        "builtin:general".into(),
        "--approved-by".into(),
        "tester".into(),
        "--data-dir".into(),
        data.clone(),
    ])
    .unwrap();
    assert_eq!(
        forge
            .agents()
            .active_revision("builtin:general")
            .unwrap()
            .revision,
        1
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn lab_harness_cli_mock_and_command_subjects() {
    let dir = temp_data_dir("lab-cli");
    let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../benchmarks/fixtures/foundation/symbol-exploration");
    let fixture = forge_evaluation::load_independent_fixture(&fixture_dir).unwrap();
    let ws_mock = dir.join("ws-mock");
    let ws_candidate = dir.join("ws-candidate");
    forge_evaluation::prepare_fixture_workspace(&fixture, &ws_mock).unwrap();
    forge_evaluation::prepare_fixture_workspace(&fixture, &ws_candidate).unwrap();

    let mock_code = lab_cli::cmd_lab(vec![
        "harness".into(),
        "--fixture".into(),
        fixture_dir.to_string_lossy().into_owned(),
        "--workspace".into(),
        ws_mock.to_string_lossy().into_owned(),
        "--subject-kind".into(),
        "mock".into(),
        "--id".into(),
        "mock-1".into(),
        "--json".into(),
    ])
    .await
    .unwrap();
    assert_eq!(
        mock_code, 1,
        "execution success without workspace fix must not pass acceptance"
    );

    let script = r#"printf '%s' '{"symbol":"OrdersSheet","consumers":["src/screen.ts"],"tests":["src/orders.test.ts"]}' > "{workspace}/context.json""#;
    let candidate_code = lab_cli::cmd_lab(vec![
        "harness".into(),
        "--fixture".into(),
        fixture_dir.to_string_lossy().into_owned(),
        "--workspace".into(),
        ws_candidate.to_string_lossy().into_owned(),
        "--subject-kind".into(),
        "candidate".into(),
        "--program".into(),
        "sh".into(),
        "--arg".into(),
        "-c".into(),
        "--arg".into(),
        script.into(),
        "--id".into(),
        "candidate-1".into(),
        "--json".into(),
    ])
    .await
    .unwrap();
    assert_eq!(candidate_code, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn build_context_injects_default_implement_skill_only() {
    let dir = temp_data_dir("default-skills");
    let workspace = dir.join("ws");
    std::fs::create_dir_all(&workspace).unwrap();
    let forge = Forge::open(&dir).unwrap();
    let project = forge.projects.open_project(&workspace).unwrap();
    let prompt = crate::run_cmd::build_context(
        "implement",
        "base instructions",
        &forge,
        project.id.as_str(),
        &workspace,
        None,
        None,
    )
    .unwrap();
    assert!(
        prompt.contains("implement-feature"),
        "default implement phase should inject implement-feature"
    );
    assert!(
        prompt.contains("Fix root causes"),
        "implement-feature body should carry the engineering discipline"
    );
    assert!(
        !prompt.contains("plan-changes"),
        "plan phase skill must not leak into implement phase"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
