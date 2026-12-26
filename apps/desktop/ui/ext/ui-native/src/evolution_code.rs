//! Desktop routes and background job orchestration for L5 self-bootstrap
//! ("Forge updates Forge"). All long steps run inside `evolution_eval::start_job`
//! and are polled via `/evolution/job/status` so ForgeApi route threads never block.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use forge_application::evolution::{
    find_forge_repo_root, parse_code_patch, sandbox_code_build_spec, BinaryAgentReplaySubject,
    BinaryContractSubject, CodePatchFile, CodePatchSpec,
};
use forge_application::{EvolutionService, Forge, LabService};
use forge_domain::evolution::EvolutionProposal;
use serde_json::{json, Value};

use crate::evolution_eval::{
    decision_label, resolve_independent_fixture, run_harness_pair, start_job,
};

fn code_build_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn model_tuple(params: &Value) -> Option<(String, String)> {
    str_param(params, "modelRef")
        .or_else(|| str_param(params, "model"))
        .and_then(|s| s.split_once("::"))
        .map(|(p, m)| (p.to_string(), m.to_string()))
}

fn default_model_tuple(data_dir: &Path) -> Option<(String, String)> {
    let (models, _) = crate::load_models(data_dir);
    models.first().map(|m| (m.provider.clone(), m.id.clone()))
}

fn parse_model_json_object(text: &str) -> Result<Value, String> {
    let mut t = text.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("```") {
        t = rest;
    }
    let t = t.trim_end_matches("```").trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Ok(v);
    }
    let start = t.find('{').ok_or_else(|| format!("模型回复不是 JSON 对象：{}", tail(t, 400)))?;
    let end = t.rfind('}').ok_or_else(|| format!("模型回复 JSON 未闭合：{}", tail(t, 400)))?;
    if end <= start {
        return Err(format!("模型回复 JSON 为空：{}", tail(t, 400)));
    }
    serde_json::from_str(&t[start..=end])
        .map_err(|e| format!("解析模型 JSON 失败: {e}；片段：{}", tail(&t[start..=end], 500)))
}

fn tail(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let start = chars.len().saturating_sub(max);
    chars[start..].iter().collect()
}

fn list_source_files(repo_root: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["ls-files", "--", "*.rs", "*.ts", "*.tsx"])
        .output();
    let mut files: Vec<String> = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    if files.is_empty() {
        for sub in ["crates", "apps/cli/src", "runtime/pi/src", "apps/desktop/ui/src"] {
            walk_source_files(&repo_root.join(sub), repo_root, &mut files, 0);
        }
    }
    files.retain(|f| forge_application::evolution::validate_patch_path(f).is_ok());
    files.sort();
    files.dedup();
    files
}

fn walk_source_files(dir: &Path, root: &Path, out: &mut Vec<String>, depth: usize) {
    if depth > 8 || out.len() > 2000 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_source_files(&p, root, out, depth + 1);
        } else if let Ok(rel) = p.strip_prefix(root) {
            let s = rel.to_string_lossy().replace('\\', "/");
            if forge_application::evolution::validate_patch_path(&s).is_ok() {
                out.push(s);
            }
        }
    }
}

