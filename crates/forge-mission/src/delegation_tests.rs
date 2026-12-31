use super::*;
use crate::decide::Command;
use forge_application::{Forge, PreparedTurn};
use forge_domain::ExecutionStrategy;
use forge_store::Storage;
use std::sync::Arc;

fn plan() -> ProposedPlan {
    serde_json::from_value(json!({
        "objective": "Support both outputs",
        "acceptanceCriteria": [{"id":"AC1", "description":"Both outputs agree"}],
        "tasks": [
            {"localId":"A", "objective":"Implement JSON output", "writeScope":["src/json.rs"], "acceptanceIds":["AC1"], "skills":["format"]},
            {"localId":"B", "objective":"Implement text output", "writeScope":["src/text.rs"]},
            {"localId":"C", "objective":"Update the entry point", "writeScope":["src/main.rs"], "dependsOn":["A","B"]}
        ]
    })).unwrap()
}

fn request(project: &str) -> DelegationRequest {
    DelegationRequest {
        project: project.to_string(),
        thread: "discussion".into(),
        objective: "Add output formats".into(),
        mode: ExecutionMode::Auto,
        pipeline: Some("standard".into()),
        policy: json!({"confirmMode":"key", "maxAgents":2, "approvalPolicy":"ask"}),
    }
}

#[test]
fn automatic_routing_requires_parallel_scoped_work_within_the_selected_limits() {
    let mut req = request("project");
    assert!(req.will_delegate(&plan()));
    let mut serial = plan();
    serial.tasks[1].depends_on.push("A".into());
    assert!(!req.will_delegate(&serial));
    for path in ["src/json.rs", "../other", ".git/config", "/tmp/a", "**/*"] {
        let mut unsafe_plan = plan();
        unsafe_plan.tasks[1].write_scope = vec![path.into()];
        assert!(!req.will_delegate(&unsafe_plan), "unexpected scope {path}");
    }
    let mut large = plan();
    large.tasks[0].resources.push("heavy_build".into());
    assert!(!req.will_delegate(&large));
    req.policy["approvalPolicy"] = json!("readonly");
    assert!(!req.will_delegate(&plan()));
    req.policy["approvalPolicy"] = json!("ask");
    req.policy["maxAgents"] = json!(1);
    assert!(!req.will_delegate(&plan()));
    req.policy["maxAgents"] = json!(2);
    req.mode = ExecutionMode::Single;
    assert!(!req.will_delegate(&plan()));
    req.mode = ExecutionMode::Team;
    assert!(req.will_delegate(&serial));
}

