//! Unified pre-merge / shift-left automated verification for Mission worker attempts.

use std::path::Path;
use std::sync::Arc;

use forge_application::Forge;
use forge_domain::VerificationLevel;
use forge_mission::events::{AttemptVerification, AttemptVerificationCheck, TaskCard};
use forge_mission::state::MissionState;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct PreMergeVerification {
    pub ran_checks: bool,
    pub passed: bool,
    pub summary: String,
    pub failure_reason: String,
    pub record: AttemptVerification,
}

/// `policy.autoVerify` defaults to true; `false` opts out of pre-merge engine checks.
pub fn auto_verify_enabled(state: &MissionState) -> bool {
    state
        .policy
        .get("autoVerify")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

pub fn clamp_level(level: u8) -> u8 {
    level.clamp(1, 5)
}

/// Returns the deterministic verification level when a `kind == "verify"` task explicitly opts
/// into engine-only verification (`est.deterministicVerify == true`, e.g. `verify:L1..L5`).
pub fn deterministic_verify_level(card: &TaskCard) -> Option<u8> {
    if card.kind != "verify" {
        return None;
    }
    if card
        .est
        .get("deterministicVerify")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Some(clamp_level(card.verify_level));
    }
    None
}

pub async fn verify_changes(
    forge: &Arc<Forge>,
    workspace: &Path,
    project_id: &str,
    card_level: u8,
    changed_files: &[String],
) -> Result<PreMergeVerification, String> {
    let project = forge.projects.project_for_workspace(project_id).map_err(|e| e.to_string())?;
    if workspace.canonicalize().map_err(|e| e.to_string())? != Path::new(&project.root) {
        return Err("verification workspace does not match project".into());
    }
    let graph = forge.workspace_graph(&project).map_err(|e| e.to_string())?;
    verify_with_graph(forge, workspace, project_id, card_level, changed_files, graph).await
}

