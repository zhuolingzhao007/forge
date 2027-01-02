use crate::now_ms;
use crate::ui_live::{insert_live_run, is_cancelled, update_live};
use crate::ui_settings::save_thread_policy;
use forge_domain::{ExecutionStrategy, RiskLevel};
use super::*;

#[test]
fn transcript_thread_id_prefers_explicit_thread() {
    assert_eq!(
        transcript_thread_id(&json!({"threadId": "t1", "sessionId": "session-t1"})).as_deref(),
        Some("t1")
    );
    assert_eq!(
        transcript_thread_id(&json!({"sessionId": "session-t2"})).as_deref(),
        Some("t2")
    );
    assert_eq!(transcript_thread_id(&json!({"sessionId": "other"})), None);
    assert_eq!(transcript_thread_id(&json!({})), None);
}

#[test]
fn list_groups_runs_and_delete_task_removes_thread() {
    let base = std::env::temp_dir().join(format!("forge-task-test-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let first = forge
        .runs
        .create_run(
            &project.id,
            "first",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    let second = forge
        .runs
        .create_run(
            &project.id,
            "follow-up",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    let other = forge
        .runs
        .create_run(
            &project.id,
            "other task",
            ExecutionStrategy::Focused,
            RiskLevel::Low,
            None,
        )
        .unwrap();
    forge
        .storage
        .set_run_thread_id(first.id.as_str(), first.id.as_str())
        .unwrap();
    forge
        .storage
        .set_run_thread_id(second.id.as_str(), first.id.as_str())
        .unwrap();
    forge
        .storage
        .set_run_thread_id(other.id.as_str(), other.id.as_str())
        .unwrap();

    let listed = list_runs_json(&forge).unwrap();
    assert_eq!(listed.len(), 3);
    let thread_of = |id: &str| {
        listed
            .iter()
            .find(|row| row["id"] == id)
            .and_then(|row| row["threadId"].as_str())
            .map(str::to_string)
    };
    assert_eq!(
        thread_of(first.id.as_str()).as_deref(),
        Some(first.id.as_str())
    );
    assert_eq!(
        thread_of(second.id.as_str()).as_deref(),
        Some(first.id.as_str())
    );
    assert_eq!(
        thread_of(other.id.as_str()).as_deref(),
        Some(other.id.as_str())
    );

    let session_dir = data_dir
        .join("sessions")
        .join(format!("session-{}", first.id));
    let attachment_dir = data_dir.join("attachments").join(second.id.as_str());
    std::fs::create_dir_all(&session_dir).unwrap();
    std::fs::create_dir_all(&attachment_dir).unwrap();
    std::fs::write(session_dir.join("state.json"), "{}").unwrap();
    save_thread_policy(&data_dir, first.id.as_str(), "ask").unwrap();
    let policy_path = data_dir.join("policies").join(format!("{}.json", first.id));
    assert!(policy_path.exists());

    let lease = crate::services::agent_session::acquire_session_lease(&data_dir, first.id.as_str()).unwrap();
    assert!(delete_task_route(&data_dir, &json!({"taskId": first.id.as_str()})).is_err());
    assert!(forge.storage.get_run(first.id.as_str()).unwrap().is_some());
    assert!(session_dir.exists());
    drop(lease);

    // A live running task is cancelled first and then deleted.
    insert_live_run(
        second.id.as_str(),
        format!("session-{}", first.id),
        first.id.to_string(),
        "执行中",
    );
    let stopping_id = second.id.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        update_live(&stopping_id, |l| l.running = false);
    });

    let deleted = delete_task_route(&data_dir, &json!({"taskId": first.id.as_str()})).unwrap();
    let parsed: Value = serde_json::from_str(&deleted).unwrap();
    assert_eq!(parsed["deleted"], 2);
    assert!(!live_map().lock().unwrap().contains_key(second.id.as_str()));
    assert!(!is_cancelled(second.id.as_str()));
    assert!(forge.storage.get_run(first.id.as_str()).unwrap().is_none());
    assert!(forge.storage.get_run(second.id.as_str()).unwrap().is_none());
    assert!(forge.storage.get_run(other.id.as_str()).unwrap().is_some());
    assert!(!session_dir.exists());
    assert!(!attachment_dir.exists());
    assert!(!policy_path.exists());
    assert!(delete_task_route(&data_dir, &json!({"taskId": first.id.as_str()})).is_err());
    assert!(delete_task_route(&data_dir, &json!({"taskId": "../escape"})).is_err());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn delete_running_mission_removes_state_and_cleans_sessions() {
    let base = std::env::temp_dir().join(format!("forge-mission-delete-test-{}", now_ms()));
    let root = base.join("project");
    let data_dir = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let forge = forge_for(&data_dir).unwrap();
    let project = forge.projects.open_project(&root).unwrap();
    let svc = mission::service::MissionService::new(&forge);
    let created = svc
        .create(
            project.id.to_string(),
            "审批交互".into(),
            "帮我做一个小的 Python 工具测试审批交互".into(),
            Some("standard".into()),
            Some(1),
            json!({}),
            json!({}),
            "user",
            None,
        )
        .unwrap();
    let running = svc
        .execute(&created.id, mission::decide::Command::Start, "user", None)
        .unwrap();
    assert_eq!(running.status, "running");

    let session_dir = data_dir
        .join("sessions")
        .join(format!("session-{}", created.id));
    std::fs::create_dir_all(&session_dir).unwrap();
    std::fs::write(session_dir.join("state.json"), "{}").unwrap();
    forge
        .storage
        .mission_trace_append(
            &created.id,
            "attempt-1",
            now_ms(),
            "status",
            None,
            "running",
        )
        .unwrap();

    let res = delete_mission_route(&data_dir, &json!({"id": created.id})).unwrap();
    let parsed: Value = serde_json::from_str(&res).unwrap();
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["deleted"], true);
    assert!(forge.storage.mission_get(&created.id).unwrap().is_none());
    assert!(svc.load_state(&created.id).is_err());
    assert!(forge
        .storage
        .mission_trace_list(&created.id, 0, 10)
        .unwrap()
        .is_empty());
    assert!(!session_dir.exists());

    assert!(delete_mission_route(&data_dir, &json!({"id": created.id})).is_err());
    let _ = std::fs::remove_dir_all(&base);
}