#[test]
fn delegation_is_fenced_atomic_and_replayable_in_its_own_thread() {
    let forge = Arc::new(Forge::with_storage(Arc::new(
        Storage::open_in_memory().unwrap(),
    )));
    let project = forge.projects.open_project(std::env::temp_dir()).unwrap();
    let svc = MissionService::new(&forge);
    let req = request(project.id.as_str());
    let prepare = || PreparedTurn::new(&project, &req.objective, Some(req.thread.clone()));
    let turn = prepare().start(&forge, &json!({})).unwrap();
    let source = PlanSource {
        run_id: turn.run_id().to_owned(),
        revision: 2,
    };
    let raw = serde_json::to_string(&plan()).unwrap();
    for rev in [1, 2] {
        forge
            .storage
            .insert_plan_revision(turn.run_id(), rev, &raw, "[]", "fp")
            .unwrap();
    }
    let old = PlanSource {
        run_id: turn.run_id().to_owned(),
        revision: 1,
    };
    assert!(
        svc.conversation_plan(&req.project, &req.thread, &old)
            .is_err()
    );
    assert!(
        svc.conversation_plan("another", &req.thread, &source)
            .is_err()
    );
    assert!(
        svc.conversation_plan(&req.project, "another", &source)
            .is_err()
    );
    let mut stale = turn.fence();
    stale.generation += 1;
    assert!(svc.delegate(&stale, &req, Some(&source)).is_err());
    assert!(svc.list(None, 10).unwrap().is_empty());
    let state = svc.delegate(&turn.fence(), &req, Some(&source)).unwrap();
    assert_eq!(state.objective, plan().objective);
    assert_eq!(state.tasks.len(), 3);
    assert_eq!(state.tasks[0].card.contracts["acceptance"][0]["id"], "AC1");
    assert_eq!(state.tasks[0].card.contracts["skills"][0], "format");
    assert_eq!(state.tasks[2].card.depends_on, ["A", "B"]);
    assert_eq!(state.active_stage().unwrap().kind, "implement");
    assert_eq!(state.attempts.len(), 2);
    assert!(state.attempts.iter().all(|a| a.status == "queued"));
    assert!(svc.delegate(&turn.fence(), &req, Some(&source)).is_err());
    assert_eq!(svc.list(None, 10).unwrap().len(), 1);
    assert_eq!(
        forge
            .storage
            .get_run(turn.run_id())
            .unwrap()
            .unwrap()
            .strategy,
        ExecutionStrategy::Parallel
    );
    svc.invalidate_cache(&state.id);
    let restored = svc.detail(&state.id).unwrap();
    assert_eq!(restored["runId"], turn.run_id());
    assert_eq!(restored["threadId"], req.thread);
    assert_eq!(restored["lastSeq"], state.last_seq);
    assert_eq!(
        crate::api::list_json(&forge, None, 10).unwrap()[0]["runId"],
        turn.run_id()
    );
    let run_id = turn.run_id().to_string();
    drop(turn);
    assert!(prepare().start(&forge, &json!({})).is_err());
    assert!(forge.storage.mission_delete(&state.id).is_err());
    assert!(
        forge
            .storage
            .delete_runs(std::slice::from_ref(&run_id))
            .is_err()
    );
    assert_eq!(
        forge.storage.mission_for_run(&run_id).unwrap().as_deref(),
        Some(state.id.as_str())
    );
    svc.execute(&state.id, Command::Cancel { reason: None }, "user", None)
        .unwrap();
    assert_eq!(
        svc.last_delegation(&req).unwrap().unwrap()["status"],
        "cancelled"
    );
    let reply = prepare().start(&forge, &json!({})).unwrap();
    assert!(svc.delegate(&reply.fence(), &req, Some(&source)).is_err());
    assert_eq!(forge.storage.delete_runs(&[run_id]).unwrap(), 1);
    assert!(forge.storage.mission_get(&state.id).unwrap().is_none());
    assert!(svc.list(None, 10).unwrap().is_empty());
}

#[test]
fn manual_handoff_uses_the_saved_plan_and_keeps_strict_approval() {
    let forge = Arc::new(Forge::with_storage(Arc::new(
        Storage::open_in_memory().unwrap(),
    )));
    let project = forge.projects.open_project(std::env::temp_dir()).unwrap();
    let svc = MissionService::new(&forge);
    let mut req = request(project.id.as_str());
    req.mode = ExecutionMode::Team;
    req.policy["confirmMode"] = json!("strict");
    let first = PreparedTurn::new(&project, "Earlier constraints", Some(req.thread.clone()))
        .start(&forge, &json!({}))
        .unwrap();
    let source = PlanSource {
        run_id: first.run_id().to_owned(),
        revision: 1,
    };
    forge
        .storage
        .insert_plan_revision(
            first.run_id(),
            1,
            &serde_json::to_string(&plan()).unwrap(),
            "[]",
            "fp",
        )
        .unwrap();
    drop(first);
    let run = PreparedTurn::new(&project, "Use plan", Some(req.thread.clone()))
        .start(&forge, &json!({}))
        .unwrap();
    let state = svc.delegate(&run.fence(), &req, Some(&source)).unwrap();
    assert_eq!(
        state.policy["conversation"]["history"][0]["request"],
        "Earlier constraints"
    );
    assert_eq!(state.policy["approvedPlan"]["objective"], plan().objective);
    assert!(
        state
            .gates
            .iter()
            .any(|g| g.name == "plan_approval" && g.status == "waiting_human")
    );
    assert!(state.attempts.is_empty());
    svc.execute(&state.id, Command::Cancel { reason: None }, "user", None)
        .unwrap();
    assert!(
        forge
            .storage
            .delete_runs(std::slice::from_ref(&source.run_id))
            .is_err()
    );
    assert_eq!(
        forge
            .storage
            .delete_runs(&[source.run_id, run.run_id().into()])
            .unwrap(),
        2
    );
}
