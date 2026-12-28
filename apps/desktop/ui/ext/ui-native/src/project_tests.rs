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
    assert!(
        request("/graph/context", params)
            .unwrap_err()
            .contains("重新搜索")
    );
    assert!(request("/graph/search", json!({"project_id":id,"workspace":data})).is_err());

    let result = call(
        "/project/analyze",
        json!({"projectId":id,"model":{"provider":"fake","id":"review"}}),
    );
    assert_eq!(result["content"], "open_project entry in lib.rs");
    assert!(
        result["sources"]
            .as_array()
            .unwrap()
            .contains(&json!("lib.rs"))
    );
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
    assert!(
        request(
            "/knowledge_add",
            json!({"project_id":id,"title":"old","content":"lost"})
        )
        .is_err()
    );
    drop(forge);
    let _ = fs::remove_dir_all(dir);
}
