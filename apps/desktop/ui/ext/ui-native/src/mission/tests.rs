use std::sync::Arc;

use forge_application::Forge;
use forge_store::Storage;
use serde_json::json;

use super::api;
use super::decide::Command;
use super::service::MissionService;
use super::state::{reduce, replay, MissionState, STATUS_DRAFT, STATUS_PAUSED, STATUS_RUNNING};

fn test_forge() -> Arc<Forge> {
    Arc::new(Forge::with_storage(Arc::new(Storage::open_in_memory().unwrap())))
}

fn create(svc: &MissionService, autonomy: u8, idem: Option<&str>) -> String {
    svc.create(
        "proj-1".into(),
        "".into(),
        "给首页加个按钮".into(),
        Some("standard".into()),
        Some(autonomy),
        json!({}),
        json!({}),
        "user",
        idem,
    )
    .unwrap()
    .id
}



fn task_card(id: &str, deps: &[&str], scope: &[&str], est: serde_json::Value) -> super::events::TaskCard {
    serde_json::from_value(json!({
        "id": id,
        "objective": format!("task {id}"),
        "dependsOn": deps,
        "writeScope": scope,
        "est": est,
    }))
    .unwrap()
}

fn est(tokens: i64, cost: f64) -> serde_json::Value {
    json!({ "tokens": tokens, "costUsd": cost })
}