pub(crate) async fn verify_with_graph(
    forge: &Arc<Forge>,
    workspace: &Path,
    project_id: &str,
    card_level: u8,
    changed_files: &[String],
    graph: Arc<dyn forge_codegraph::CodeGraphProvider>,
) -> Result<PreMergeVerification, String> {
    forge.projects.project_for_workspace(project_id).map_err(|e| e.to_string())?;
    let engine = forge.verification.as_ref().clone().with_codegraph(graph);
    let level_num = clamp_level(card_level);
    let label = format!("L{level_num}");
    let level = VerificationLevel::parse(&label)
        .ok_or_else(|| format!("invalid verification level {label}"))?;
    let plan = engine
        .plan(workspace, level, changed_files)
        .map_err(|e| format!("生成 {} 验证计划失败: {e}", level.as_str()))?;

    if plan.checks.is_empty() {
        let summary = format!(
            "{} 未匹配到可执行的验证命令（项目未配置对应命令），跳过引擎检查",
            plan.level.as_str()
        );
        return Ok(PreMergeVerification {
            ran_checks: false,
            passed: true,
            record: AttemptVerification {
                level: plan.level.as_str().to_string(),
                passed: true,
                skipped: true,
                outcome: "skipped".into(),
                duration_ms: 0,
                summary: summary.clone(),
                checks: vec![],
            },
            summary,
            failure_reason: String::new(),
        });
    }

    let result = engine
        .execute(workspace, &plan, Some(project_id), None)
        .await
        .map_err(|e| format!("{} 验证引擎执行出错: {e}", plan.level.as_str()))?;

    let passed = result.outcome.as_str() == "passed";
    let actual_level = result.executed_level.as_str().to_string();
    let total = result.checks.len();
    let check_records: Vec<AttemptVerificationCheck> = result
        .checks
        .iter()
        .map(|c| {
            let command = plan
                .checks
                .iter()
                .find(|p| p.id == c.check_id)
                .map(|p| format!("{} {}", p.program, p.args.join(" ")))
                .unwrap_or_else(|| c.check_id.clone());
            AttemptVerificationCheck {
                id: c.check_id.clone(),
                command: command.trim().chars().take(80).collect(),
                kind: c.kind.clone(),
                outcome: c.outcome.as_str().to_string(),
                exit_code: c.exit_code,
                duration_ms: c.duration_ms,
            }
        })
        .collect();

    if passed {
        let passed_count = result
            .checks
            .iter()
            .filter(|c| c.outcome.as_str() == "passed")
            .count();
        let summary = format!(
            "{} 合并前自动验证通过（{}/{} 项检查通过，耗时 {}ms{}）",
            actual_level,
            passed_count,
            total,
            result.duration_ms,
            if result.cached { "，命中缓存" } else { "" }
        );
        return Ok(PreMergeVerification {
            ran_checks: true,
            passed: true,
            summary: summary.clone(),
            failure_reason: String::new(),
            record: AttemptVerification {
                level: actual_level,
                passed: true,
                skipped: false,
                outcome: result.outcome.as_str().to_string(),
                duration_ms: result.duration_ms,
                summary,
                checks: check_records,
            },
        });
    }

    let failed_ids: Vec<String> = result
        .checks
        .iter()
        .filter(|c| c.outcome.as_str() != "passed")
        .map(|c| c.check_id.clone())
        .collect();

    let detail = if let Some(fb) = &result.feedback {
        fb.format_for_prompt()
    } else {
        let mut lines = Vec::new();
        for c in result
            .checks
            .iter()
            .filter(|c| c.outcome.as_str() != "passed")
            .take(3)
        {
            let tail = if !c.stderr_tail.trim().is_empty() {
                c.stderr_tail.trim()
            } else {
                c.stdout_tail.trim()
            };
            let tail: String = tail
                .chars()
                .rev()
                .take(500)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            lines.push(format!(
                "- check {} (exit {:?}, {}): {}",
                c.check_id,
                c.exit_code,
                c.outcome.as_str(),
                tail
            ));
        }
        if lines.is_empty() {
            format!(
                "outcome={} missing_checks={:?}",
                result.outcome.as_str(),
                result.missing_checks
            )
        } else {
            lines.join("\n")
        }
    };

    let summary = format!(
        "{} 合并前自动验证未通过（outcome={}，未通过检查：{}）",
        actual_level,
        result.outcome.as_str(),
        failed_ids.join(", ")
    );
    let reason: String = format!("verification failed {}: {}", actual_level, detail)
        .chars()
        .take(1600)
        .collect();
    Ok(PreMergeVerification {
        ran_checks: true,
        passed: false,
        summary: summary.clone(),
        failure_reason: reason,
        record: AttemptVerification {
            level: actual_level,
            passed: false,
            skipped: false,
            outcome: result.outcome.as_str().to_string(),
            duration_ms: result.duration_ms,
            summary,
            checks: check_records,
        },
    })
}

pub fn task_stopped_retrying(state: &MissionState, task_id: &str) -> bool {
    let task_failed = state
        .tasks
        .iter()
        .any(|t| t.id == task_id && t.status == "failed");
    let active_for_task = state.attempts.iter().any(|a| {
        a.task_id.as_deref() == Some(task_id) && matches!(a.status.as_str(), "queued" | "running")
    });
    task_failed && !active_for_task
}