/// Generate a real Forge source patch with the LLM from real file contents, preview diffs,
/// and persist into a new or existing proposal.
pub(crate) fn start_draft_job(
    data_dir: PathBuf,
    instruction: String,
    proposal_id: Option<String>,
    target_paths: Vec<String>,
    forge_repo: Option<String>,
    model: Option<(String, String)>,
) -> Result<Value, String> {
    if instruction.trim().is_empty() {
        return Err("请填写希望 Forge 自我改进的代码需求（instruction）".into());
    }
    // Preflight repo location synchronously so bad repo path errors immediately.
    let repo_root = find_forge_repo_root(&data_dir, forge_repo.as_deref())?;

    let proposal_label = proposal_id.clone().unwrap_or_default();
    let job_id = start_job("code_draft", &proposal_label, move |log| async move {
        let forge = Forge::open(&data_dir).map_err(|e| format!("打开 Forge 失败: {e}"))?;
        let evo = forge.evolution();
        let model = model.or_else(|| default_model_tuple(&data_dir));
        let thinking = crate::load_ui_settings(&data_dir)
            .thinking_level
            .unwrap_or_else(|| "medium".into());

        let paths_to_read: Vec<String> = if !target_paths.is_empty() {
            for p in &target_paths {
                forge_application::evolution::validate_patch_path(p).map_err(|e| e.to_string())?;
            }
            target_paths.into_iter().take(6).collect()
        } else {
            log("第 1 步：让模型从真实源码文件清单中选择需要阅读的文件…");
            let all_files = list_source_files(&repo_root);
            let listing = all_files.iter().take(1200).cloned().collect::<Vec<_>>().join("\n");
            let sys1 = "You are Forge's self-bootstrap planner. Pick the 1-4 real Forge source files (paths from the provided list) that must be read and modified to implement the user's code change request. Return ONLY JSON: {\"paths\": [\"path1\", \"path2\"], \"rationale\": \"...\"}. Prefer existing files over new files; never pick migrations/ or Cargo.toml.";
            let user1 = format!(
                "User request:\n{instruction}\n\nCandidate source file paths:\n{listing}"
            );
            let text1 = crate::model_once::prompt_model_once(
                &data_dir,
                sys1,
                &user1,
                model.clone(),
                thinking.clone(),
                120,
            )
            .await?;
            let v1 = parse_model_json_object(&text1)?;
            let raw_paths: Vec<String> = v1
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let mut valid: Vec<String> = Vec::new();
            for p in raw_paths {
                if all_files.contains(&p) && !valid.contains(&p) {
                    valid.push(p);
                }
            }
            if valid.is_empty() {
                return Err("模型没有选出有效的 Forge 源文件路径；请在「指定源码文件」输入框手动填写文件路径（如 crates/forge-xxx/src/lib.rs）后重试".into());
            }
            log(&format!("模型选择阅读 {} 个文件：{}", valid.len(), valid.join(", ")));
            valid
        };

        log("第 2 步：读取所选文件的真实源码内容与 BLAKE3…");
        let contexts = evo
            .read_source_context(Some(&repo_root.to_string_lossy()), &paths_to_read)
            .map_err(|e| format!("读取源码上下文失败: {e}"))?;
        let mut blake_map = std::collections::HashMap::new();
        let mut context_block = String::new();
        for c in &contexts {
            let path = c.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let exists = c.get("exists").and_then(|v| v.as_bool()).unwrap_or(false);
            let hash = c.get("blake3").and_then(|v| v.as_str()).unwrap_or("").to_string();
            blake_map.insert(path.clone(), (exists, hash.clone()));
            let content = c.get("content").and_then(|v| v.as_str()).unwrap_or("");
            context_block.push_str(&format!(
                "\n\n=== FILE: {path} (exists={exists}, blake3={hash}, truncated={}) ===\n{content}",
                c.get("truncated").and_then(|v| v.as_bool()).unwrap_or(false)
            ));
        }

        log("第 3 步：模型基于真实源码生成完整文件替换补丁…");
        let sys2 = r#"You are Forge's self-modifying software engineer. Produce a minimal, correct source patch for the Forge repository based ONLY on the real file contents provided.
Return ONLY a JSON object (no markdown fences, no prose outside JSON):
{
  "summary": "<concise Chinese summary of the change>",
  "hypothesis": "<why this change achieves the goal and remains compatible>",
  "files": [
    {"path": "<exact relative path>", "content": "<COMPLETE new file content after edit>"}
  ]
}
Hard rules:
- Each `content` must be the ENTIRE file content (not a diff, not an excerpt, no `...` placeholders) so it compiles as-is.
- Preserve existing code structure, imports and tests; never delete or weaken tests to make checks pass.
- Do not modify files outside the provided list unless strictly required and within allowed source directories.
- Never touch migrations/, Cargo.toml, Cargo.lock, .git, credentials, or files with `truncated=true` partially. If a file is truncated, only edit another non-truncated file or return an error in summary.
- Keep the patch small and reviewable."#;
        let user2 = format!(
            "User code-change request:\n{instruction}\n\nReal source files to modify:\n{context_block}"
        );
        let text2 = crate::model_once::prompt_model_once(
            &data_dir,
            sys2,
            &user2,
            model.clone(),
            thinking.clone(),
            240,
        )
        .await?;
        let v2 = parse_model_json_object(&text2)?;
        let raw_files = v2
            .get("files")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "模型返回缺少 files 数组".to_string())?;

        let mut patch_files = Vec::new();
        for rf in raw_files {
            let path = rf.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let content = rf.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let expected = blake_map.get(&path).and_then(|(exists, h)| if *exists { Some(h.clone()) } else { None });
            patch_files.push(CodePatchFile {
                path,
                content,
                expected_blake3: expected,
            });
        }
        let spec = CodePatchSpec {
            summary: v2.get("summary").and_then(|v| v.as_str()).unwrap_or(&instruction).to_string(),
            forge_repo: Some(repo_root.to_string_lossy().into_owned()),
            files: patch_files,
        };
        forge_application::evolution::validate_code_patch_spec(&spec).map_err(|e| e.to_string())?;
        log(&format!(
            "补丁通过路径与格式校验：{} 个文件。计算预览 diff…",
            spec.files.len()
        ));

        // Build diff previews against live repo (read-only).
        let mut previews = Vec::new();
        for f in &spec.files {
            let before = fs::read_to_string(repo_root.join(&f.path)).unwrap_or_default();
            let diff = similar::TextDiff::from_lines(&before, &f.content);
            let mut added = 0usize;
            let mut removed = 0usize;
            for ch in diff.iter_all_changes() {
                match ch.tag() {
                    similar::ChangeTag::Insert => added += 1,
                    similar::ChangeTag::Delete => removed += 1,
                    similar::ChangeTag::Equal => {}
                }
            }
            previews.push(json!({
                "path": f.path,
                "isNew": !repo_root.join(&f.path).exists(),
                "addedLines": added,
                "removedLines": removed,
                "diff": diff.unified_diff().context_radius(3).to_string().chars().take(24_000).collect::<String>(),
            }));
        }

        let hypothesis = v2.get("hypothesis").and_then(|v| v.as_str()).unwrap_or("");
        let proposal: EvolutionProposal = if let Some(pid) = &proposal_id {
            let existing = evo.get_proposal(pid).map_err(|e| e.to_string())?;
            if existing.status == "promoted" || existing.status == "rolled_back" {
                // Create a fresh proposal revision instead of mutating a historical promoted record.
                evo.create_code_patch_proposal(None, Some(&spec.summary), hypothesis, &spec, &repo_root)
                    .map_err(|e| e.to_string())?
            } else {
                // Replace code_patch payload on existing non-promoted proposal.
                let mut change = existing.proposed_change.clone();
                change["kind"] = json!("code_patch");
                change["title"] = json!(spec.summary);
                change["code_patch"] = serde_json::to_value(&spec).map_err(|e| e.to_string())?;
                forge
                    .storage
                    .set_evolution_proposal_change(existing.id.as_str(), &change.to_string(), forge_domain::now_millis())
                    .map_err(|e| e.to_string())?;
                evo.get_proposal(existing.id.as_str()).map_err(|e| e.to_string())?
            }
        } else {
            evo.create_code_patch_proposal(None, Some(&spec.summary), hypothesis, &spec, &repo_root)
                .map_err(|e| e.to_string())?
        };

        log("代码补丁提案已生成并保存，请审阅 diff 后点击「隔离构建并评测」。");
        Ok(json!({
            "proposalId": proposal.id.as_str(),
            "proposal": proposal,
            "summary": spec.summary,
            "hypothesis": hypothesis,
            "diffs": previews,
        }))
    })?;
    Ok(json!({ "jobId": job_id, "status": "running" }))
}

