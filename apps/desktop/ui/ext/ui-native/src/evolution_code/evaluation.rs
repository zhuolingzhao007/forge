//! Background evaluation orchestration for Forge code proposals.
use super::{code_build_lock, tail};
use crate::evolution_eval::{decision_label, run_harness_pair, start_job};
use forge_application::evolution::{
    DesktopContractSubject, find_forge_repo_root, parse_code_patch, sandbox_code_build_spec,
};
use forge_application::lab::desktop_test_path;
use forge_application::{Forge, LabService};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) async fn baseline_test_host(
    lab: &LabService,
    candidate: &forge_domain::LabCandidate,
    log: &Arc<dyn Fn(&str) + Send + Sync>,
) -> Result<PathBuf, String> {
    // Both sides must come from the same snapshot, including during later replays.
    let slot = lab.data_dir().join("evolution-code-build/baseline-slot");
    for previous in lab.list_candidates(50).map_err(|e| e.to_string())? {
        if previous.base_snapshot_id == candidate.base_snapshot_id
            && Path::new(&previous.slot_path) == slot
        {
            if let Ok(path) = desktop_test_path(&previous) {
                log("复用同一基线快照的桌面验证程序，文件校验通过");
                return Ok(path);
            }
        }
    }
    let baseline = lab
        .create_candidate(
            candidate.project_id.as_deref(),
            &candidate.base_snapshot_id,
            Some(&slot),
        )
        .map_err(|e| format!("创建基线候选失败: {e}"))?;
    lab.materialize_candidate(baseline.id.as_str())
        .map_err(|e| format!("物化基线工作区失败: {e}"))?;
    log("在 Seatbelt 沙箱中离线编译基线桌面验证程序…");
    let built = lab
        .build_candidate(baseline.id.as_str(), sandbox_code_build_spec())
        .await
        .map_err(|e| format!("基线沙箱构建异常: {e}"))?;
    if built.status != "built" {
        let stderr = built.manifest["build"]["stderr_tail"]
            .as_str()
            .unwrap_or_default();
        return Err(format!("基线沙箱编译失败：{}", tail(stderr, 1200)));
    }
    desktop_test_path(&built).map_err(|e| e.to_string())
}

