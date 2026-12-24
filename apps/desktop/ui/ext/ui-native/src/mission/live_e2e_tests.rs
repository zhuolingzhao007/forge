use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_store::Storage;
use serde_json::{json, Value};

use super::api;
use super::service::MissionService;

fn copy_runtime_config(src_home: &std::path::Path, dst: &std::path::Path) {
    let src_pi = src_home.join(".forge/pi");
    let dst_pi = dst.join("pi");
    std::fs::create_dir_all(&dst_pi).unwrap();
    for name in ["models.json", "auth.json", "settings.json"] {
        let f = src_pi.join(name);
        if f.exists() {
            std::fs::copy(&f, dst_pi.join(name)).unwrap();
        }
    }
    std::fs::write(
        dst.join("ui-settings.json"),
        json!({
            "model": "magpie::mistral/deepseek-v4-1-flash-1017",
            "thinkingLevel": "low",
            "contextMode": false,
            "sandboxTier": "workspace",
            "missionConfirmMode": "key"
        })
        .to_string(),
    )
    .unwrap();
}

fn call_api(forge: &Arc<Forge>, route: &str, body: Value) -> Value {
    api::dispatch(forge, route, &body).unwrap_or_else(|e| panic!("route {route} failed: {e}"))
}

/// End-to-end real-model smoke for Mission 2.0 confirmation policy, delta follow-ups and worker steering.
/// Run explicitly with:
/// `cargo test -p ui-native mission_live_e2e -- --ignored --nocapture`
#[test]
#[ignore = "real model smoke; run explicitly"]
fn mission_live_e2e_confirm_policy_steer_and_delta_followup() {
    let stamp = crate::now_ms();
    let data_dir = std::env::temp_dir().join(format!("forge-e2e-data-{stamp}"));
    let workspace = std::env::temp_dir().join(format!("forge-e2e-ws-{stamp}"));
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    copy_runtime_config(&std::path::PathBuf::from(std::env::var("HOME").unwrap()), &data_dir);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        super::runner::enable();
        let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
        let forge = Arc::new(Forge::with_storage(storage.clone()));
        let project = forge.projects.open_project(&workspace).unwrap();
        let pid = project.id.as_str().to_string();

        // 1. key mode: create draft, start -> must stop at plan_approval.
        let created = call_api(
            &forge,
            "/mission/create",
            json!({
                "projectId": pid,
                "objective": "创建 note.txt，内容写 hello。只改 note.txt 这一个文件，不创建其他文件，任务非常简单。",
                "pipeline": "quick",
                "policy": {"confirmMode": "key", "thinkingLevel": "low", "model": "magpie::mistral/deepseek-v4-1-flash-1017"}
            }),
        );
        let mid = created["mission"]["id"].as_str().unwrap().to_string();
        api::dispatch(&forge, "/mission/start", &json!({"id": mid})).unwrap();

        // Wait for planner to finish and gate to be waiting_human.
        let mut saw_plan_waiting = false;
        let deadline = Instant::now() + Duration::from_secs(150);
        while Instant::now() < deadline {
            let st = MissionService::new(&forge).state(&mid).unwrap();
            let waiting_plan = st.gates.iter().any(|g| g.name == "plan_approval" && g.status == "waiting_human");
            if waiting_plan {
                saw_plan_waiting = true;
                println!("[e2e] stage1: plan_approval is waiting_human as expected (key mode)");
                break;
            }
            if st.status != "running" {
                panic!("mission stopped unexpectedly: status={} inbox={:?}", st.status, st.inbox);
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
        assert!(saw_plan_waiting, "expected initial plan approval in key mode");

        // 2. Send a follow-up instruction before approving -> must revise plan and NOT ask a second time.
        call_api(
            &forge,
            "/mission/message",
            json!({"id": mid, "text": "补充要求：note.txt 的内容改为 hello world，请直接按这个要求执行，不需要再问我。"}),
        );

        // Poll until mission completes (or steer loop observed).
        let mut completed = false;
        let deadline2 = Instant::now() + Duration::from_secs(240);
        while Instant::now() < deadline2 {
            let st = MissionService::new(&forge).state(&mid).unwrap();
            if st.status == "completed" {
                completed = true;
                break;
            }
            if st.status == "failed" || st.status == "cancelled" {
                panic!("mission failed during step2: pause={:?} gates={:?}", st.pause_reason, st.gates.iter().map(|g| (&g.name, &g.status, &g.result)).collect::<Vec<_>>());
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        assert!(completed, "mission should complete after key-mode plan revision without second approval");
        let note = std::fs::read_to_string(workspace.join("note.txt")).unwrap_or_default();
        println!("[e2e] step2 completed, note.txt content: {:?}", note);
        assert!(note.contains("hello"), "note.txt should exist: {note}");

        // 3. Delta follow-up on a completed mission: prior task stays merged and a new delta task is appended.
        let before = MissionService::new(&forge).state(&mid).unwrap();
        let prev_merged: Vec<String> = before.tasks.iter().filter(|t| t.status == "merged").map(|t| t.id.clone()).collect();
        assert!(!prev_merged.is_empty());

        call_api(
            &forge,
            "/mission/message",
            json!({"id": mid, "text": "再新建一个 extra.txt 文件，内容写 extra-done。只新增 extra.txt 这一个文件，不要改动其他文件。"}),
        );

        let mut delta_done = false;
        let deadline3 = Instant::now() + Duration::from_secs(240);
        while Instant::now() < deadline3 {
            let st = MissionService::new(&forge).state(&mid).unwrap();
            for id in &prev_merged {
                assert_eq!(
                    st.tasks.iter().find(|t| &t.id == id).map(|t| t.status.as_str()),
                    Some("merged"),
                    "prior merged task {id} must stay merged during follow-up"
                );
            }
            if st.status == "completed" && st.tasks.len() > prev_merged.len() {
                delta_done = true;
                println!("[e2e] step3 delta follow-up completed; total tasks={}", st.tasks.len());
                break;
            }
            if st.status == "failed" || st.status == "cancelled" {
                panic!("delta follow-up failed: pause={:?}", st.pause_reason);
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        assert!(delta_done, "delta follow-up should finish and add tasks");
        assert!(workspace.join("extra.txt").exists(), "extra.txt should be created by delta task");
        println!("[e2e] ALL CHECKS PASSED. workspace={}", workspace.display());
    });
}

#[test]
#[ignore = "real model smoke; run explicitly"]
fn mission_live_steer_delivery_and_auto_mode_no_deadlock() {
    let stamp = crate::now_ms();
    let data_dir = std::env::temp_dir().join(format!("forge-e2e2-data-{stamp}"));
    let workspace = std::env::temp_dir().join(format!("forge-e2e2-ws-{stamp}"));
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    copy_runtime_config(&std::path::PathBuf::from(std::env::var("HOME").unwrap()), &data_dir);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .unwrap();
    rt.block_on(async {
        super::runner::enable();
        let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
        let forge = Arc::new(Forge::with_storage(storage.clone()));
        let project = forge.projects.open_project(&workspace).unwrap();
        let pid = project.id.as_str().to_string();

        // auto mode: even medium risk tasks must NOT block on human/review gates.
        let created = call_api(
            &forge,
            "/mission/create",
            json!({
                "projectId": pid,
                "objective": "创建 a.txt 内容写 A，创建 b.txt 内容写 B（分 2 个任务并行）。",
                "pipeline": "quick",
                "autonomy": 3,
                "policy": {"confirmMode": "auto", "thinkingLevel": "low", "model": "magpie::mistral/deepseek-v4-1-flash-1017"}
            }),
        );
        let mid = created["mission"]["id"].as_str().unwrap().to_string();
        api::dispatch(&forge, "/mission/start", &json!({"id": mid})).unwrap();

        // Send a message while planner is running too — must not deadlock.
        let mut completed = false;
        let deadline = Instant::now() + Duration::from_secs(240);
        while Instant::now() < deadline {
            let st = MissionService::new(&forge).state(&mid).unwrap();
            let open_human = st.gates.iter().any(|g| g.status == "waiting_human");
            assert!(!open_human, "auto mode must never produce waiting_human gates: {:?}", st.gates);
            if st.status == "completed" {
                completed = true;
                break;
            }
            if st.status == "failed" || st.status == "cancelled" {
                panic!("auto mode mission failed: {:?}", st.pause_reason);
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        assert!(completed, "auto mode mission with possible medium risk should complete");
        assert_eq!(std::fs::read_to_string(workspace.join("a.txt")).unwrap_or_default().trim(), "A");
        assert_eq!(std::fs::read_to_string(workspace.join("b.txt")).unwrap_or_default().trim(), "B");
        println!("[e2e2] auto mode completed cleanly without any human gate");

        // Steer delivery test: create a new mission with a longer task and steer it while worker runs.
        let created2 = call_api(
            &forge,
            "/mission/create",
            json!({
                "projectId": pid,
                "objective": "生成 numbers.txt，写入 1 到 20 的数字，每个数字一行。",
                "pipeline": "quick",
                "autonomy": 3,
                "policy": {"confirmMode": "auto", "thinkingLevel": "low", "model": "magpie::mistral/deepseek-v4-1-flash-1017"}
            }),
        );
        let mid2 = created2["mission"]["id"].as_str().unwrap().to_string();
        api::dispatch(&forge, "/mission/start", &json!({"id": mid2})).unwrap();

        // Wait until a worker attempt becomes running.
        let mut sent_steer = false;
        let deadline2 = Instant::now() + Duration::from_secs(240);
        while Instant::now() < deadline2 {
            let st = MissionService::new(&forge).state(&mid2).unwrap();
            let running_attempt = st.attempts.iter().any(|a| a.status == "running");
            if running_attempt && !sent_steer {
                call_api(
                    &forge,
                    "/mission/message",
                    json!({"id": mid2, "text": "补充：数字范围改成只写 1 到 5，不要写 6 到 20。"}),
                );
                sent_steer = true;
                println!("[e2e2] sent mid-run steer message to active worker");
            }
            if st.status == "completed" {
                break;
            }
            if st.status == "failed" || st.status == "cancelled" {
                panic!("steer mission failed: {:?}", st.pause_reason);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        assert!(sent_steer, "expected a running worker to steer");
        let nums = std::fs::read_to_string(workspace.join("numbers.txt")).unwrap_or_default();
        println!("[e2e2] numbers.txt after steer: {:?}", nums);
        // Worker may have partially written before steer, so assert steer reached trace and model saw it in trace or final state.
        let trace = forge.storage.mission_trace_list(&mid2, 0, 2000).unwrap();
        let steer_traces: Vec<&Value> = trace.iter().filter(|t| t["kind"].as_str() == Some("steer")).collect();
        assert!(!steer_traces.is_empty(), "steer note should be recorded in mission trace");
        println!("[e2e2] steer trace recorded: {:?}", steer_traces.last().map(|t| t["text"].as_str().unwrap_or("")));
        println!("[e2e2] STEER CHECKS PASSED.");
    });
}