pub fn prior_failure_prompt(
    state: &MissionState,
    task_id: &str,
    current_attempt_id: &str,
) -> String {
    let mut prior: Vec<String> = state
        .attempts
        .iter()
        .filter(|a| {
            a.id != current_attempt_id
                && a.task_id.as_deref() == Some(task_id)
                && matches!(a.status.as_str(), "aborted" | "rejected" | "failed")
                && a.reason
                    .as_deref()
                    .map(|r| !r.trim().is_empty())
                    .unwrap_or(false)
        })
        .map(|a| {
            let r = a.reason.as_deref().unwrap_or("");
            let excerpt: String = r.chars().take(1600).collect();
            format!("- [{}] {}", a.id, excerpt)
        })
        .collect();
    if prior.is_empty() {
        return String::new();
    }
    let skip = prior.len().saturating_sub(2);
    prior.drain(0..skip);
    format!(
        "\n\n[Previous attempts failed — read the diagnostics and fix the root cause, do NOT repeat the same code]\n{}",
        prior.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_mission::decide::Command;
    use forge_mission::service::MissionService;
    use forge_store::Storage;
    use serde_json::json;

    fn write_crate(dir: &Path, lib_rs: &str) {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"forge_mission_verify_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/lib.rs"), lib_rs).unwrap();
    }

    #[test]
    fn triage_retries_twice_then_stops_and_prompt_carries_diagnostics() {
        let forge = Arc::new(Forge::with_storage(Arc::new(Storage::open_in_memory().unwrap())));
        let svc = MissionService::new(&forge);
        let m = svc
            .create(
                "p1".into(),
                "".into(),
                "实现加法".into(),
                Some("quick".into()),
                Some(1),
                json!({"confirmMode": "auto", "autoVerify": true}),
                json!({}),
                "user",
                None,
            )
            .unwrap();
        assert!(auto_verify_enabled(&m));
        let card = serde_json::from_value(json!({
            "id": "T1", "objective": "实现 add", "writeScope": ["src/lib.rs"], "verifyLevel": 1, "risk": "low"
        }))
        .unwrap();
        svc.execute(&m.id, Command::AddTasks { plan_version: 1, tasks: vec![card] }, "test", None)
            .unwrap();
        let mut state = svc.execute(&m.id, Command::Start, "test", None).unwrap();

        for round in 1..=3 {
            let current = state
                .attempts
                .iter()
                .find(|a| a.status == "queued")
                .expect("queued attempt from triage retry")
                .id
                .clone();
            let prompt_block = prior_failure_prompt(&state, "T1", &current);
            if round == 1 {
                assert!(prompt_block.is_empty());
            } else {
                assert!(
                    prompt_block.contains("E0308")
                        || prompt_block.contains("Previous attempts failed")
                );
            }
            svc.execute(
                &m.id,
                Command::StartAttempt {
                    attempt_id: current.clone(),
                    run_id: None,
                    snap_start: None,
                },
                "test",
                None,
            )
            .unwrap();
            state = svc
                .execute(
                    &m.id,
                    Command::FailAttempt {
                        attempt_id: current.clone(),
                        reason: "verification failed L1: error[E0308] mismatched types in src/lib.rs"
                            .into(),
                        infra: false,
                    },
                    "test",
                    None,
                )
                .unwrap();
            assert!(prior_failure_prompt(&state, "T1", "next-attempt").contains("E0308"));
            if round < 3 {
                assert!(!task_stopped_retrying(&state, "T1"));
            } else {
                assert!(task_stopped_retrying(&state, "T1"));
            }
        }
        assert_eq!(clamp_level(0), 1);
        assert_eq!(clamp_level(9), 5);
    }

    #[test]
    fn real_engine_passes_valid_and_fails_broken_rust() {
        let base = std::env::temp_dir().join(format!(
            "forge-runner-verify-unit-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        let ws = base.join("ws");
        write_crate(&ws, "pub fn add(a: i32, b: i32) -> i32 { a + b }\n");
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let forge = Arc::new(Forge::with_storage(storage));
        let project = forge.projects.open_project(&ws).unwrap();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let pass = verify_changes(&forge, &ws, project.id.as_str(), 1, &["src/lib.rs".into()])
                .await
                .unwrap();
            assert!(pass.ran_checks && pass.passed, "expected pass: {pass:?}");

            write_crate(&ws, "pub fn add(a: i32, b: i32) -> i32 { a + \"bad\" }\n");
            let fail = verify_changes(&forge, &ws, project.id.as_str(), 1, &["src/lib.rs".into()])
                .await
                .unwrap();
            assert!(fail.ran_checks && !fail.passed, "expected failure: {fail:?}");
            assert!(fail.failure_reason.starts_with("verification failed"));
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn non_code_project_without_commands_skips_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "forge-runner-verify-empty-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("notes.txt"), "hello\n").unwrap();
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let forge = Arc::new(Forge::with_storage(storage));
        let project = forge.projects.open_project(&base).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let out = rt
            .block_on(verify_changes(
                &forge,
                &base,
                project.id.as_str(),
                2,
                &["notes.txt".into()],
            ))
            .unwrap();
        assert!(!out.ran_checks && out.passed);
        assert!(out.summary.contains("跳过"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