#[test]
#[ignore]
fn real_pi_mission_smoke() {
    fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
        let _ = std::fs::create_dir_all(dst);
        if let Ok(rd) = std::fs::read_dir(src) {
            for e in rd.flatten() {
                let p = e.path();
                let to = dst.join(e.file_name());
                if p.is_dir() {
                    copy_dir(&p, &to);
                } else {
                    let _ = std::fs::copy(&p, &to);
                }
            }
        }
    }
    let base = std::env::temp_dir().join(format!("forge-mission-smoke-{}", crate::now_ms()));
    let data_dir = base.join("data");
    let ws = base.join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("README.md"), "# Demo\n").unwrap();
    let home = std::env::var("HOME").unwrap();
    copy_dir(&std::path::Path::new(&home).join(".forge/pi"), &data_dir.join("pi"));
    if let Ok(s) = std::fs::read_to_string(std::path::Path::new(&home).join(".forge/ui-settings.json")) {
        let _ = std::fs::write(data_dir.join("ui-settings.json"), s);
    }
    let forge = Arc::new(Forge::open(&data_dir).unwrap());
    let project = forge.projects.open_project(&ws).unwrap();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(project.id.as_str().into(), "".into(), "创建 hello.txt，内容为 hello mission".into(), Some("quick".into()), Some(1), json!({"maxAgents": 1}), json!({"maxTokens": 200000}), "user", None)
        .unwrap()
        .id;
    let mut t = task_card("T1", &[], &["hello.txt"], est(500, 0.01));
    t.objective = "用 write_file 创建 hello.txt，内容为 hello mission".into();
    svc.execute(&id, Command::AddTasks { plan_version: 0, tasks: vec![t] }, "user", None).unwrap();
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let st = svc.state(&id).unwrap();
    if let Some(g) = st.gates.iter().find(|g| g.name == "plan_approval" && g.status == "waiting_human") {
        svc.execute(&id, Command::DecideGate { gate_id: g.id.clone(), decision: "pass".into(), result: None, decided_by: "user".into() }, "user", None).unwrap();
    }
    let st = svc.state(&id).unwrap();
    assert!(st.attempts.iter().any(|a| a.status == "queued"), "attempt should be queued: {:?}", st.attempts.iter().map(|a| (&a.id, &a.status)).collect::<Vec<_>>());
    super::runner::schedule(&forge, &st);
    let mut last = String::new();
    for _ in 0..120 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let st = svc.state(&id).unwrap();
        last = format!(
            "status={} tasks={:?} attempts={:?} triage={:?}",
            st.status,
            st.tasks.iter().map(|t| (&t.id, &t.status)).collect::<Vec<_>>(),
            st.attempts.iter().map(|a| (&a.id, &a.status, a.summary.chars().take(60).collect::<String>())).collect::<Vec<_>>(),
            st.triage.iter().map(|t| (&t.category, &t.action, &t.signature)).collect::<Vec<_>>()
        );
        if st.tasks.iter().all(|t| t.status == "merged" || t.status == "failed") {
            break;
        }
    }
    let st = svc.state(&id).unwrap();
    let content = std::fs::read_to_string(ws.join("hello.txt")).unwrap_or_default();
    eprintln!("smoke last: {last}");
    eprintln!("smoke file: {content:?}");
    assert!(st.tasks.iter().any(|t| t.status == "merged"), "task not merged: {last}");
    assert!(content.contains("hello mission"), "unexpected content: {content}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
#[ignore]
fn real_pi_mission_planner_smoke() {
    fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
        let _ = std::fs::create_dir_all(dst);
        if let Ok(rd) = std::fs::read_dir(src) {
            for e in rd.flatten() {
                let p = e.path();
                let to = dst.join(e.file_name());
                if p.is_dir() { copy_dir(&p, &to); } else { let _ = std::fs::copy(&p, &to); }
            }
        }
    }
    let base = std::env::temp_dir().join(format!("forge-mission-planner-smoke-{}", crate::now_ms()));
    let data_dir = base.join("data");
    let ws = base.join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("README.md"), "# Demo\n").unwrap();
    let home = std::env::var("HOME").unwrap();
    copy_dir(&std::path::Path::new(&home).join(".forge/pi"), &data_dir.join("pi"));
    if let Ok(s) = std::fs::read_to_string(std::path::Path::new(&home).join(".forge/ui-settings.json")) {
        let _ = std::fs::write(data_dir.join("ui-settings.json"), s);
    }
    let forge = Arc::new(Forge::open(&data_dir).unwrap());
    let project = forge.projects.open_project(&ws).unwrap();
    let svc = MissionService::new(&forge);
    let id = svc
        .create(project.id.as_str().into(), "".into(), "在项目根目录创建 hello.txt，内容为 hello mission（写入范围 hello.txt）".into(), Some("quick".into()), Some(1), json!({"maxAgents": 1}), json!({"maxTokens": 200000}), "user", None)
        .unwrap()
        .id;
    svc.execute(&id, Command::Start, "user", None).unwrap();
    let st = svc.state(&id).unwrap();
    super::runner::schedule(&forge, &st);
    // wait for planner to add tasks and open plan_approval
    let mut planned = false;
    for _ in 0..120 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let st = svc.state(&id).unwrap();
        if let Some(err) = st.inbox.iter().find(|i| i.kind == "planner_error" && i.status == "open") {
            panic!("planner error: {}", err.payload);
        }
        if !st.tasks.is_empty() && st.gates.iter().any(|g| g.name == "plan_approval" && g.status == "waiting_human") {
            planned = true;
            break;
        }
    }
    assert!(planned, "planner did not produce approved-gate plan");
    let st = svc.state(&id).unwrap();
    eprintln!("planned tasks: {:?}", st.tasks.iter().map(|t| (&t.id, &t.card.objective, &t.card.write_scope)).collect::<Vec<_>>());
    let g = st.gates.iter().find(|g| g.name == "plan_approval" && g.status == "waiting_human").unwrap().id.clone();
    svc.execute(&id, Command::DecideGate { gate_id: g, decision: "pass".into(), result: None, decided_by: "user".into() }, "user", None).unwrap();
    let st = svc.state(&id).unwrap();
    super::runner::schedule(&forge, &st);
    let mut last = String::new();
    for _ in 0..120 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let st = svc.state(&id).unwrap();
        last = format!("status={} tasks={:?} attempts={:?}", st.status, st.tasks.iter().map(|t| (&t.id, &t.status)).collect::<Vec<_>>(), st.attempts.iter().map(|a| (&a.id, &a.status, a.summary.chars().take(50).collect::<String>())).collect::<Vec<_>>());
        if st.status == "completed" || st.status == "failed" { break; }
    }
    let st = svc.state(&id).unwrap();
    let content = std::fs::read_to_string(ws.join("hello.txt")).unwrap_or_default();
    eprintln!("planner smoke last: {last}");
    eprintln!("planner smoke file: {content:?}");
    assert_eq!(st.status, "completed", "mission did not complete: {last}");
    assert!(content.contains("hello mission"), "unexpected content: {content}");
    let _ = std::fs::remove_dir_all(&base);
}