async fn ensure_baseline_binary(
    forge: &Arc<Forge>,
    repo_root: &Path,
    log: &Arc<dyn Fn(&str) + Send + Sync>,
) -> Result<PathBuf, String> {
    let store = forge_artifacts::ObjectStore::new(&forge.data_dir, forge.storage.clone());
    let now = forge_domain::now_millis();
    let proj_root_str = repo_root.to_string_lossy().into_owned();
    let project = match forge.storage.find_project_by_root(&proj_root_str).map_err(|e| e.to_string())? {
        Some(p) => p,
        None => {
            let p = forge_domain::Project {
                id: forge_domain::ProjectId::new(),
                name: repo_root
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("forge")
                    .to_string(),
                root: proj_root_str,
                created_at: now,
                updated_at: now,
            };
            forge.storage.upsert_project(&p).map_err(|e| e.to_string())?;
            p
        }
    };
    let snapshot = store
        .capture_snapshot(&project.id, repo_root, &forge_artifacts::CaptureOptions::default())
        .map_err(|e| format!("捕获基线快照失败: {e}"))?;
    let cache_dir = forge
        .data_dir
        .join("evolution-baselines")
        .join(snapshot.id.as_str());
    let cached_bin = cache_dir.join("forge");
    if cached_bin.is_file() {
        let check = tokio::process::Command::new(&cached_bin)
            .arg("--help")
            .env("FORGE_NO_BUNDLE_REEXEC", "1")
            .output()
            .await;
        if matches!(check, Ok(o) if o.status.success()) {
            log(&format!("复用已缓存的基线 Forge 二进制（基线快照 {}）", &snapshot.id.as_str()[..12.min(snapshot.id.as_str().len())]));
            return Ok(cached_bin);
        }
    }

    log("首次需要编译基线 Forge 二进制（用于 baseline 对照，编译一次后永久缓存复用）…");
    let baseline_slot = forge
        .data_dir
        .join("evolution-code-build")
        .join("baseline-slot");
    fs::create_dir_all(&baseline_slot).map_err(|e| e.to_string())?;
    let lab = LabService::new(forge.storage.clone(), &forge.data_dir);
    let cand = lab
        .create_candidate(Some(project.id.as_str()), snapshot.id.as_str(), Some(&baseline_slot))
        .map_err(|e| format!("创建基线候选失败: {e}"))?;
    lab.materialize_candidate(cand.id.as_str())
        .map_err(|e| format!("物化基线工作区失败: {e}"))?;
    log("在 macOS Seatbelt 沙箱内离线编译基线二进制（关闭网络，使用隔离 target）…");
    let built = lab
        .build_candidate(cand.id.as_str(), sandbox_code_build_spec())
        .await
        .map_err(|e| format!("基线沙箱构建异常: {e}"))?;
    if built.status != "built" {
        let stderr = built.manifest["build"]["stderr_tail"]
            .as_str()
            .unwrap_or("")
            .to_string();
        return Err(format!(
            "基线 Forge 沙箱编译失败（无法建立对照基准，候选评测不会继续）：{}",
            tail(&stderr, 1200)
        ));
    }
    let slot_bin = PathBuf::from(&built.slot_path).join("target/debug/forge");
    if !slot_bin.is_file() {
        return Err(format!("基线构建成功但未找到二进制: {}", slot_bin.display()));
    }
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    fs::copy(&slot_bin, &cached_bin).map_err(|e| format!("缓存基线二进制失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&cached_bin, fs::Permissions::from_mode(0o755));
    }
    log("基线 Forge 二进制编译并缓存完成。");
    Ok(cached_bin)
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
        let pi_runtime_dir = {
            let candidate = repo_root.join("runtime/pi");
            if candidate.is_dir() {
                candidate
            } else {
                crate::runtime_dir()
            }
        };

        log("步骤 1/5：在隔离 VirtualWorkspace 层应用源码补丁并物化到独立 slot（不触碰用户工作区）…");
        let (candidate, diffs, _root) = evo
            .prepare_code_candidate(&proposal_id, Some(&repo_root.to_string_lossy()), "candidate")
            .map_err(|e| format!("隔离层应用补丁失败: {e}"))?;
        log(&format!(
            "候选层已物化到 {}（{} 个文件变更）",
            candidate.slot_path,
            diffs.len()
        ));

        // Ensure baseline binary is ready first (cached by base snapshot id).
        let baseline_bin = ensure_baseline_binary(&forge, &repo_root, &log).await?;

        log("步骤 2/5：在 macOS Seatbelt 沙箱内离线编译候选 Forge 新二进制（网络关闭）…");
        let lab = LabService::new(forge.storage.clone(), &forge.data_dir);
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
            let stderr = build_manifest["stderr_tail"].as_str().unwrap_or("").to_string();
            return Err(format!(
                "候选 Forge 沙箱编译未通过（exit_code={}），未生成可激活 bundle。编译错误摘要：\n{}",
                build_manifest["exit_code"],
                tail(&stderr, 1600)
            ));
        }
        let candidate_bin = PathBuf::from(&built.slot_path).join("target/debug/forge");
        log(&format!(
            "候选二进制沙箱编译成功（耗时 {}ms，binary={}）",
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

        log("步骤 3/5：用 LabHarness + 独立检查脚本跑基线 vs 候选二进制自举契约对照评测…");
        let fixture = evo
            .forge_selftest_fixture()
            .map_err(|e| format!("准备自举契约 fixture 失败: {e}"))?;
        let prompt = "Run Forge binary self-checks";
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
                    "subjectKind": "BinaryContractSubject (help/doctor/snapshot) -> independent check.py",
                }),
            )
            .map_err(|e| format!("创建自举实验失败: {e}"))?;
        let experiment_id = experiment.id.as_str().to_string();
        let runs_root = data_dir
            .join("evolution-runs")
            .join(&experiment_id);
        fs::create_dir_all(&runs_root).map_err(|e| e.to_string())?;

        let baseline_subject = BinaryContractSubject {
            binary_path: baseline_bin.clone(),
            subject_id: "baseline".into(),
            kind: forge_application::SubjectKind::Installed,
            pi_runtime_dir: pi_runtime_dir.clone(),
        };
        let candidate_subject = BinaryContractSubject {
            binary_path: candidate_bin.clone(),
            subject_id: "candidate".into(),
            kind: forge_application::SubjectKind::Candidate,
            pi_runtime_dir,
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
            "binaryBlake3": build_manifest["artifacts"],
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

/// Optional real LLM programming-task replay using compiled Forge binaries (`forge run`).
pub(crate) fn start_code_agent_replay_job(
    data_dir: PathBuf,
    proposal_id: String,
    fixture_dir: Option<String>,
    model_ref: Option<String>,
) -> Result<Value, String> {
    let job_label = proposal_id.clone();
    let job_id = start_job("code_agent_replay", &job_label, move |log| async move {
        let _guard = code_build_lock().lock().await;
        let forge = Arc::new(Forge::open(&data_dir).map_err(|e| e.to_string())?);
        let evo = forge.evolution();
        let proposal = evo.get_proposal(&proposal_id).map_err(|e| e.to_string())?;
        let candidate_bin = evo
            .code_candidate_binary_path(&proposal_id)
            .map_err(|e| e.to_string())?;
        if !candidate_bin.is_file() {
            return Err("尚未找到已编译的候选二进制，请先点击「隔离构建并评测」".into());
        }
        let spec = parse_code_patch(&proposal.proposed_change).map_err(|e| e.to_string())?;
        let repo_root = find_forge_repo_root(&data_dir, spec.forge_repo.as_deref())?;
        let pi_runtime_dir = {
            let c = repo_root.join("runtime/pi");
            if c.is_dir() { c } else { crate::runtime_dir() }
        };
        // Baseline binary: reuse cached baseline for same repo snapshot or active system `forge`.
        let baseline_bin = {
            let default_baseline = repo_root.join("target/debug/forge");
            if default_baseline.is_file() {
                default_baseline
            } else {
                // Build/cached baseline via the same cached path if available; else use current `forge` CLI on PATH.
                let cached_root = data_dir.join("evolution-baselines");
                let mut found: Option<PathBuf> = None;
                if let Ok(entries) = fs::read_dir(&cached_root) {
                    for e in entries.flatten() {
                        let p = e.path().join("forge");
                        if p.is_file() {
                            found = Some(p);
                            break;
                        }
                    }
                }
                found.ok_or_else(|| "未找到基线 Forge 二进制，请先运行一次「隔离构建并评测」以建立基线二进制缓存".to_string())?
            }
        };

        let fixture = resolve_independent_fixture(&data_dir, fixture_dir.as_deref())?;
        let prompt = fs::read_to_string(
            fixture.request_file.clone().unwrap_or_else(|| fixture.dir.join("request.md")),
        )
        .unwrap_or_else(|_| "Complete the requested change.".into());
        let experiment = evo
            .create_experiment(
                &proposal.id.as_str(),
                json!({
                    "kind": "code_agent_replay",
                    "fixtureId": fixture.id,
                    "evaluator_fingerprint": fixture.evaluator_fingerprint,
                    "baselineBinary": baseline_bin.to_string_lossy(),
                    "candidateBinary": candidate_bin.to_string_lossy(),
                    "subjectKind": "BinaryAgentReplaySubject (`forge run` real LLM sessions) -> independent check.py",
                }),
            )
            .map_err(|e| e.to_string())?;
        let experiment_id = experiment.id.as_str().to_string();
        let runs_root = data_dir.join("evolution-runs").join(&experiment_id);
        fs::create_dir_all(&runs_root).map_err(|e| e.to_string())?;

        let baseline_subject = BinaryAgentReplaySubject {
            binary_path: baseline_bin,
            subject_id: "baseline".into(),
            kind: forge_application::SubjectKind::Installed,
            host_data_dir: data_dir.clone(),
            pi_runtime_dir: pi_runtime_dir.clone(),
            model_override: model_ref.clone(),
            timeout_secs: 420,
        };
        let candidate_subject = BinaryAgentReplaySubject {
            binary_path: candidate_bin,
            subject_id: "candidate".into(),
            kind: forge_application::SubjectKind::Candidate,
            host_data_dir: data_dir.clone(),
            pi_runtime_dir,
            model_override: model_ref,
            timeout_secs: 420,
        };
        let (rows, decision) = run_harness_pair(
            &evo,
            &experiment_id,
            &fixture,
            &runs_root,
            &prompt,
            &baseline_subject,
            &candidate_subject,
            1,
            &log,
        )
        .await?;

        let summarize = |variant: &str| {
            let sel: Vec<_> = rows.iter().filter(|r| r.variant_id == variant).collect();
            let n = sel.len().max(1) as f64;
            json!({
                "runs": sel.len(),
                "taskSuccessRate": sel.iter().filter(|r| r.task_success).count() as f64 / n,
                "avgDurationMs": (sel.iter().map(|r| r.duration_ms as f64).sum::<f64>() / n).round(),
                "samples": sel.iter().map(|r| json!({"taskSuccess": r.task_success, "durationMs": r.duration_ms})).collect::<Vec<_>>(),
            })
        };
        Ok(json!({
            "proposalId": proposal.id.as_str(),
            "experimentId": experiment_id,
            "kind": "code_agent_replay",
            "decision": decision,
            "decisionLabel": decision_label(&decision),
            "fixtureId": fixture.id,
            "baseline": summarize("baseline"),
            "candidate": summarize("candidate"),
        }))
    })?;
    Ok(json!({ "jobId": job_id, "status": "running" }))
}

// ---------------------------------------------------------------------------
// Synchronous routes (fast, non-blocking)
// ---------------------------------------------------------------------------

fn proposal_json_with_diffs(_evo: &EvolutionService, proposal: &EvolutionProposal) -> Value {
    let mut v = serde_json::to_value(proposal).unwrap_or_else(|_| json!({}));
    v["isCodePatch"] = json!(proposal.proposed_change.get("code_patch").is_some());
    v
}

pub(crate) fn dispatch_code_route(
    forge: &Forge,
    route: &str,
    params: &Value,
) -> Result<Value, String> {
    let data_dir = forge.data_dir.clone();
    let evo = forge.evolution();
    match route {
        "/evolution/code/propose" => {
            let spec: CodePatchSpec = if let Some(files) = params.get("files").and_then(|v| v.as_array()) {
                let mut list = Vec::new();
                for f in files {
                    list.push(CodePatchFile {
                        path: str_param(f, "path").unwrap_or("").to_string(),
                        content: f.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        expected_blake3: str_param(f, "expected_blake3").map(str::to_string),
                    });
                }
                CodePatchSpec {
                    summary: str_param(params, "summary").unwrap_or("").to_string(),
                    forge_repo: str_param(params, "forgeRepo").map(str::to_string),
                    files: list,
                }
            } else if let Some(raw) = params.get("codePatch") {
                serde_json::from_value(raw.clone()).map_err(|e| format!("codePatch 解析失败: {e}"))?
            } else {
                return Err("缺少 files 或 codePatch".into());
            };
            let repo_root = find_forge_repo_root(
                &data_dir,
                str_param(params, "forgeRepo").or(spec.forge_repo.as_deref()),
            )?;
            let p = evo
                .create_code_patch_proposal(
                    str_param(params, "opportunityId"),
                    str_param(params, "title"),
                    str_param(params, "hypothesis").unwrap_or(""),
                    &spec,
                    &repo_root,
                )
                .map_err(|e| e.to_string())?;
            Ok(json!({ "proposal": proposal_json_with_diffs(&evo, &p), "proposalId": p.id.as_str() }))
        }
        "/evolution/code/draft" => {
            let instruction = str_param(params, "instruction").unwrap_or("").to_string();
            let proposal_id = str_param(params, "proposalId").map(str::to_string);
            let target_paths = params
                .get("targetPaths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim).map(str::to_string))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let forge_repo = str_param(params, "forgeRepo").map(str::to_string);
            let res = start_draft_job(
                data_dir,
                instruction,
                proposal_id,
                target_paths,
                forge_repo,
                model_tuple(params),
            )?;
            Ok(res)
        }
        "/evolution/code/build-eval" => {
            let proposal_id = str_param(params, "proposalId")
                .ok_or("missing proposalId")?
                .to_string();
            let reps = params.get("repetitions").and_then(|v| v.as_u64()).map(|n| n as usize);
            let res = start_build_eval_job(
                data_dir,
                proposal_id,
                str_param(params, "forgeRepo").map(str::to_string),
                reps,
                true,
            )?;
            Ok(res)
        }
        "/evolution/code/agent-replay" => {
            let proposal_id = str_param(params, "proposalId")
                .ok_or("missing proposalId")?
                .to_string();
            let res = start_code_agent_replay_job(
                data_dir,
                proposal_id,
                str_param(params, "fixtureDir").map(str::to_string),
                str_param(params, "modelRef").map(str::to_string),
            )?;
            Ok(res)
        }
        "/evolution/code/package" => {
            let proposal_id = str_param(params, "proposalId").ok_or("missing proposalId")?;
            let bundle = evo
                .package_code_bundle(proposal_id, str_param(params, "label"))
                .map_err(|e| e.to_string())?;
            Ok(json!({ "bundle": bundle }))
        }
        "/evolution/code/promote" => {
            let proposal_id = str_param(params, "proposalId").ok_or("missing proposalId")?;
            let approved_by = str_param(params, "approvedBy")
                .or_else(|| str_param(params, "approved_by"))
                .unwrap_or("desktop-user");
            let override_reason = str_param(params, "overrideReason")
                .or_else(|| str_param(params, "override_reason"));
            let (promotion, pointer, bundle) = evo
                .promote_code_bundle(proposal_id, approved_by, override_reason)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "promotion": promotion,
                "pointer": pointer,
                "bundle": bundle,
                "activationNotice": activation_notice(&bundle),
            }))
        }
        "/evolution/code/rollback" => {
            let proposal_id = str_param(params, "proposalId").ok_or("missing proposalId")?;
            let approved_by = str_param(params, "approvedBy").unwrap_or("desktop-user");
            let (rec, pointer) = evo
                .rollback_code_bundle(proposal_id, approved_by)
                .map_err(|e| e.to_string())?;
            let active = evo.active_forge_bundle().ok().flatten();
            Ok(json!({
                "promotion": rec,
                "pointer": pointer,
                "activeBundle": active,
                "activationNotice": "已切回上一个 Forge bundle 版本：新启动的 forge CLI 进程与新创建的 Pi 会话立即使用回滚后的版本；桌面 UI 主进程的 Rust 核心需重启 Forge 桌面端后回滚。",
            }))
        }
        "/evolution/code/active" => {
            let active = evo.active_forge_bundle().map_err(|e| e.to_string())?;
            let bundles = LabService::new(forge.storage.clone(), &data_dir)
                .list_bundles(Some(forge_application::evolution::CODE_PATCH_TARGET_ID), 20)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "activeBundle": active,
                "bundles": bundles,
                "desktopUiActive": forge_application::desktop_ui_active_marker(&data_dir),
                "defaultRepo": find_forge_repo_root(&data_dir, None).ok().map(|p| p.to_string_lossy().into_owned()),
                "defaultFixtureDir": crate::evolution_eval::default_fixture_display_dir(&data_dir),
            }))
        }
        "/evolution/code/context" => {
            let paths: Vec<String> = params
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let files = evo
                .read_source_context(str_param(params, "forgeRepo"), &paths)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "files": files }))
        }
        "/evolution/code/bundle/rollback" => {
            // Roll back bundle even from a non-proposal context (e.g. Lab page rollback button).
            let approved_by = str_param(params, "approvedBy").unwrap_or("desktop-user");
            let lab = LabService::new(forge.storage.clone(), &data_dir);
            let (rec, pointer) = lab
                .rollback_bundle(
                    forge_application::evolution::CODE_PATCH_TARGET_ID,
                    forge_domain::GLOBAL_SCOPE_KIND,
                    forge_domain::GLOBAL_SCOPE_ID,
                    Some(approved_by),
                )
                .map_err(|e| e.to_string())?;
            let active = lab.active_bundle(
                forge_application::evolution::CODE_PATCH_TARGET_ID,
                forge_domain::GLOBAL_SCOPE_KIND,
                forge_domain::GLOBAL_SCOPE_ID,
            ).ok().flatten();
            Ok(json!({ "promotion": rec, "pointer": pointer, "activeBundle": active }))
        }
        _ => Err(format!("unknown code evolution route: {route}")),
    }
}

