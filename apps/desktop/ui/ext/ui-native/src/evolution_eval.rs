//! Real execution-backed replay experiments for evolution proposals (L2 session replay
//! and L5 compiled-binary fixture runs).
//!
//! Every sample is produced by `LabHarness::evaluate` (real subject execution followed by
//! `CommandIndependentEvaluator` outside the workspace), persisted through
//! `EvolutionService::record_sample` and compared by `compare_experiment`.
//! No sample or pass rate is ever fabricated here.
use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use forge_application::{EvolutionService, Forge, LabHarness, SubjectRuntime};
use forge_evaluation::{
    IndependentFixture, PromotionPolicy, load_independent_fixture, prepare_fixture_workspace,
};
use forge_protocol::runtime::ModelRef;
use forge_tools::{SandboxTier, WritePolicy};
use serde_json::{Value, json};

use crate::services::agent_session::{LoopControl, SessionSpec, run_prompt_session};
use crate::services::gateway::scoped_gateway_with_storage;
use crate::host_runtime::tool_router;

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(crate) fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{seq:x}")
}

// ---------------------------------------------------------------------------
// Background job registry (polled by /evolution/job/status; never blocks route thread)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EvolutionJobView {
    pub id: String,
    pub kind: String,
    pub proposal_id: String,
    pub status: String,
    pub stage: String,
    pub progress_log: Vec<String>,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

fn jobs() -> &'static Mutex<BTreeMap<String, EvolutionJobView>> {
    static JOBS: OnceLock<Mutex<BTreeMap<String, EvolutionJobView>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn update_job<F: FnOnce(&mut EvolutionJobView)>(id: &str, f: F) {
    if let Ok(mut map) = jobs().lock() {
        if let Some(v) = map.get_mut(id) {
            f(v);
        }
    }
}

pub(crate) fn job_status_json(job_id: &str) -> Result<Value, String> {
    let map = jobs().lock().map_err(|_| "job registry poisoned".to_string())?;
    let view = map
        .get(job_id)
        .ok_or_else(|| format!("job not found: {job_id}"))?;
    serde_json::to_value(view).map_err(|e| e.to_string())
}

