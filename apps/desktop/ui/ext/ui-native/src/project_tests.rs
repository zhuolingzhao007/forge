use crate::now_ms;
use crate::host_runtime::{install_test_runtime, tokio_rt};
use std::time::Duration;
use super::*;
use crate::mission::runner_e2e_tests::FAKE_PI_JS;
use std::{fs, time::Instant};

#[test]
fn project_routes_share_the_selected_definition_analysis_and_confirmed_knowledge_with_chat() {
    let dir = std::env::temp_dir().join(format!(
        "forge-project-chat-{}-{}",
        std::process::id(),
        now_ms()
    ));
    let root = dir.join("project");
    let data = dir.join("data");
    let runtime = dir.join("runtime");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(runtime.join("dist")).unwrap();
    fs::write(data.join("ui-settings.json"), r#"{"autoEvolve":false}"#).unwrap();
    fs::write(
        root.join("lib.rs"),
        "pub fn open_project() {}\npub fn same() {}\n",
    )
    .unwrap();
    fs::write(root.join("test.rs"), "pub fn same() { open_project(); }\n").unwrap();
    fs::write(runtime.join("dist/main.js"), FAKE_PI_JS).unwrap();
    fs::write(
        runtime.join("scenario.json"),
        json!({"rules":[
            {"contains":"open_project entry in lib.rs", "text":"knowledge received"},
            {"contains":"lib.rs:1", "text":"open_project entry in lib.rs"}
        ]})
        .to_string(),
    )
    .unwrap();
    let _runtime = tokio_rt()
        .block_on(install_test_runtime(&data, &runtime))
        .unwrap();
    let forge = forge_for(&data).unwrap();
    let request = |route, params| crate::dispatch(route, params, data.clone());
    let call = |route, params| -> Value {
        serde_json::from_str(&request(route, params).unwrap_or_else(|e| panic!("{route}: {e}")))
            .unwrap()
    };
    let project = call("/open_project", json!({"path":root}));
    let id = &project["id"];
    call("/project/prepare", json!({"projectId":id,"action":"start"}));
    let wait = |condition: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !condition() {
            assert!(start.elapsed() < Duration::from_secs(12));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&|| call("/project/status", json!({"projectId":id}))["phase"] == "ready");
    let found = call("/graph/search", json!({"project_id":id,"query":"same"}));
    let revision = &found["metadata"]["graph_revision"];
    let second = &found["symbols"][1];
    assert_eq!(second["path"], "test.rs");
    let mut params =
        json!({"project_id":id,"symbols":["same"],"selection":second,"revision":revision});
    let context = call("/graph/context", params.clone());
    assert_eq!(context["context"]["results"][0]["symbol"], *second);
    params["revision"] = json!(revision.as_u64().unwrap() + 1);
    assert!(request("/graph/context", params)
        .unwrap_err()
        .contains("重新搜索"));
    assert!(request("/graph/search", json!({"project_id":id,"workspace":data})).is_err());

    let result = call(
        "/project/analyze",
        json!({"projectId":id,"model":{"provider":"fake","id":"review"}}),
    );
    assert_eq!(result["content"], "open_project entry in lib.rs");
    assert!(result["sources"]
        .as_array()
        .unwrap()
        .contains(&json!("lib.rs")));
    assert!(!root.join("AGENTS.md").exists());
    assert_eq!(
        call("/knowledge", json!({"project_id":id}))["items"],
        json!([])
    );
    let saved = call(
        "/knowledge_add",
        json!({"project_id":id,"title":"open_project","kind":"note","content":result["content"]}),
    );
    assert_eq!(saved["item"]["projectId"], *id);
    let run = call(
        "/run",
        json!({"projectId":id,"workspace":root,"prompt":"检查 open_project", "approvalPolicy":"readonly"}),
    );
    let run_id = run["runId"].as_str().unwrap();
    wait(&|| call("/live", json!({"runIds":[run_id]}))["runs"][run_id]["running"] == false);
    let events = call("/events", json!({"run_id":run_id}));
    assert_eq!(events["transcript"], "knowledge received", "{events}");
    let knowledge = call("/knowledge", json!({"project_id":id}));
    let manifest = &knowledge["lastManifest"];
    assert_eq!(manifest["runId"], run_id);
    for entry in [
        "project-overview",
        "project-symbol:lib.rs:1",
        "project-knowledge",
    ] {
        assert!(
            manifest["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"] == entry),
            "{manifest}"
        );
    }
    let moved = dir.join("moved");
    fs::rename(&root, &moved).unwrap();
    let relocated = call("/project/rebind", json!({"projectId":id,"path":moved}));
    assert_eq!(relocated["id"], *id);
    fs::rename(&moved, &root).unwrap();
    fs::create_dir(&moved).unwrap();
    assert_eq!(
        call("/project/status", json!({"projectId":id}))["replaced"],
        true
    );
    assert!(request("/mcp/servers", json!({})).is_err());
    assert!(request("/context/index-stats", json!({"projectId":id,"purge":true})).is_err());
    let other = call(
        "/project/rebind",
        json!({"projectId":id,"path":moved,"replacement":true}),
    );
    assert_ne!(other["id"], *id);
    assert_eq!(
        call("/knowledge", json!({"project_id":other["id"]}))["items"],
        json!([])
    );
    let wrong_thread = request(
        "/run",
        json!({"workspace":moved,"threadId":run["threadId"],"prompt":"continue"}),
    );
    assert!(wrong_thread.unwrap_err().contains("另一个项目"));
    assert!(request(
        "/knowledge_add",
        json!({"project_id":id,"title":"old","content":"lost"})
    )
    .is_err());
    drop(forge);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn project_remove_route_supports_archive_and_cascade_delete_without_touching_disk() {
    use forge_domain::{ExecutionStrategy, ProjectId, RiskLevel, Run, RunId, RunStatus};

    let dir = std::env::temp_dir().join(format!(
        "forge-project-remove-{}-{}",
        std::process::id(),
        now_ms()
    ));
    let p1_dir = dir.join("alpha");
    let p2_dir = dir.join("beta");
    let data = dir.join("data");
    fs::create_dir_all(&p1_dir).unwrap();
    fs::create_dir_all(&p2_dir).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(p1_dir.join("keep.txt"), b"untouched").unwrap();

    let forge = forge_for(&data).unwrap();
    let p1 = forge.projects.open_project(&p1_dir).unwrap();
    let _p2 = forge.projects.open_project(&p2_dir).unwrap();
    assert_eq!(forge.storage.list_projects().unwrap().len(), 2);

    let run = Run {
        id: RunId::from("run-remove-1".to_string()),
        project_id: p1.id.clone(),
        request: "test".into(),
        strategy: ExecutionStrategy::Focused,
        status: RunStatus::Completed,
        risk: RiskLevel::Low,
        base_revision: None,
        plan_revision: 0,
        created_at: now_ms(),
        updated_at: now_ms(),
    };
    forge.storage.insert_run(&run).unwrap();

    let call = |mode: &str| {
        crate::dispatch(
            "/project/remove",
            json!({"projectId": p1.id.to_string(), "mode": mode}),
            data.clone(),
        )
    };

    // Archive: disappears from list_projects, history & disk untouched.
    let archived: Value = serde_json::from_str(&call("archive").unwrap()).unwrap();
    assert_eq!(archived["ok"], json!(true));
    assert_eq!(archived["mode"], json!("archive"));
    assert_eq!(forge.storage.list_projects().unwrap().len(), 1);
    assert!(forge.storage.get_run("run-remove-1").unwrap().is_some());
    assert_eq!(fs::read(p1_dir.join("keep.txt")).unwrap(), b"untouched");

    // Re-opening the folder restores the archived entry with history intact.
    forge.projects.open_project(&p1_dir).unwrap();
    assert_eq!(forge.storage.list_projects().unwrap().len(), 2);

    // Cascade delete: removes DB rows and history, still leaves disk files untouched.
    let deleted: Value = serde_json::from_str(&call("delete").unwrap()).unwrap();
    assert_eq!(deleted["mode"], json!("delete"));
    assert_eq!(deleted["removedRuns"], json!(1));
    assert_eq!(forge.storage.list_projects().unwrap().len(), 1);
    assert!(forge.storage.get_run("run-remove-1").unwrap().is_none());
    assert_eq!(fs::read(p1_dir.join("keep.txt")).unwrap(), b"untouched");

    // Running work blocks removal via bridge error surface.
    let mut busy_run = run.clone();
    busy_run.id = RunId::from("run-remove-busy".to_string());
    busy_run.project_id = ProjectId::from(_p2.id.to_string());
    busy_run.status = RunStatus::Executing;
    forge.storage.insert_run(&busy_run).unwrap();
    forge
        .storage
        .acquire_run_lease(busy_run.id.as_str(), "test-busy", None, 1, 30_000)
        .unwrap()
        .unwrap();
    crate::ui_live::insert_live_run(
        busy_run.id.as_str(),
        "sess-remove-busy".to_string(),
        busy_run.id.as_str().to_string(),
        "running",
    );
    fs::write(p2_dir.join("keep.txt"), b"untouched").unwrap();
    let removed_busy: Value = serde_json::from_str(
        &crate::dispatch(
            "/project/remove",
            json!({"projectId": _p2.id.to_string(), "mode": "delete"}),
            data.clone(),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(removed_busy["ok"], json!(true));
    assert_eq!(removed_busy["removedRuns"], json!(1));
    assert!(forge
        .storage
        .list_projects()
        .unwrap()
        .iter()
        .all(|p| p.id != _p2.id));
    assert!(forge.storage.get_run("run-remove-busy").unwrap().is_none());
    assert!(!crate::ui_live::live_map()
        .lock()
        .unwrap()
        .contains_key("run-remove-busy"));
    assert_eq!(fs::read(p2_dir.join("keep.txt")).unwrap(), b"untouched");

    drop(forge);
    let _ = fs::remove_dir_all(dir);
}