pub(crate) fn start_build_eval_job(
    data_dir: PathBuf,
    proposal_id: String,
    repo_root_override: Option<String>,
    reps: Option<usize>,
    package_bundle: bool,
) -> Result<Value, String> {
    {
        let probe = Forge::open(&data_dir).map_err(|e| e.to_string())?;
        let evo = probe.evolution();
        let proposal = evo.get_proposal(&proposal_id).map_err(|e| e.to_string())?;
        parse_code_patch(&proposal.proposed_change).map_err(|e| e.to_string())?;
    }

    let job_label = proposal_id.clone();
    let job_id = start_job("code_build_eval", &job_label, move |log| async move {
        let _guard = code_build_lock().lock().await;
        let forge = Arc::new(Forge::open(&data_dir).map_err(|e| format!("打开 Forge 失败: {e}"))?);
        let evo = forge.evolution();
        let proposal = evo.get_proposal(&proposal_id).map_err(|e| e.to_string())?;
        let spec = parse_code_patch(&proposal.proposed_change).map_err(|e| e.to_string())?;
        let repo_root = find_forge_repo_root(
            &data_dir,
            repo_root_override.as_deref().or(spec.forge_repo.as_deref()),
        )?;
        log(
            "步骤 1/5：在隔离 VirtualWorkspace 层应用源码补丁并物化到独立 slot（不触碰用户工作区）…",
        );
        let (candidate, diffs, _root) = evo
            .prepare_code_candidate(
                &proposal_id,
                Some(&repo_root.to_string_lossy()),
                "candidate",
            )
            .map_err(|e| format!("隔离层应用补丁失败: {e}"))?;
        log(&format!(
            "候选层已物化到 {}（{} 个文件变更）",
            candidate.slot_path,
            diffs.len()
        ));

        let lab = forge.lab();
        let baseline_bin = baseline_test_host(&lab, &candidate, &log).await?;
        log("步骤 2/5：在 Seatbelt 沙箱内离线编译候选桌面验证程序…");
        let build_fut = lab.build_candidate(candidate.id.as_str(), sandbox_code_build_spec());
        // Heartbeat while long cargo build runs so UI shows progress is alive.
        let started = std::time::Instant::now();
        tokio::pin!(build_fut);
        let built = loop {
            tokio::select! {
                res = &mut build_fut => break res.map_err(|e| format!("候选沙箱构建失败: {e}"))?,
                _ = tokio::time::sleep(std::time::Duration::from_secs(15)) => {
                    log(&format!("候选沙箱编译进行中… 已耗时 {}s", started.elapsed().as_secs()));
                }
            }
        };
        let build_manifest = built.manifest["build"].clone();
        evo.record_code_build_result(&proposal_id, candidate.id.as_str(), build_manifest.clone())
            .map_err(|e| e.to_string())?;
        if built.status != "built" {
            let stderr = build_manifest["stderr_tail"]
                .as_str()
                .unwrap_or("")
                .to_string();
            return Err(format!(
                "候选 Forge 沙箱编译未通过（exit_code={}），未生成可激活 bundle。编译错误摘要：\n{}",
                build_manifest["exit_code"],
                tail(&stderr, 1600)
            ));
        }
        let candidate_bin = desktop_test_path(&built).map_err(|e| e.to_string())?;
        log(&format!(
            "候选桌面验证程序编译成功（耗时 {}ms，binary={}）",
            build_manifest["duration_ms"],
            candidate_bin.display()
        ));

        log("步骤 2b/5：在 macOS Seatbelt 沙箱内用 nsh build 构建候选桌面 UI（输出到隔离 slot）…");
        let ui_built = lab
            .build_candidate_desktop_ui(candidate.id.as_str())
            .await
            .map_err(|e| format!("候选桌面 UI 构建失败: {e}"))?;
        let ui_build = ui_built
            .manifest
            .get("desktop_ui_build")
            .cloned()
            .unwrap_or(Value::Null);
        evo.record_code_ui_build(&proposal_id, candidate.id.as_str(), ui_build.clone())
            .map_err(|e| e.to_string())?;
        if ui_build.get("success").and_then(Value::as_bool) != Some(true) {
            let stderr = ui_build
                .get("stderr_tail")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            return Err(format!(
                "候选桌面 UI 构建未通过（exit_code={}），未生成可激活 bundle。错误摘要：\n{}",
                ui_build
                    .get("exit_code")
                    .and_then(|v| v.as_i64())
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".into()),
                tail(stderr, 1600)
            ));
        }
        log(&format!(
            "候选桌面 UI 构建成功（耗时 {}ms，产物 {} 个）",
            ui_build
                .get("duration_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            ui_build
                .get("artifacts")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0)
        ));

        log("步骤 3/5：用 LabHarness + 独立检查脚本跑基线与候选的桌面启动契约对照评测…");
        let fixture = evo
            .forge_selftest_fixture()
            .map_err(|e| format!("准备自举契约 fixture 失败: {e}"))?;
        let prompt = "Verify Forge desktop bootstrap and project state";
        let experiment = evo
            .create_experiment(
                &proposal.id.as_str(),
                json!({
                    "kind": "code_contract",
                    "fixtureId": fixture.id,
                    "evaluator_fingerprint": fixture.evaluator_fingerprint,
                    "baselineBinary": baseline_bin.to_string_lossy(),
                    "candidateBinary": candidate_bin.to_string_lossy(),
                    "sandboxedBuild": true,
                    "networkAllowedDuringBuild": false,
                    "subjectKind": "DesktopContractSubject (bootstrap/project state) -> independent check.py",
                }),
            )
            .map_err(|e| format!("创建自举实验失败: {e}"))?;
        let experiment_id = experiment.id.as_str().to_string();
        let runs_root = data_dir.join("evolution-runs").join(&experiment_id);
        fs::create_dir_all(&runs_root).map_err(|e| e.to_string())?;

        let baseline_subject = DesktopContractSubject {
            binary_path: baseline_bin.clone(),
            subject_id: "baseline".into(),
            kind: forge_application::SubjectKind::Installed,
        };
        let candidate_subject = DesktopContractSubject {
            binary_path: candidate_bin.clone(),
            subject_id: "candidate".into(),
            kind: forge_application::SubjectKind::Candidate,
        };
        let n_reps = reps.unwrap_or(1).clamp(1, 3);
        let (rows, decision) = run_harness_pair(
            &evo,
            &experiment_id,
            &fixture,
            &runs_root,
            prompt,
            &baseline_subject,
            &candidate_subject,
            n_reps,
            &log,
        )
        .await?;

        let summarize = |variant: &str| {
            let sel: Vec<_> = rows.iter().filter(|r| r.variant_id == variant).collect();
            let n = sel.len().max(1) as f64;
            json!({
                "runs": sel.len(),
                "taskSuccessRate": sel.iter().filter(|r| r.task_success).count() as f64 / n,
                "checksPassRate": sel.iter().filter(|r| r.checks_passed).count() as f64 / n,
                "avgDurationMs": (sel.iter().map(|r| r.duration_ms as f64).sum::<f64>() / n).round(),
            })
        };
        let b_sum = summarize("baseline");
        let c_sum = summarize("candidate");
        let bundle = if package_bundle {
            log("步骤 4/5：将沙箱编译且 BLAKE3 校验通过的候选打包为候选 RuntimeBundle…");
            let b = evo
                .package_code_bundle(&proposal.id.as_str(), None)
                .map_err(|e| format!("打包 RuntimeBundle 失败: {e}"))?;
            Some(b)
        } else {
            None
        };
        let eval_summary = json!({
            "experimentId": experiment_id,
            "decision": decision,
            "decisionLabel": decision_label(&decision),
            "baseline": b_sum,
            "candidate": c_sum,
            "evaluatedAt": forge_domain::now_millis(),
        });
        evo.record_code_eval_summary(&proposal.id.as_str(), &experiment_id, eval_summary.clone())
            .map_err(|e| e.to_string())?;

        log("步骤 5/5：完成。等待人工审阅 diff 与对照评测结果后决定是否激活 bundle。");
        Ok(json!({
            "proposalId": proposal.id.as_str(),
            "candidateId": built.id.as_str(),
            "binaryPath": candidate_bin.to_string_lossy(),
            "binaryBlake3": build_manifest["desktop_test"]["blake3"],
            "build": build_manifest,
            "desktopUi": ui_build,
            "diffs": diffs,
            "experimentId": experiment_id,
            "decision": decision,
            "decisionLabel": decision_label(&decision),
            "baseline": b_sum,
            "candidate": c_sum,
            "bundleId": bundle.as_ref().map(|b| b.id.as_str().to_string()),
            "bundleRevision": bundle.as_ref().map(|b| b.revision),
            "bundleStatus": bundle.as_ref().map(|b| b.status.as_str()),
        }))
    })?;
    Ok(json!({ "jobId": job_id, "status": "running" }))
}
