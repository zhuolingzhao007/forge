//! Real-model smoke tests for Mission pre-merge verification, redteam gates and retry.
//!
//! Ignored by default. Run ONE scenario at a time explicitly:
//! `cargo test --lib <test_name> -- --ignored --nocapture`
//! Runs in isolated temp data_dir + temp Cargo git-free workspace; copies models.json/auth.json
//! (never prints them) and never touches the user's real ~/.forge DB or active projects.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_domain::VerificationLevel;
use serde_json::{json, Value};

use super::service::MissionService;
use super::state::MissionState;

const DEFAULT_SMOKE_MODEL: &str = "magpie::workbuddy-ai/deepseek-v4.1-flash";

fn smoke_model() -> String {
    std::env::var("FORGE_SMOKE_MODEL").unwrap_or_else(|_| DEFAULT_SMOKE_MODEL.into())
}

fn setup_env(name: &str, model: &str) -> (PathBuf, PathBuf, Arc<Forge>) {
    let home = std::env::var("HOME").unwrap();
    let stamp = crate::now_ms();
    let base = std::env::temp_dir().join(format!("forge-real-smoke-{name}-{stamp}"));
    let data_dir = base.join("data");
    std::fs::create_dir_all(data_dir.join("pi")).unwrap();
    for f in ["models.json", "auth.json", "settings.json"] {
        let src = Path::new(&home).join(".forge/pi").join(f);
        if src.exists() {
            std::fs::copy(&src, data_dir.join("pi").join(f)).unwrap();
        }
    }
    std::fs::write(
        data_dir.join("ui-settings.json"),
        json!({
            "model": model,
            "thinkingLevel": "low",
            "contextMode": false,
            "sandboxTier": "workspace",
            "missionConfirmMode": "key",
            "onboardingDone": true
        })
        .to_string(),
    )
    .unwrap();
    let ws = base.join("ws");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::create_dir_all(ws.join("tests")).unwrap();
    let forge = Arc::new(Forge::open(&data_dir).unwrap());
    (data_dir, ws, forge)
}