pub(crate) fn start_job<F, Fut>(
    kind: &str,
    proposal_id: &str,
    runner: F,
) -> Result<String, String>
where
    F: FnOnce(Arc<dyn Fn(&str) + Send + Sync>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Value, String>> + Send + 'static,
{
    let id = format!("evo-job-{}", unique_tag());
    {
        let mut map = jobs().lock().map_err(|_| "job registry poisoned".to_string())?;
        if map.len() > 64 {
            let mut ordered: Vec<(i64, String)> = map
                .iter()
                .map(|(k, v)| (v.started_at, k.clone()))
                .collect();
            ordered.sort_by_key(|(t, _)| *t);
            let drop_n = map.len() - 64;
            for (_, k) in ordered.into_iter().take(drop_n) {
                map.remove(&k);
            }
        }
        map.insert(
            id.clone(),
            EvolutionJobView {
                id: id.clone(),
                kind: kind.to_string(),
                proposal_id: proposal_id.to_string(),
                status: "running".into(),
                stage: "已排队".into(),
                progress_log: vec!["后台任务已启动（关闭弹窗不影响执行，回来点刷新即可查看）".into()],
                result: None,
                error: None,
                started_at: forge_domain::now_millis(),
                finished_at: None,
            },
        );
    }
    let job_id = id.clone();
    let log: Arc<dyn Fn(&str) + Send + Sync> = {
        let jid = job_id.clone();
        Arc::new(move |msg: &str| {
            update_job(&jid, |v| {
                v.stage = msg.chars().take(90).collect();
                v.progress_log.push(msg.to_string());
                if v.progress_log.len() > 120 {
                    v.progress_log.remove(0);
                }
            });
        })
    };
    crate::host_runtime::tokio_rt().spawn(async move {
        let outcome = runner(log).await;
        update_job(&job_id, |v| {
            v.finished_at = Some(forge_domain::now_millis());
            match outcome {
                Ok(res) => {
                    v.status = "completed".into();
                    v.stage = "完成".into();
                    v.result = Some(res);
                }
                Err(err) => {
                    v.status = "failed".into();
                    v.stage = "失败".into();
                    v.error = Some(err);
                }
            }
        });
    });
    Ok(id)
}

// ---------------------------------------------------------------------------
// Standard IndependentFixture loading (uses repo benchmarks or self-contained fixture)
// ---------------------------------------------------------------------------

fn write_builtin_independent_fixture(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join("evolution-fixtures").join("concurrent-edits");
    if dir.join("fixture.toml").is_file()
        && dir.join("evaluator.toml").is_file()
        && dir.join("evaluator/check.py").is_file()
        && dir.join("source/src/a.txt").is_file()
    {
        return Ok(dir);
    }
    fs::create_dir_all(dir.join("source/src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("evaluator")).map_err(|e| e.to_string())?;
    fs::write(
        dir.join("fixture.toml"),
        "[fixture]\nid = \"concurrent-edits\"\nversion = \"1.0.0\"\ncategory = \"workspace\"\ndescription = \"Apply two independent file edits and keep both\"\ntimeout_seconds = 120\n\n[repository]\nsource = \"source\"\nbaseline = \"pinned\"\n\n[request]\ntext = \"Update src/a.txt to contain exactly A2 (a single line 'A2') and update src/b.txt to contain exactly B2 (a single line 'B2'). Keep both changes in the files and finish with a short summary.\"\n\n[budget]\nmax_duration_seconds = 180\nmax_model_requests = 20\n\n[evaluation]\nindependent = true\nrequired_checks = [\"behavior\"]\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(dir.join("source/src/a.txt"), "alpha=1\n").map_err(|e| e.to_string())?;
    fs::write(dir.join("source/src/b.txt"), "beta=1\n").map_err(|e| e.to_string())?;
    fs::write(
        dir.join("evaluator.toml"),
        "[[commands]]\nid = \"behavior\"\nprogram = \"python3\"\nargs = [\"{evaluator}/check.py\", \"{workspace}\", \"{evaluator}/expected.json\"]\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("evaluator/expected.json"),
        "{\"src/a.txt\": \"A2\\n\", \"src/b.txt\": \"B2\\n\"}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("evaluator/check.py"),
        "import json, sys\nfrom pathlib import Path\n\nws = Path(sys.argv[1])\nexpected = json.loads(Path(sys.argv[2]).read_text())\nfor rel, want in expected.items():\n    p = ws / rel\n    if not p.is_file():\n        raise SystemExit(f'missing file {rel}')\n    got = p.read_text()\n    if got.strip() != want.strip():\n        raise SystemExit(f'{rel} has {got!r}, expected {want!r}')\nprint('behavior check passed')\n",
    )
    .map_err(|e| e.to_string())?;
    Ok(dir)
}

pub(crate) fn resolve_independent_fixture(
    data_dir: &Path,
    fixture_dir: Option<&str>,
) -> Result<IndependentFixture, String> {
    if let Some(raw) = fixture_dir.map(str::trim).filter(|s| !s.is_empty()) {
        let dir = PathBuf::from(raw);
        return load_independent_fixture(&dir)
            .map_err(|e| format!("加载 fixture 失败（{}）: {e}", dir.display()));
    }
    // Prefer the repository's canonical concurrent-edits fixture when running inside the repo checkout.
    let repo_fixture = crate::host_runtime::crate_root().join("benchmarks/fixtures/foundation/concurrent-edits");
    let chosen = if repo_fixture.join("fixture.toml").is_file() {
        repo_fixture
    } else {
        write_builtin_independent_fixture(data_dir)?
    };
    load_independent_fixture(&chosen).map_err(|e| format!("加载内置 fixture 失败: {e}"))
}

pub(crate) fn default_fixture_display_dir(data_dir: &Path) -> String {
    let repo_fixture = crate::host_runtime::crate_root().join("benchmarks/fixtures/foundation/concurrent-edits");
    if repo_fixture.join("fixture.toml").is_file() {
        repo_fixture.to_string_lossy().into_owned()
    } else {
        data_dir
            .join("evolution-fixtures/concurrent-edits")
            .to_string_lossy()
            .into_owned()
    }
}

pub(crate) fn model_ref_for_replay(data_dir: &Path) -> Option<ModelRef> {
    let (models, _providers) = crate::ui_settings::load_models(data_dir);
    models
        .first()
        .map(|m| ModelRef {
            provider: m.provider.clone(),
            id: m.id.clone(),
        })
}

// ---------------------------------------------------------------------------
// L2 Subject: real Pi session replay inside an isolated fixture copy
// ---------------------------------------------------------------------------

pub(crate) struct PiReplaySubject {
    pub data_dir: PathBuf,
    pub subject_id: String,
    pub kind: forge_application::SubjectKind,
    pub system_extra: String,
    pub extra_skills: Vec<String>,
    pub model: Option<ModelRef>,
    pub timeout: Duration,
}

fn fixture_gateway(workspace: &Path, data_dir: &Path) -> Result<Arc<forge_tools::ToolGateway>, String> {
    scoped_gateway_with_storage(
        workspace,
        data_dir,
        WritePolicy::Allow,
        Some(vec!["**".into()]),
        SandboxTier::Workspace,
        None,
        None,
    )
}

#[async_trait::async_trait]
impl SubjectRuntime for PiReplaySubject {
    fn id(&self) -> &str {
        &self.subject_id
    }

    fn kind(&self) -> forge_application::SubjectKind {
        self.kind
    }

    async fn run(&self, request: &forge_application::SubjectRequest) -> Result<forge_application::SubjectExecution, forge_domain::ForgeError> {
        self.run_in_workspace(&request.workspace, &request.prompt).await
    }
}

impl PiReplaySubject {
    pub(crate) async fn run_in_workspace(
        &self,
        workspace: &Path,
        prompt: &str,
    ) -> Result<forge_application::SubjectExecution, forge_domain::ForgeError> {
        let started = Instant::now();
        let session_id = format!("evo-replay-{}", unique_tag());
        let plugins = forge_tools::PluginTools::load(&self.data_dir);
        let mut tools: Vec<String> = forge_tools::session_tool_names(&plugins)
            .into_iter()
            .filter(|t| !t.starts_with("mcp_"))
            .collect();
        tools.sort();
        tools.dedup();

        let gateway = fixture_gateway(workspace, &self.data_dir)
            .map_err(forge_domain::ForgeError::Other)?;
        tool_router()
            .register(&session_id, gateway)
            .map_err(forge_domain::ForgeError::Other)?;

        let skill_registry = crate::skills::load_registry(&self.data_dir).ok();
        let mut skills_text = String::new();
        if let Some(registry) = &skill_registry {
            for sid in &self.extra_skills {
                if let Some(skill) = registry.skills.iter().find(|s| &s.id == sid) {
                    skills_text.push_str(&format!("\n[Skill: {sid}]\n{}\n", skill.content));
                }
            }
        }

        let system_prompt = format!(
            "You are Forge's software engineering agent working on a task in an isolated repository.\n{}\n{}\nRules:\n- Use file tools (read_file, edit_file, write_file, list_files, run_command) directly.\n- Complete the requested change; do not ask questions.\n- Reply with a concise summary when done.",
            if self.system_extra.trim().is_empty() {
                "Follow standard engineering practices."
            } else {
                self.system_extra.trim()
            },
            skills_text
        );
        let spec = SessionSpec {
            session_id: session_id.clone(),
            workspace_id: format!("evo-replay-{}", self.subject_id),
            cwd: workspace.to_string_lossy().into_owned(),
            system_prompt,
            model: self.model.clone(),
            thinking_level: None,
            skills: Vec::new(),
            tools,
            custom_tools: Vec::new(),
            persistence: None,
        };
        let invocation_id = format!("inv-{}", session_id);
        let data_dir = self.data_dir.clone();
        let timeout = self.timeout;
        let result = run_prompt_session(
            &data_dir,
            spec,
            &invocation_id,
            prompt,
            Vec::new(),
            timeout,
            |_method, _params, _state| LoopControl::Continue,
            |_state| None,
        )
        .await;
        tool_router().unregister(&session_id);
        let duration_ms = started.elapsed().as_millis() as u64;

        let mut self_reported = BTreeMap::new();
        match result {
            Ok(state) => {
                self_reported.insert("tokens".to_string(), state.usage.total_tokens() as f64);
                self_reported.insert("cost_usd".to_string(), state.usage.cost_usd);
                let ok = state.failure.is_none();
                Ok(forge_application::SubjectExecution {
                    success: ok,
                    exit_code: if ok { Some(0) } else { Some(1) },
                    duration_ms,
                    stdout_tail: tail_str(&state.text, 2000),
                    stderr_tail: state.failure.unwrap_or_default(),
                    self_reported,
                })
            }
            Err(err) => Ok(forge_application::SubjectExecution {
                success: false,
                exit_code: None,
                duration_ms,
                stdout_tail: String::new(),
                stderr_tail: err,
                self_reported,
            }),
        }
    }
}

fn tail_str(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}

// ---------------------------------------------------------------------------
// Shared harness comparison runner: LabHarness + record_sample + compare_experiment
// ---------------------------------------------------------------------------

pub(crate) fn promotion_policy_for_replay(min_pairs: usize) -> PromotionPolicy {
    PromotionPolicy {
        min_paired_samples: min_pairs.max(1),
        allow_new_regressions: 0,
        require_independent_acceptance: true,
        requires_approval: true,
        min_relative_improvement: 0.05,
        primary_metric: "duration_ms".into(),
    }
}

pub(crate) struct SampleSummaryRow {
    pub variant_id: String,
    pub repetition: u32,
    #[allow(dead_code)]
    pub execution_success: bool,
    pub checks_passed: bool,
    pub task_success: bool,
    pub duration_ms: u64,
    pub tokens: f64,
    pub detail: Value,
}

pub(crate) async fn run_harness_pair(
    evo: &EvolutionService,
    experiment_id: &str,
    fixture: &IndependentFixture,
    runs_root: &Path,
    prompt: &str,
    baseline: &dyn SubjectRuntime,
    candidate: &dyn SubjectRuntime,
    reps: usize,
    log: &Arc<dyn Fn(&str) + Send + Sync>,
) -> Result<(Vec<SampleSummaryRow>, String), String> {
    let mut rows = Vec::new();
    let harness = LabHarness;
    for rep in 0..reps {
        for (variant_id, subject) in [("baseline", baseline), ("candidate", candidate)] {
            let ws = runs_root.join(format!("{variant_id}-{}", rep + 1));
            if ws.exists() {
                fs::remove_dir_all(&ws).map_err(|e| format!("清理实验工作区失败: {e}"))?;
            }
            prepare_fixture_workspace(fixture, &ws)
                .map_err(|e| format!("准备 fixture 工作区失败: {e}"))?;
            log(&format!(
                "第 {}/{} 轮 {}：运行真实 subject（{}）…",
                rep + 1,
                reps,
                variant_id,
                subject.id()
            ));
            let evaluation = harness
                .evaluate(subject, fixture, &ws, prompt)
                .await
                .map_err(|e| format!("LabHarness 评测失败: {e}"))?;
            let outcome = &evaluation.outcome;
            let tokens = evaluation
                .self_reported
                .get("tokens")
                .copied()
                .unwrap_or(0.0);
            let cost = evaluation
                .self_reported
                .get("cost_usd")
                .copied()
                .unwrap_or(0.0);
            let metrics = json!({
                "tokens": tokens,
                "cost_usd": cost,
                "wall_duration_ms": evaluation.wall_duration_ms,
                "check_ids": outcome.checks.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
                "subject_stderr_tail": evaluation.execution.stderr_tail.chars().take(800).collect::<String>(),
            });
            evo.record_sample(
                experiment_id,
                &fixture.id,
                variant_id,
                rep as u32,
                outcome.execution_success,
                outcome.checks_passed,
                outcome.task_success,
                evaluation.wall_duration_ms.max(1),
                metrics,
                Some("local-isolated-fixture"),
                Some("real-subject"),
            )
            .map_err(|e| format!("写入实验样本失败: {e}"))?;
            log(&format!(
                "{} 第 {} 轮结果：task_success={} checks_passed={} 耗时 {}ms（{}）",
                variant_id,
                rep + 1,
                outcome.task_success,
                outcome.checks_passed,
                evaluation.wall_duration_ms,
                outcome
                    .checks
                    .iter()
                    .map(|c| format!("{}:{}", c.id, if c.success { "ok" } else { "fail" }))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            rows.push(SampleSummaryRow {
                variant_id: variant_id.to_string(),
                repetition: rep as u32,
                execution_success: outcome.execution_success,
                checks_passed: outcome.checks_passed,
                task_success: outcome.task_success,
                duration_ms: evaluation.wall_duration_ms,
                tokens,
                detail: json!({
                    "checks": outcome.checks.iter().map(|c| json!({
                        "id": c.id, "success": c.success, "exitCode": c.exit_code, "outputTail": tail_str(&c.output_tail, 600)
                    })).collect::<Vec<_>>(),
                    "stdoutTail": tail_str(&evaluation.execution.stdout_tail, 800),
                    "stderrTail": tail_str(&evaluation.execution.stderr_tail, 800),
                }),
            });
        }
    }

    let policy = promotion_policy_for_replay(reps);
    let comparison = evo
        .compare_experiment(experiment_id, "baseline", "candidate", &policy)
        .map_err(|e| format!("compare_experiment 失败: {e}"))?;

    let final_decision =
        forge_application::evolution::replay_promotion_decision(&comparison, &policy);
    if final_decision != comparison.decision {
        evo.persist_experiment_decision(experiment_id, final_decision.clone())
            .map_err(|e| e.to_string())?;
        log("评审说明：独立评测无质量/安全回归且样本充足，未达默认 5% 提速阈值，转人工审阅（不会误拒好规则）。");
    }

    Ok((rows, format!("{:?}", final_decision)))
}

pub(crate) fn decision_label(decision: &str) -> &'static str {
    match decision {
        "Promote" | "PromoteLimitedScope" => "建议采纳（通过且无回归）",
        "RequireHumanReview" => "待人工审阅（无回归，需你拍板）",
        "RequireMoreSamples" => "样本不足，需继续评测",
        "Reject" => "评测未通过（有回归或未达标，已退回）",
        _ => "结果不明确",
    }
}

fn summarize_samples(rows: &[SampleSummaryRow], variant: &str) -> Value {
    let selected: Vec<&SampleSummaryRow> = rows.iter().filter(|r| r.variant_id == variant).collect();
    let n = selected.len().max(1) as f64;
    let pass_rate = selected.iter().filter(|r| r.task_success).count() as f64 / n;
    let checks_rate = selected.iter().filter(|r| r.checks_passed).count() as f64 / n;
    let avg_ms = selected.iter().map(|r| r.duration_ms as f64).sum::<f64>() / n;
    let avg_tokens = selected.iter().map(|r| r.tokens).sum::<f64>() / n;
    json!({
        "runs": selected.len(),
        "taskSuccessRate": pass_rate,
        "checksPassRate": checks_rate,
        "avgDurationMs": avg_ms.round(),
        "avgTokens": avg_tokens.round(),
        "samples": selected.iter().map(|r| json!({
            "repetition": r.repetition + 1,
            "taskSuccess": r.task_success,
            "checksPassed": r.checks_passed,
            "durationMs": r.duration_ms,
            "tokens": r.tokens,
            "detail": r.detail,
        })).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// L2 session replay entry
// ---------------------------------------------------------------------------

fn variant_parts(
    spec: &forge_application::evolution::ExperimentVariantSpec,
    skill_registry: Option<&forge_context::SkillRegistry>,
) -> (String, Vec<String>) {
    let mut extra = String::new();
    for (id, body) in &spec.skill_blocks {
        extra.push_str(&format!("\n[Active skill: {id}]\n{body}\n"));
    }
    for rule in &spec.rule_blocks {
        extra.push_str(&format!("\n{rule}\n"));
    }
    if !spec.extra_instructions.trim().is_empty() {
        extra.push_str(&format!("\n{}\n", spec.extra_instructions));
    }
    if let Some(budget) = spec.context_budget {
        extra.push_str(&format!(
            "\n[Context budget] max_total_tokens={budget}; prefer targeted reads and compact outputs.\n"
        ));
    }
    let mut skill_ids: Vec<String> = Vec::new();
    if let Some(reg) = skill_registry {
        for (id, _) in &spec.skill_blocks {
            if reg.skills.iter().any(|s| &s.id == id) && !skill_ids.contains(id) {
                skill_ids.push(id.clone());
            }
        }
    }
    (extra, skill_ids)
}

pub(crate) fn start_replay_job(
    data_dir: PathBuf,
    proposal_id: String,
    fixture_dir: Option<String>,
    reps: Option<usize>,
    model_ref: Option<ModelRef>,
) -> Result<Value, String> {
    // Synchronous preflight so bad proposal/fixture fails immediately in the UI.
    let probe = Forge::open(&data_dir).map_err(|e| format!("打开 Forge 失败: {e}"))?;
    let evo = EvolutionService::new(probe.storage.clone(), data_dir.clone());
    let proposal = evo
        .get_proposal(&proposal_id)
        .map_err(|e| e.to_string())?;
    if proposal.proposed_change.get("code_patch").is_some() {
        return Err("该提案是 Forge 源码补丁（code_patch），请点击「沙箱构建并评测代码补丁」".into());
    }
    let _fixture = resolve_independent_fixture(&data_dir, fixture_dir.as_deref())?;
    drop(probe);

    let job_id = start_job("replay", &proposal.id.as_str(), move |log| async move {
        let forge = Arc::new(Forge::open(&data_dir).map_err(|e| format!("打开 Forge 失败: {e}"))?);
        let evo = EvolutionService::new(forge.storage.clone(), data_dir.clone());
        let proposal = evo.get_proposal(&proposal_id).map_err(|e| e.to_string())?;
        let fixture = resolve_independent_fixture(&data_dir, fixture_dir.as_deref())?;
        let prompt = fixture
            .request_text
            .clone()
            .or_else(|| fixture.request_file.as_ref().and_then(|p| fs::read_to_string(p).ok()))
            .unwrap_or_else(|| "Complete the requested change in the repository.".into());

        let base_model = model_ref
            .clone()
            .or_else(|| model_ref_for_replay(&data_dir))
            .map(|m| (m.provider, m.id));
        let base_spec = forge_application::evolution::variant_spec_for_proposal(&proposal, false, base_model.clone());
        let cand_spec = forge_application::evolution::variant_spec_for_proposal(&proposal, true, base_model.clone());
        let registry = crate::skills::load_registry(&data_dir).ok();
        let (base_extra, _base_skills) = variant_parts(&base_spec, registry.as_ref());
        let (cand_extra, cand_skills) = variant_parts(&cand_spec, registry.as_ref());
        let note = format!(
            "{} 对照：baseline 注入 {} 字提示 / candidate 注入 {} 字提示（模型一致：{}）",
            proposal.target_kind.as_str(),
            base_extra.len(),
            cand_extra.len(),
            cand_spec
                .model
                .as_ref()
                .map(|(p, m)| format!("{p}/{m}"))
                .unwrap_or_else(|| "默认".into())
        );
        log(&format!("实验设计：{note}"));

        let experiment = evo
            .create_experiment(
                &proposal.id.as_str(),
                json!({
                    "kind": "session_replay",
                    "fixtureId": fixture.id,
                    "fixtureDir": fixture.dir.to_string_lossy(),
                    "evaluator_fingerprint": fixture.evaluator_fingerprint,
                    "design": note,
                    "subject": "Pi session (desktop runtime) + LabHarness independent evaluator",
                }),
            )
            .map_err(|e| format!("创建实验记录失败: {e}"))?;
        let experiment_id = experiment.id.as_str().to_string();

        let model = cand_spec
            .model
            .as_ref()
            .map(|(p, m)| ModelRef { provider: p.clone(), id: m.clone() })
            .or_else(|| model_ref_for_replay(&data_dir));
        log(&format!(
            "使用模型：{}（每轮独立隔离工作区，样本全部来自真实 Pi 会话 + 独立检查脚本）",
            model
                .as_ref()
                .map(|m| format!("{}/{}", m.provider, m.id))
                .unwrap_or_else(|| "Pi 默认".into())
        ));

        let baseline_subject = PiReplaySubject {
            data_dir: data_dir.clone(),
            subject_id: "baseline".into(),
            kind: forge_application::SubjectKind::Replay,
            system_extra: String::new(),
            extra_skills: Vec::new(),
            model: base_model
                .as_ref()
                .map(|(p, m)| ModelRef { provider: p.clone(), id: m.clone() })
                .or_else(|| model_ref_for_replay(&data_dir)),
            timeout: Duration::from_secs(fixture.timeout_seconds.clamp(90, 600)),
        };
        let candidate_subject = PiReplaySubject {
            data_dir: data_dir.clone(),
            subject_id: "candidate".into(),
            kind: forge_application::SubjectKind::Replay,
            system_extra: cand_extra,
            extra_skills: cand_skills,
            model,
            timeout: Duration::from_secs(fixture.timeout_seconds.clamp(90, 600)),
        };
        let runs_root = data_dir
            .join("evolution-runs")
            .join(&experiment_id);
        fs::create_dir_all(&runs_root).map_err(|e| format!("创建实验目录失败: {e}"))?;

        let (rows, decision) = run_harness_pair(
            &evo,
            &experiment_id,
            &fixture,
            &runs_root,
            &prompt,
            &baseline_subject,
            &candidate_subject,
            reps.unwrap_or(1).clamp(1, 3),
            &log,
        )
        .await?;

        Ok(json!({
            "experimentId": experiment_id,
            "proposalId": proposal.id.as_str(),
            "kind": "session_replay",
            "decision": decision,
            "decisionLabel": decision_label(&decision),
            "design": note,
            "fixtureId": fixture.id,
            "baseline": summarize_samples(&rows, "baseline"),
            "candidate": summarize_samples(&rows, "candidate"),
        }))
    })?;
    Ok(json!({ "jobId": job_id, "status": "running" }))
}

// ---------------------------------------------------------------------------
// L2 Workflow pipeline & verify-level consumers (global scope "*" and project scope)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn builtin_independent_fixture_loads_and_evaluates() {
        use forge_protocol::tools::{ToolExecuteParams, ToolHandler};

        let root = std::env::temp_dir().join(format!("forge-evo-fixture-{}", unique_tag()));
        fs::create_dir_all(&root).unwrap();
        let dir = write_builtin_independent_fixture(&root).unwrap();
        let fixture = load_independent_fixture(&dir).unwrap();
        assert_eq!(fixture.id, "concurrent-edits");
        assert_eq!(fixture.checks.len(), 1);
        let workspace = root.join("workspace");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        let gateway = fixture_gateway(&workspace, &root).unwrap();
        let write = |path: &str| ToolExecuteParams {
            session_id: "replay".into(),
            invocation_id: "turn".into(),
            tool_call_id: "write".into(),
            name: "write_file".into(),
            arguments: json!({"path": path, "content": "ok"}),
        };
        assert!(gateway.execute(write("src/new.txt")).await.success);
        assert_eq!(fs::read_to_string(workspace.join("src/new.txt")).unwrap(), "ok");
        assert!(!gateway.execute(write("../outside.txt")).await.success);
        assert!(!root.join("outside.txt").exists());
        let _ = fs::remove_dir_all(root);
    }

}
