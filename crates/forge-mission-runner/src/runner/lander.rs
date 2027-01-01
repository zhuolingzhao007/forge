//! Serialized Lander executor for org-managed merges: human approval gate before
//! submit, per-project exclusive critical section, CAS apply, optional branch
//! commit / push, and a blackboard audit entry per landed attempt.

use std::collections::HashMap;
use std::path::Path;
use std::process::Output;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use forge_application::Forge;
use forge_domain::OrgLandingPolicy;
use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_mission::state::MissionState;
use forge_store::{MissionMerge, WorkspaceMerge};
use forge_workspace::MergeWorkspace;
use serde_json::{json, Value};

static LAND_LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static LAST_MICROS: AtomicU64 = AtomicU64::new(0);

const APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);
const REJECT_WORDS: [&str; 5] = ["reject", "rejected", "deny", "denied", "fail"];

fn now_micros() -> u64 {
    let wall = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64;
    let mut prev = LAST_MICROS.load(Ordering::Relaxed);
    loop {
        let next = wall.max(prev + 1);
        match LAST_MICROS.compare_exchange_weak(prev, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(cur) => prev = cur,
        }
    }
}

fn lock_for_project(root_key: &str) -> Arc<Mutex<()>> {
    let mut map = LAND_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(root_key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn git(root: &Path, args: &[&str]) -> Result<Output, String> {
    std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("git {args:?} spawn failed: {e}"))
}

fn git_stdout(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = git(root, args)?;
    if !out.status.success() {
        return Err(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn current_branch(root: &Path) -> Result<String, String> {
    git_stdout(root, &["symbolic-ref", "--short", "HEAD"])
}

fn fail_attempt(
    service: &MissionService,
    mission_id: &str,
    attempt_id: &str,
    reason: String,
) -> Result<MissionState, String> {
    service.execute(
        mission_id,
        Command::FailAttempt {
            attempt_id: attempt_id.to_string(),
            reason,
            infra: false,
        },
        "runner",
        None,
    )
}

fn is_reject_answer(answer: &Value) -> bool {
    let raw = answer
        .as_str()
        .or_else(|| answer.get("decision").and_then(Value::as_str))
        .or_else(|| answer.get("action").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .to_lowercase();
    REJECT_WORDS.contains(&raw.as_str())
}

/// Opens a non-blocking `lander_approval` inbox item and waits for its answer while
/// the attempt is still `running` (nothing submitted or written to main yet).
fn await_human_gate(
    service: &MissionService,
    mission_id: &str,
    attempt_id: &str,
    task_id: &str,
) -> Result<Option<MissionState>, String> {
    let opened = service.execute(
        mission_id,
        Command::OpenInbox {
            kind: "lander_approval".to_string(),
            blocking: false,
            payload: json!({
                "taskId": task_id,
                "attemptId": attempt_id,
                "purpose": "lander_merge",
            }),
        },
        "lander",
        Some(&format!("lander-gate-{attempt_id}")),
    )?;
    let item_id = opened
        .inbox
        .iter()
        .rev()
        .find(|i| i.kind == "lander_approval" && i.payload.get("attemptId") == Some(&json!(attempt_id)))
        .map(|i| i.id.clone());
    let Some(item_id) = item_id else {
        return Ok(Some(fail_attempt(
            service,
            mission_id,
            attempt_id,
            "Lander approval inbox item missing".into(),
        )?));
    };

    let start = Instant::now();
    loop {
        let st = service.state(mission_id)?;
        let item = st.inbox.iter().find(|i| i.id == item_id);
        if let Some(item) = item.filter(|i| i.status == "answered") {
            if is_reject_answer(item.answer.as_ref().unwrap_or(&Value::Null)) {
                let failed = fail_attempt(
                    service,
                    mission_id,
                    attempt_id,
                    "Lander merge rejected by reviewer".into(),
                )?;
                return Ok(Some(failed));
            }
            return Ok(None);
        }
        let attempt_active = st
            .attempts
            .iter()
            .any(|a| a.id == attempt_id && a.status == "running");
        if !attempt_active {
            return Ok(Some(st));
        }
        if start.elapsed() >= APPROVAL_TIMEOUT {
            let failed = fail_attempt(
                service,
                mission_id,
                attempt_id,
                "Lander merge approval timed out".into(),
            )?;
            return Ok(Some(failed));
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn commit_landed(
    root: &Path,
    paths: &[String],
    task_id: &str,
) -> Result<(), String> {
    if paths.is_empty() {
        return Err("commitBranch landing has no files to commit".into());
    }
    let mut add_args: Vec<&str> = vec!["add", "--"];
    add_args.extend(paths.iter().map(String::as_str));
    git_stdout(root, &add_args)?;
    let msg = format!("Lander: land task {task_id}");
    let mut commit_args: Vec<&str> = vec![
        "-c",
        "user.name=Forge Lander",
        "-c",
        "user.email=lander@forge.local",
        "commit",
        "--no-verify",
        "-m",
        &msg,
        "--",
    ];
    commit_args.extend(paths.iter().map(String::as_str));
    git_stdout(root, &commit_args)?;
    Ok(())
}

/// CAS apply with Lander commit/push inside the accept step so the commit and push
/// are durable on the target branch before `TaskMerged` becomes observable.
fn finish_lander_merge(
    forge: &Forge,
    service: &MissionService,
    merge: &MissionMerge,
    task_id: &str,
    mode: &str,
    target_branch: &str,
    allow_push: bool,
    attempt_id: &str,
    started_micros: u64,
) -> Result<MissionState, String> {
    let apply = || -> Result<MissionState, String> {
        let check = || service.check_merge(&service.state(&merge.mission_id)?, merge);
        check()?;
        let project = forge
            .projects
            .project_for_workspace(&merge.project_id)
            .map_err(|e| e.to_string())?;
        let mut installed = Vec::new();
        let paths: Vec<String> = merge
            .workspace
            .files
            .iter()
            .map(|f| f.path.clone())
            .collect();
        let root = merge.workspace.root.clone();
        let result = MergeWorkspace::new(&forge.data_dir, forge.storage.clone())
            .apply_with_progress(
                merge,
                check,
                || {
                    if mode == "commitBranch" {
                        commit_landed(&root, &paths, task_id)?;
                    }
                    if allow_push {
                        git_stdout(&root, &["push", "origin", target_branch])?;
                    }
                    let finished = now_micros().max(started_micros);
                    service.execute(
                        &merge.mission_id,
                        Command::PostBlackboard {
                            kind: "fact".into(),
                            key: format!("lander/landed/{attempt_id}"),
                            value: json!({
                                "taskId": task_id,
                                "attemptId": attempt_id,
                                "mode": mode,
                                "branch": target_branch,
                                "startedAtMicros": started_micros,
                                "finishedAtMicros": finished,
                                "pushed": allow_push,
                            }),
                            author: "lander".into(),
                            evidence: Vec::new(),
                            expected_version: None,
                        },
                        "lander",
                        Some(&format!("lander-audit-{attempt_id}")),
                    )?;
                    service.accept_merge(merge)
                },
                |path| installed.push(path.to_owned()),
            )
            .map_err(|e| e.to_string());
        if !installed.is_empty() {
            if let Ok(graph) = forge.workspace_graph(&project) {
                graph.invalidate(&installed);
            }
        }
        result
    };
    match apply() {
        Ok(state) => Ok(state),
        Err(error) => {
            let state = service.state(&merge.mission_id)?;
            if state
                .attempts
                .iter()
                .any(|a| a.id == merge.attempt_id && a.pending_merge())
            {
                let _ = service.execute(
                    &merge.mission_id,
                    Command::Pause {
                        reason: Some(format!("Lander 合并中断，请检查工作区后继续：{error}")),
                    },
                    "lander",
                    None,
                );
            }
            Err(error)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn land_org_merge(
    forge: &Forge,
    service: &MissionService,
    mission_id: &str,
    attempt_id: &str,
    policy_org: Value,
    submit: Command,
    prepared: WorkspaceMerge,
    gc_guard: std::fs::File,
) -> Result<MissionState, String> {
    let root = prepared.root.clone();
    let root_key = root
        .canonicalize()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| root.to_string_lossy().into_owned());
    let landing: OrgLandingPolicy = policy_org
        .get("landing")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let mode = landing.mode.as_str();
    let explicit_branch = landing
        .target_branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let target_branch = match explicit_branch {
        Some(b) => b.to_string(),
        None => current_branch(&root).unwrap_or_default(),
    };

    let st0 = service.state(mission_id)?;
    let task_id = st0
        .attempts
        .iter()
        .find(|a| a.id == attempt_id)
        .and_then(|a| a.task_id.clone())
        .unwrap_or_default();

    // Branch precheck before human gate and before submit_merge: fail without touching main.
    if mode == "commitBranch" || explicit_branch.is_some() {
        let cur = current_branch(&root);
        let mismatch = match &cur {
            Ok(c) => c != &target_branch,
            Err(_) => true,
        };
        if mismatch || !git_stdout(&root, &["rev-parse", "--verify", "HEAD"]).is_ok() {
            drop(gc_guard);
            return fail_attempt(
                service,
                mission_id,
                attempt_id,
                format!(
                    "Lander target branch mismatch or invalid branch: expected {target_branch}, current {:?}",
                    cur.unwrap_or_else(|e| e)
                ),
            );
        }
    }

    if landing.approval == "human" {
        if let Some(done) = await_human_gate(service, mission_id, attempt_id, &task_id)? {
            drop(gc_guard);
            return Ok(done);
        }
    }

    let lock = lock_for_project(&root_key);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    if mode == "commitBranch" && current_branch(&root).ok().as_deref() != Some(target_branch.as_str()) {
        drop(gc_guard);
        return fail_attempt(
            service,
            mission_id,
            attempt_id,
            format!("Lander target branch changed before landing: expected {target_branch}"),
        );
    }

    let started = now_micros();
    let merge = service.submit_merge(submit, prepared)?;
    drop(gc_guard);
    finish_lander_merge(
        forge,
        service,
        &merge,
        &task_id,
        mode,
        &target_branch,
        landing.allow_push,
        attempt_id,
        started,
    )
}