fn create_mission(forge: &Arc<Forge>, project_id: &str, objective: &str, pipeline: &str, autonomy: u8, policy: Value) -> String {
    api_call(
        forge,
        "/mission/create",
        &json!({
            "projectId": project_id,
            "objective": objective,
            "pipeline": pipeline,
            "autonomy": autonomy,
            "policy": policy
        }),
    )["mission"]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn api_call(forge: &Arc<Forge>, route: &str, body: &Value) -> Value {
    super::api::dispatch(forge, route, body).unwrap_or_else(|e| panic!("route {route} failed: {e}"))
}

/// Drives a mission with human gate auto-approval (for `key`/`strict` manual gate policies),
/// and optional auto-resolution of `redteam` uncertain human cards (when `approve_uncertain_redteam`).
struct RunStats {
    human_approvals: usize,
    redteam_uncertain_auto_pass: usize,
    redteam_passed: bool,
    redteam_failed: bool,
}

fn drive_to_completion(
    forge: &Arc<Forge>,
    mid: &str,
    timeout: Duration,
    auto_approve_plan: bool,
    auto_answer_redteam_uncertain: bool,
) -> (MissionState, RunStats) {
    let svc = MissionService::new(forge);
    if let Ok(cur) = svc.state(mid) {
        if cur.status == "running" {
            super::runner::schedule(forge, &cur);
        }
    }
    let start = Instant::now();
    let mut stats = RunStats {
        human_approvals: 0,
        redteam_uncertain_auto_pass: 0,
        redteam_passed: false,
        redteam_failed: false,
    };
    let mut seen_inbox = std::collections::HashSet::new();
    let mut review_wait_since: Option<(String, Instant)> = None;

    while start.elapsed() < timeout {
        let st = svc.state(mid).unwrap();
        if let Some(g) = st.gates.iter().find(|g| g.name == "redteam") {
            if g.status == "passed" {
                stats.redteam_passed = true;
            } else if g.status == "failed" {
                stats.redteam_failed = true;
            }
        }
        if st.status == "completed" || st.status == "failed" || st.status == "cancelled" {
            return (st, stats);
        }
        if st.status == "paused" {
            // Redteam breaches intentionally pause for human action — stop driving and report state.
            return (st, stats);
        }

        // Stuck detection: same review gate in waiting_review for >120s without state change.
        let waiting_review: Vec<&str> = st
            .gates
            .iter()
            .filter(|g| g.status == "waiting_review")
            .map(|g| g.id.as_str())
            .collect();
        if waiting_review.is_empty() {
            review_wait_since = None;
        } else {
            let sig = waiting_review.join(",");
            match &review_wait_since {
                Some((prev, t0)) if prev == &sig => {
                    if t0.elapsed() > Duration::from_secs(120) {
                        panic!("mission stuck in waiting_review for >120s on {sig}: trace={}", trace_tail(forge, mid));
                    }
                }
                _ => review_wait_since = Some((sig, Instant::now())),
            }
        }

        // Answer open human gate Inbox items for the gates policy says we auto-handle.
        for item in st.inbox.iter().filter(|i| i.status == "open") {
            if seen_inbox.contains(&item.id) {
                continue;
            }
            let Some(gate_id) = item.payload.get("gateId").and_then(Value::as_str) else { continue };
            let Some(g) = st.gates.iter().find(|g| g.id == gate_id && g.status == "waiting_human") else { continue };
            let is_plan = g.name == "plan_approval" && auto_approve_plan;
            let is_rt_uncertain = g.name == "redteam" && auto_answer_redteam_uncertain;
            if is_plan || is_rt_uncertain {
                api_call(
                    forge,
                    "/mission/inbox/answer",
                    &json!({"id": mid, "inboxId": item.id, "decision": "pass"}),
                );
                seen_inbox.insert(item.id.clone());
                if is_plan {
                    stats.human_approvals += 1;
                    eprintln!("[real-smoke] auto-clicked plan_approval Inbox pass for mission {mid}");
                } else {
                    stats.redteam_uncertain_auto_pass += 1;
                    eprintln!("[real-smoke] auto-clicked redteam uncertain Inbox pass for mission {mid}");
                }
            }
        }

        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("mission {mid} timed out after {}s: trace={}", timeout.as_secs(), trace_tail(forge, mid));
}

fn trace_tail(forge: &Arc<Forge>, mid: &str) -> String {
    let rows = forge.storage.mission_trace_list(mid, 0, 2000).unwrap_or_default();
    let s: String = rows
        .iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join(" | ");
    s.chars().rev().take(2000).collect::<String>().chars().rev().collect()
}

async fn independent_cargo_test_passes(forge: &Forge, ws: &Path) -> (bool, String) {
    let level = VerificationLevel::parse("L2").unwrap();
    let plan = forge.verification.plan(ws, level, &[]).unwrap();
    let res = forge.verification.execute(ws, &plan, None, None).await.unwrap();
    (res.outcome.as_str() == "passed", format!("outcome={} durationMs={}", res.outcome.as_str(), res.duration_ms))
}

fn assert_merged_attempts_verified(st: &MissionState) -> usize {
    let mut verified_merges = 0usize;
    for t in st.tasks.iter().filter(|t| t.status == "merged") {
        let last_att = st
            .attempts
            .iter()
            .rev()
            .find(|a| a.task_id.as_deref() == Some(t.id.as_str()));
        if let Some(att) = last_att {
            if let Some(v) = &att.verification {
                assert!(v.passed, "merged task {} last attempt verification failed: {:?}", t.id, v);
                if !v.skipped {
                    verified_merges += 1;
                }
            }
        }
    }
    verified_merges
}

#[test]
#[ignore = "real model smoke; run explicitly one at a time"]
fn real_smoke_key_pipeline_and_ui_verification_records() {
    super::runner::enable();
    let model = smoke_model();
    let (_data, ws, forge) = setup_env("key", &model);
    std::fs::write(
        ws.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { 0 }\npub fn sub(a: i32, b: i32) -> i32 { 0 }\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("tests/contract.rs"),
        "#[test]\nfn add_works() { assert_eq!(calc_smoke::add(2,3),5); assert_eq!(calc_smoke::add(-4,9),5); }\n#[test]\nfn sub_works() { assert_eq!(calc_smoke::sub(10,4),6); assert_eq!(calc_smoke::sub(0,5),-5); }\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"calc_smoke\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();

    let project = forge.projects.open_project(&ws).unwrap();
    let mut policy = json!({"confirmMode": "key", "maxAgents": 2, "thinkingLevel": "low"});
    policy["model"] = json!(model);
    let mid = create_mission(
        &forge,
        project.id.as_str(),
        "在 src/lib.rs 中把 add(a, b) 与 sub(a, b) 实现为真正的加法和减法（不要修改 tests/ 下的测试文件，让现有测试通过）。",
        "standard",
        1,
        policy,
    );
    api_call(&forge, "/mission/start", &json!({"id": mid}));

    let t0 = Instant::now();
    let (st, stats) = drive_to_completion(&forge, &mid, Duration::from_secs(240), true, true);
    let verified_merges = assert_merged_attempts_verified(&st);
    assert_eq!(st.status, "completed", "key mission should complete: pause={:?} trace={}", st.pause_reason, trace_tail(&forge, &mid));
    assert!(verified_merges >= 1, "expected at least one merged task verified by engine: {:?}", st.tasks.iter().map(|t| &t.status).collect::<Vec<_>>());

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (ok, info) = rt.block_on(independent_cargo_test_passes(&forge, &ws));
    assert!(ok, "final workspace cargo test must pass independently: {info}");

    let report = json!({
        "scenario": "key_verify",
        "model": model,
        "status": st.status,
        "elapsedSecs": t0.elapsed().as_secs_f64(),
        "attempts": st.attempts.iter().map(|a| json!({
            "id": a.id, "status": a.status,
            "verification": a.verification.as_ref().map(|v| json!({"level": v.level, "passed": v.passed, "skipped": v.skipped, "checks": v.checks.iter().map(|c| c.command.clone()).collect::<Vec<_>>(), "durationMs": v.duration_ms}))
        })).collect::<Vec<_>>(),
        "humanApprovalsClicked": stats.human_approvals,
        "independentCargoTest": info
    });
    eprintln!("SMOKE_REPORT {}", serde_json::to_string_pretty(&report).unwrap());
    // Keep temp dirs on disk only on panic (handled by harness), clean after printing success:
    let _ = std::fs::remove_dir_all(ws.parent().unwrap());
}

#[test]
#[ignore = "real model smoke; run explicitly one at a time"]
fn real_smoke_auto_redteam_end_to_end() {
    super::runner::enable();
    let model = smoke_model();
    let (_data, ws, forge) = setup_env("autort", &model);
    std::fs::write(
        ws.join("src/lib.rs"),
        "pub fn slugify(s: &str) -> String { String::new() }\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("tests/slug.rs"),
        "#[test]\nfn basic_slug() { assert_eq!(slug_smoke::slugify(\"Hello, World!\"), \"hello-world\"); }\n#[test]\nfn trim_and_sep() { assert_eq!(slug_smoke::slugify(\"  Foo__Bar  \"), \"foo-bar\"); assert_eq!(slug_smoke::slugify(\"---\"), \"\"); }\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"slug_smoke\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();

    let project = forge.projects.open_project(&ws).unwrap();
    let mut policy = json!({"confirmMode": "auto", "maxAgents": 2, "thinkingLevel": "low"});
    policy["model"] = json!(model);
    let mid = create_mission(
        &forge,
        project.id.as_str(),
        "在 src/lib.rs 实现 slugify(s: &str) -> String：转小写，连续的非字母数字字符折叠为单个 '-' 并去掉首尾 '-'（通过 tests/slug.rs 的测试，不要改 tests/）。",
        "standard",
        3,
        policy,
    );
    api_call(&forge, "/mission/start", &json!({"id": mid}));

    let t0 = Instant::now();
    // auto mode passes plan/acceptance by itself; only answer redteam uncertain cards if they arise.
    // Real redteam may find genuine bugs -> product pauses with Findings; simulate user forwarding findings
    // back as fix instructions (bounded to 3 remediation rounds) and verify the repair loop converges.
    let overall_start = Instant::now();
    let mut breach_remediations = 0usize;
    let mut seen_findings = std::collections::HashSet::new();
    let (st, stats) = loop {
        let elapsed = overall_start.elapsed();
        if elapsed >= Duration::from_secs(420) {
            panic!("auto redteam smoke exceeded 420s total budget");
        }
        let (cur, run_stats) = drive_to_completion(
            &forge,
            &mid,
            Duration::from_secs(240),
            false,
            true,
        );
        if cur.status != "paused" {
            break (cur, run_stats);
        }
        // Paused on redteam breach -> simulate user sending fix instructions containing findings.
        let new_findings: Vec<String> = cur
            .findings
            .iter()
            .filter_map(|f| {
                if seen_findings.contains(&f.id) {
                    return None;
                }
                seen_findings.insert(f.id.clone());
                Some(match &f.evidence {
                    Some(ev) if !ev.trim().is_empty() => format!("- {}（证据：{}）", f.message, ev),
                    _ => format!("- {}", f.message),
                })
            })
            .collect();
        if new_findings.is_empty() || breach_remediations >= 3 {
            panic!(
                "mission paused and cannot auto-remediate further (round {}): pause={:?} findings={} trace={}",
                breach_remediations,
                cur.pause_reason,
                new_findings.len(),
                trace_tail(&forge, &mid)
            );
        }
        breach_remediations += 1;
        let instruction = format!(
            "红队评审发现了以下问题，请只做最小必要修复让代码行为正确（并通过项目现有测试）：\n{}",
            new_findings.join("\n")
        );
        eprintln!("[real-smoke] round {breach_remediations}: forwarding redteam findings to repair task: {}", new_findings.join(" || "));
        api_call(&forge, "/mission/message", &json!({"id": mid, "text": instruction}));
    };
    assert_eq!(st.status, "completed", "auto redteam mission should converge to completed after at most 3 redteam remediations: status={} pause={:?} findings={:?} trace={}", st.status, st.pause_reason, st.findings.len(), trace_tail(&forge, &mid));
    let redteam_ok = st.gates.iter().any(|g| g.name == "redteam" && g.status == "passed") || !st.gates.iter().any(|g| g.name == "redteam" && g.status == "waiting_review");
    assert!(stats.human_approvals == 0, "auto mode must not have required manual plan approval");
    let verified_merges = assert_merged_attempts_verified(&st);
    assert!(verified_merges >= 1, "auto redteam merged tasks must have passed engine checks");

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (ok, info) = rt.block_on(independent_cargo_test_passes(&forge, &ws));
    assert!(ok, "final workspace cargo test must pass independently: {info}");

    let report = json!({
        "scenario": "auto_redteam",
        "model": model,
        "status": st.status,
        "elapsedSecs": t0.elapsed().as_secs_f64(),
        "redteamPassed": stats.redteam_passed,
        "redteamGateSatisfied": redteam_ok,
        "redteamBreachRemediations": breach_remediations,
        "redteamUncertainHumanPasses": stats.redteam_uncertain_auto_pass,
        "humanPlanApprovals": stats.human_approvals,
        "attempts": st.attempts.iter().map(|a| json!({
            "id": a.id, "status": a.status,
            "verification": a.verification.as_ref().map(|v| json!({"level": v.level, "passed": v.passed, "durationMs": v.duration_ms}))
        })).collect::<Vec<_>>(),
        "independentCargoTest": info
    });
    eprintln!("SMOKE_REPORT {}", serde_json::to_string_pretty(&report).unwrap());
    let _ = std::fs::remove_dir_all(ws.parent().unwrap());
}

#[test]
#[ignore = "real model smoke; run explicitly one at a time"]
fn real_smoke_verification_retry_on_subtle_contract() {
    super::runner::enable();
    let model = smoke_model();
    let (_data, ws, forge) = setup_env("retry", &model);
    std::fs::create_dir_all(ws.join(".agent")).unwrap();
    // Path rule guarantees VerificationEngine runs L2 (cargo test) before merge even if planner picked L1.
    std::fs::write(
        ws.join(".agent/project.toml"),
        "[[verification.rules]]\nname = \"src-min-l2\"\npaths = [\"src/**\"]\nminimum_level = 2\n",
    )
    .unwrap();
    std::fs::write(ws.join("src/lib.rs"), "pub fn clamp_u32(v: u32, lo: u32, hi: u32) -> u32 { 0 }\n").unwrap();
    // Subtle convention: when lo > hi, returns lo (documented in test file comments & assertions).
    std::fs::write(
        ws.join("tests/clamp_spec.rs"),
        "// Convention: normal case clamps v into [lo, hi]; INVERTED range (lo > hi) returns lo unchanged (do not swap lo/hi).\n#[test]\nfn normal_range() { assert_eq!(clamp_smoke::clamp_u32(15, 0, 10), 10); assert_eq!(clamp_smoke::clamp_u32(-1i32 as u32, 0, 10), 10); assert_eq!(clamp_smoke::clamp_u32(5, 0, 10), 5); }\n#[test]\nfn inverted_range_returns_lo() { assert_eq!(clamp_smoke::clamp_u32(5, 10, 3), 10); assert_eq!(clamp_smoke::clamp_u32(0, 100, 20), 100); }\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"clamp_smoke\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();

    let project = forge.projects.open_project(&ws).unwrap();
    let mut policy = json!({"confirmMode": "key", "maxAgents": 1, "thinkingLevel": "low"});
    policy["model"] = json!(model);
    let mid = create_mission(
        &forge,
        project.id.as_str(),
        "在 src/lib.rs 实现 pub fn clamp_u32(v: u32, lo: u32, hi: u32) -> u32，精确满足 tests/clamp_spec.rs 里的全部测试断言（请先阅读测试文件中的注释和断言再写代码；绝对不要修改 tests/ 目录）。",
        "standard",
        1,
        policy,
    );
    api_call(&forge, "/mission/start", &json!({"id": mid}));

    let t0 = Instant::now();
    let (st, _stats) = drive_to_completion(&forge, &mid, Duration::from_secs(300), true, true);
    assert_eq!(st.status, "completed", "retry smoke mission should complete: pause={:?} trace={}", st.pause_reason, trace_tail(&forge, &mid));
    let verified_merges = assert_merged_attempts_verified(&st);
    assert!(verified_merges >= 1);

    let failed_verifications: Vec<_> = st
        .attempts
        .iter()
        .filter(|a| a.verification.as_ref().map(|v| !v.passed && !v.skipped).unwrap_or(false))
        .map(|a| a.id.clone())
        .collect();

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (ok, info) = rt.block_on(independent_cargo_test_passes(&forge, &ws));
    assert!(ok, "final workspace cargo test must pass independently: {info}");

    let report = json!({
        "scenario": "verify_retry",
        "model": model,
        "status": st.status,
        "elapsedSecs": t0.elapsed().as_secs_f64(),
        "totalAttempts": st.attempts.len(),
        "failedVerificationAttempts": failed_verifications,
        "didRetryAfterVerificationFailure": !failed_verifications.is_empty(),
        "attempts": st.attempts.iter().map(|a| json!({
            "id": a.id, "status": a.status,
            "verification": a.verification.as_ref().map(|v| json!({"level": v.level, "passed": v.passed, "durationMs": v.duration_ms}))
        })).collect::<Vec<_>>(),
        "independentCargoTest": info
    });
    eprintln!("SMOKE_REPORT {}", serde_json::to_string_pretty(&report).unwrap());
    let _ = std::fs::remove_dir_all(ws.parent().unwrap());
}
