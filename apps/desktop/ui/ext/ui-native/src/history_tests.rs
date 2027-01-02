use crate::now_ms;
use crate::host_runtime::forge_for;
use forge_domain::{ExecutionStrategy, RiskLevel};
use super::*;

fn call(route: &str, params: &Value, data_dir: &Path) -> Result<Value, String> {
    let raw = match route {
        "/run/steps" => steps_route(data_dir, params),
        "/run/rollback-step" => rollback_step_route(data_dir, params),
        other => return Err(format!("unexpected route {other}")),
    }?;
    Ok(serde_json::from_str(&raw).unwrap())
}

#[test]
fn steps_route_lists_writes_and_rollback_restores_intermediate_and_initial_state() {
    let base = std::env::temp_dir().join(format!("forge-history-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let run = forge
        .runs
        .create_run(&project.id, "multi step", ExecutionStrategy::Focused, RiskLevel::Low, None)
        .unwrap();
    std::fs::write(root.join("a.txt"), "v2\n").unwrap();
    std::fs::write(root.join("new.txt"), "n1\n").unwrap();
    let run_dir = data_dir.join("checkpoints").join(run.id.as_str());
    std::fs::create_dir_all(run_dir.join("files")).unwrap();
    std::fs::create_dir_all(run_dir.join("history")).unwrap();
    std::fs::write(run_dir.join("files/a.txt"), "v0\n").unwrap();
    std::fs::write(run_dir.join("history/1.bak"), "v0\n").unwrap();
    std::fs::write(run_dir.join("history/3.bak"), "v1\n").unwrap();
    std::fs::write(
        run_dir.join("manifest.json"),
        json!([
            {"path": "a.txt", "existed": true},
            {"path": "new.txt", "existed": false}
        ])
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        run_dir.join("history.json"),
        json!([
            {"step": 1, "path": "a.txt", "existed": true, "tool": "edit_file"},
            {"step": 2, "path": "new.txt", "existed": false, "tool": "write_file"},
            {"step": 3, "path": "a.txt", "existed": true, "tool": "edit_file"}
        ])
        .to_string(),
    )
    .unwrap();

    let params = json!({"runId": run.id.as_str()});
    let listed = call("/run/steps", &params, &data_dir).unwrap();
    let steps = listed["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[0]["step"], 1);
    assert_eq!(steps[2]["tool"], "edit_file");
    assert!(call("/run/steps", &json!({"runId": "../x"}), &data_dir).is_err());

    let rolled = call(
        "/run/rollback-step",
        &json!({"runId": run.id.as_str(), "step": 1}),
        &data_dir,
    )
    .unwrap();
    assert_eq!(rolled["step"], 1);
    assert_eq!(rolled["steps"], 1);
    assert_eq!(rolled["restored"], 2);
    assert_eq!(rolled["clearedPaths"], json!(["new.txt"]));
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "v1\n");
    assert!(!root.join("new.txt").exists());
    let manifest: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(run_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest.len(), 1);
    assert_eq!(manifest[0]["path"], "a.txt");
    assert!(!run_dir.join("history/3.bak").exists());
    assert!(run_dir.join("history/1.bak").exists());
    let listed = call("/run/steps", &params, &data_dir).unwrap();
    assert_eq!(listed["steps"].as_array().unwrap().len(), 1);

    let rolled = call(
        "/run/rollback-step",
        &json!({"runId": run.id.as_str(), "step": 0}),
        &data_dir,
    )
    .unwrap();
    assert_eq!(rolled["steps"], 0);
    assert_eq!(rolled["clearedPaths"], json!(["a.txt"]));
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "v0\n");
    assert!(!run_dir.exists());
    assert!(call(
        "/run/rollback-step",
        &json!({"runId": run.id.as_str(), "step": 9}),
        &data_dir
    )
    .is_err());
    let _ = std::fs::remove_dir_all(&base);
}