fn activation_notice(bundle: &forge_domain::RuntimeBundle) -> String {
    let ui = bundle
        .manifest
        .get("desktop_ui")
        .and_then(|v| v.get("files"))
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let ui_note = if ui > 0 {
        format!("④ 桌面 UI：bundle 携带的 {ui} 个桌面 UI 源文件已写入 apps/desktop/ui（旧文件已备份），nsh run 开发服务器会自动重建并热重载界面（TSX 原地热更新；ext/ui-native Rust 改动会自动重建宿主并重启应用）。")
    } else {
        "④ 桌面 UI：该 bundle 未改动桌面 UI 源文件，无需热更新。".to_string()
    };
    format!(
        "已激活 Forge bundle rev {}（label={}）。生效时机：① 新启动的 `forge` CLI 子进程立即切换到该版本的 Rust 二进制（经 BLAKE3 校验后 exec）；② 新创建的 Pi agent 会话立即使用该 bundle 的 runtime/pi；③ 当前桌面 UI 主进程的 Rust 核心不会热替换，需重启 Forge 桌面端后才在 UI 主进程生效；{} 回滚同样切回上一版本。",
        bundle.revision, bundle.label, ui_note
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_routes_validate_paths_create_proposal_and_block_generic_promote() {
        let dir = std::env::temp_dir().join(format!(
            "forge-code-routes-{}",
            crate::evolution_eval::unique_tag()
        ));
        fs::create_dir_all(&dir).unwrap();
        let forge = Forge::open(&dir).unwrap();

        let bad = dispatch_code_route(
            &forge,
            "/evolution/code/propose",
            &json!({
                "summary": "bad",
                "files": [{"path": "migrations/evil.sql", "content": "drop table x;"}]
            }),
        );
        assert!(bad.is_err(), "migration path must be rejected by route");

        let ok = dispatch_code_route(
            &forge,
            "/evolution/code/propose",
            &json!({
                "summary": "改 doctor 输出",
                "hypothesis": "验证路由闭环",
                "files": [{"path": "apps/cli/src/self_boot.rs", "content": "// test code patch body\n"}]
            }),
        )
        .unwrap();
        let pid = ok["proposalId"].as_str().unwrap().to_string();
        assert!(!pid.is_empty());
        assert_eq!(ok["proposal"]["target_kind"], "runtime_component");

        assert!(forge.evolution().promote(&pid, Some("tester"), "global", "*").is_err());

        let active = dispatch_code_route(&forge, "/evolution/code/active", &json!({})).unwrap();
        assert!(active["activeBundle"].is_null());
        let default_repo = active["defaultRepo"].as_str().unwrap_or("");
        assert!(
            !default_repo.is_empty() && std::path::Path::new(default_repo).is_dir(),
            "defaultRepo must point at an existing repo root: {default_repo}"
        );

        // Also verify propose_config creates a tool candidate inside this isolated forge.
        let prop = forge
            .evolution()
            .create_config_candidate(None, "tool", "global", json!({"max_read_chars": 9000}), "t", None)
            .unwrap();
        assert_eq!(prop.target_kind.as_str(), "tool");
        drop(prop);
        drop(forge);
        let _ = fs::remove_dir_all(dir);
    }
}
