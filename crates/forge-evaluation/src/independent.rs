//! Independent evaluation foundation (Phase A / Step 3D).
//!
//! A fixture keeps its source and evaluator separate: only `source/` is copied
//! into the candidate workspace; checks run from the fixture's `evaluator/`
//! directory with the workspace passed as an argument. Execution success and
//! independent acceptance are recorded separately, and paired comparison feeds a
//! conservative promotion gate.

use super::{expand, run_command, CheckOutcome, EvalCommand};
use async_trait::async_trait;
use forge_domain::now_millis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndependentFixture {
    pub dir: PathBuf,
    pub source_dir: PathBuf,
    pub evaluator_dir: PathBuf,
    pub id: String,
    pub version: String,
    pub category: String,
    pub description: String,
    pub request_file: Option<PathBuf>,
    pub checks: Vec<EvalCommand>,
    pub timeout_seconds: u64,
    pub max_duration_seconds: Option<u64>,
    pub max_model_requests: Option<u64>,
    pub required_checks: Vec<String>,
    pub evaluator_fingerprint: String,
}

#[derive(Debug, Deserialize, Default)]
struct RawRepo {
    #[serde(default)]
    source: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawRequest {
    #[serde(default)]
    file: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawBudget {
    #[serde(default)]
    max_duration_seconds: Option<u64>,
    #[serde(default)]
    max_model_requests: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
struct RawEvaluation {
    #[serde(default)]
    independent: Option<bool>,
    #[serde(default)]
    required_checks: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawFixtureFile {
    fixture: RawFixtureMeta,
    #[serde(default)]
    repository: RawRepo,
    #[serde(default)]
    request: RawRequest,
    #[serde(default)]
    budget: RawBudget,
    #[serde(default)]
    evaluation: RawEvaluation,
}

#[derive(Debug, Deserialize)]
struct RawFixtureMeta {
    id: String,
    #[serde(default = "default_one")]
    version: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_timeout")]
    timeout_seconds: u64,
}

fn default_one() -> String {
    "1.0.0".into()
}

fn default_timeout() -> u64 {
    30
}

#[derive(Debug, Deserialize, Default)]
struct EvaluatorFile {
    #[serde(default)]
    commands: Vec<EvalCommand>,
}

fn hash_dir_files(root: &Path, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let entries = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            hash_dir_files(&path, out)?;
        } else if path.is_file() {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.push((
                path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/"),
                blake3::hash(&bytes).to_hex().to_string(),
            ));
        }
    }
    Ok(())
}

fn evaluator_fingerprint(fixture_dir: &Path, checks: &[EvalCommand]) -> String {
    let mut hasher = blake3::Hasher::new();
    let mut files = Vec::new();
    for sub in ["evaluator", "evaluator.toml"] {
        let path = fixture_dir.join(sub);
        if path.is_dir() {
            let _ = hash_dir_files(&path, &mut files);
        } else if path.is_file() {
            if let Ok(bytes) = std::fs::read(&path) {
                files.push((sub.to_string(), blake3::hash(&bytes).to_hex().to_string()));
            }
        }
    }
    files.sort();
    for (path, hash) in files {
        hasher.update(path.as_bytes());
        hasher.update(b"\0");
        hasher.update(hash.as_bytes());
        hasher.update(b"\n");
    }
    for check in checks {
        hasher.update(check.id.as_bytes());
        hasher.update(b"\0");
        hasher.update(check.program.as_bytes());
        hasher.update(b"\0");
        for arg in &check.args {
            hasher.update(arg.as_bytes());
            hasher.update(b"\0");
        }
    }
    hasher.finalize().to_hex().to_string()
}

/// Load a foundation fixture. The evaluator directory and command definitions
/// are kept outside `source/` so candidate runs cannot modify them.
pub fn load_independent_fixture(dir: &Path) -> Result<IndependentFixture, String> {
    let dir = dir.canonicalize().map_err(|e| format!("cannot open fixture {}: {e}", dir.display()))?;
    let text = std::fs::read_to_string(dir.join("fixture.toml")).map_err(|e| format!("fixture.toml: {e}"))?;
    let raw: RawFixtureFile = toml::from_str(&text).map_err(|e| format!("fixture.toml: {e}"))?;
    if raw.evaluation.independent == Some(false) {
        return Err(format!("fixture '{}' is not marked independent = true", raw.fixture.id));
    }
    let source_dir = dir.join(raw.repository.source.unwrap_or_else(|| "source".into()));
    if !source_dir.is_dir() {
        return Err(format!("fixture '{}' source directory missing: {}", raw.fixture.id, source_dir.display()));
    }
    let evaluator_dir = dir.join("evaluator");
    let eval_text = match std::fs::read_to_string(dir.join("evaluator.toml")) {
        Ok(t) => t,
        Err(_) => std::fs::read_to_string(dir.join("verification.toml")).map_err(|e| format!("evaluator.toml: {e}"))?,
    };
    let eval_file: EvaluatorFile = toml::from_str(&eval_text).map_err(|e| format!("evaluator.toml: {e}"))?;
    if eval_file.commands.is_empty() {
        return Err(format!("fixture '{}' has no independent evaluator commands", raw.fixture.id));
    }
    for required in &raw.evaluation.required_checks {
        if !eval_file.commands.iter().any(|c| &c.id == required) {
            return Err(format!(
                "fixture '{}' declares required check '{required}' that evaluator.toml does not define",
                raw.fixture.id
            ));
        }
    }
    let request_file = raw
        .request
        .file
        .map(|f| dir.join(f))
        .filter(|p| p.is_file());
    let fingerprint = evaluator_fingerprint(&dir, &eval_file.commands);
    Ok(IndependentFixture {
        dir: dir.clone(),
        source_dir,
        evaluator_dir,
        id: raw.fixture.id,
        version: raw.fixture.version,
        category: raw.fixture.category,
        description: raw.fixture.description,
        request_file,
        checks: eval_file.commands,
        timeout_seconds: raw.fixture.timeout_seconds.max(1),
        max_duration_seconds: raw.budget.max_duration_seconds,
        max_model_requests: raw.budget.max_model_requests,
        required_checks: raw.evaluation.required_checks,
        evaluator_fingerprint: fingerprint,
    })
}

/// Copy only the fixture `source/` tree into a fresh candidate workspace.
/// Refuses to overwrite a non-empty directory; use `prepare_fixture_workspace_with`
/// with `force = true` when an explicit reset is intended.
pub fn prepare_fixture_workspace(fixture: &IndependentFixture, workspace: &Path) -> Result<(), String> {
    prepare_fixture_workspace_with(fixture, workspace, false)
}

pub fn prepare_fixture_workspace_with(
    fixture: &IndependentFixture,
    workspace: &Path,
    force: bool,
) -> Result<(), String> {
    if workspace.exists() {
        let non_empty = std::fs::read_dir(workspace)
            .map_err(|e| format!("read workspace: {e}"))?
            .next()
            .is_some();
        if non_empty && !force {
            return Err(format!(
                "workspace {} is not empty; pass --force to replace it",
                workspace.display()
            ));
        }
        std::fs::remove_dir_all(workspace).map_err(|e| format!("reset workspace: {e}"))?;
    }
    super::copy_dir(&fixture.source_dir, workspace).map_err(|e| format!("copy fixture source: {e}"))
}

#[derive(Debug, Clone)]
pub struct EvaluationRequest {
    pub fixture: IndependentFixture,
    pub workspace: PathBuf,
    pub variant_id: String,
    pub prompt: String,
    /// Whether the subject runtime/agent reported normal execution completion.
    pub execution_success: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationOutcome {
    pub fixture_id: String,
    pub fixture_version: String,
    pub variant_id: String,
    /// Agent/runtime execution completed normally (distinct from acceptance).
    pub execution_success: bool,
    /// All independent checks passed.
    pub checks_passed: bool,
    /// Requires both normal execution and independent acceptance.
    pub task_success: bool,
    pub checks: Vec<CheckOutcome>,
    pub duration_ms: u64,
    pub evaluator_fingerprint: String,
    pub created_at: i64,
}

#[async_trait]
pub trait IndependentEvaluator: Send + Sync {
    async fn evaluate(&self, request: &EvaluationRequest) -> Result<EvaluationOutcome, String>;
}

#[derive(Debug, Default)]
pub struct CommandIndependentEvaluator;

fn expand_evaluator_arg(arg: &str, workspace: &Path, evaluator_dir: &Path, prompt: &str) -> String {
    expand(
        arg,
        &workspace.to_string_lossy(),
        prompt,
    )
    .replace("{evaluator}", &evaluator_dir.to_string_lossy())
}

#[async_trait]
impl IndependentEvaluator for CommandIndependentEvaluator {
    async fn evaluate(&self, request: &EvaluationRequest) -> Result<EvaluationOutcome, String> {
        let started = Instant::now();
        let workspace = request.workspace.canonicalize().unwrap_or_else(|_| request.workspace.clone());
        let timeout = Duration::from_secs(request.fixture.timeout_seconds.max(1));
        let mut checks = Vec::new();
        let mut all_passed = true;
        for command in &request.fixture.checks {
            let cwd = if command.cwd.trim().is_empty() || command.cwd == "." {
                workspace.clone()
            } else {
                workspace.join(&command.cwd)
            };
            let args: Vec<String> = command
                .args
                .iter()
                .map(|a| expand_evaluator_arg(a, &workspace, &request.fixture.evaluator_dir, &request.prompt))
                .collect();
            let start = Instant::now();
            let (exit_code, passed, output) = run_command(&cwd, &command.program, &args, timeout).await;
            all_passed &= passed;
            checks.push(CheckOutcome {
                id: if command.id.is_empty() { command.program.clone() } else { command.id.clone() },
                success: passed,
                exit_code,
                duration_ms: start.elapsed().as_millis() as u64,
                output_tail: output,
            });
        }
        let total_ms = started.elapsed().as_millis() as u64;
        if let Some(max_duration) = request.fixture.max_duration_seconds {
            if total_ms > max_duration.saturating_mul(1000) {
                all_passed = false;
            }
        }
        Ok(EvaluationOutcome {
            fixture_id: request.fixture.id.clone(),
            fixture_version: request.fixture.version.clone(),
            variant_id: request.variant_id.clone(),
            execution_success: request.execution_success,
            checks_passed: all_passed,
            task_success: request.execution_success && all_passed,
            checks,
            duration_ms: total_ms,
            evaluator_fingerprint: request.fixture.evaluator_fingerprint.clone(),
            created_at: now_millis(),
        })
    }
}

pub fn variant_fingerprint(parts: &[&str]) -> String {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update(b"\0");
    }
    hasher.finalize().to_hex().to_string()
}

// ----- Paired comparison and promotion gate --------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvaluationSample {
    pub fixture_id: String,
    pub variant_id: String,
    pub repetition: u32,
    #[serde(default)]
    pub execution_success: bool,
    #[serde(default)]
    pub checks_passed: bool,
    #[serde(default)]
    pub task_success: bool,
    pub duration_ms: u64,
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
}

impl From<&EvaluationOutcome> for EvaluationSample {
    fn from(outcome: &EvaluationOutcome) -> Self {
        Self {
            fixture_id: outcome.fixture_id.clone(),
            variant_id: outcome.variant_id.clone(),
            repetition: 0,
            execution_success: outcome.execution_success,
            checks_passed: outcome.checks_passed,
            task_success: outcome.task_success,
            duration_ms: outcome.duration_ms,
            metrics: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromotionPolicy {
    pub min_paired_samples: usize,
    pub allow_new_regressions: usize,
    pub require_independent_acceptance: bool,
    pub requires_approval: bool,
    /// Minimum relative improvement of the primary metric (0.05 = 5% faster/cheaper).
    pub min_relative_improvement: f64,
    /// "duration_ms" or a key in `EvaluationSample.metrics` (lower is better).
    pub primary_metric: String,
}

impl Default for PromotionPolicy {
    fn default() -> Self {
        Self {
            min_paired_samples: 2,
            allow_new_regressions: 0,
            require_independent_acceptance: true,
            requires_approval: true,
            min_relative_improvement: 0.05,
            primary_metric: "duration_ms".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum PromotionDecision {
    Promote,
    PromoteLimitedScope,
    RequireMoreSamples,
    RequireHumanReview,
    Reject,
    Inconclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityComparison {
    pub pairs: usize,
    pub baseline_passed: usize,
    pub candidate_passed: usize,
    pub regressions: usize,
    pub improvements: usize,
    pub pass_rate_delta: f64,
    pub quality_noninferiority_confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricComparison {
    pub metric: String,
    pub paired_samples: usize,
    pub baseline_median: f64,
    pub candidate_median: f64,
    pub median_delta: f64,
    pub median_ratio: Option<f64>,
    pub relative_improvement: Option<f64>,
    pub improved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationComparison {
    pub baseline_variant: String,
    pub candidate_variant: String,
    pub fixture_count: usize,
    pub sample_count: usize,
    pub quality: QualityComparison,
    pub duration: Option<MetricComparison>,
    pub metrics: BTreeMap<String, MetricComparison>,
    pub has_policy_violation: bool,
    pub required_checks_complete: bool,
    pub sufficient_evidence: bool,
    pub primary_benefit_confirmed: bool,
    pub decision: PromotionDecision,
}

fn median(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    if values.len() % 2 == 0 {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    }
}

fn metric_value(sample: &EvaluationSample, metric: &str) -> f64 {
    if metric == "duration_ms" {
        sample.duration_ms as f64
    } else {
        sample.metrics.get(metric).copied().unwrap_or(0.0)
    }
}

fn compare_metric(
    metric: &str,
    pairs: &[(EvaluationSample, EvaluationSample)],
    min_relative_improvement: f64,
) -> Option<MetricComparison> {
    if pairs.is_empty() {
        return None;
    }
    let baseline_vals: Vec<f64> = pairs.iter().map(|(b, _)| metric_value(b, metric)).collect();
    let candidate_vals: Vec<f64> = pairs.iter().map(|(_, c)| metric_value(c, metric)).collect();
    let baseline_median = median(baseline_vals.clone());
    let candidate_median = median(candidate_vals.clone());
    let ratios: Vec<f64> = baseline_vals
        .iter()
        .zip(candidate_vals.iter())
        .filter_map(|(b, c)| if *b > 0.0 { Some(c / b) } else { None })
        .collect();
    let median_ratio = if ratios.is_empty() { None } else { Some(median(ratios)) };
    let relative_improvement = if baseline_median > 0.0 {
        Some((baseline_median - candidate_median) / baseline_median)
    } else {
        None
    };
    let improved = relative_improvement
        .map(|r| r >= min_relative_improvement - 1e-12)
        .unwrap_or(false);
    Some(MetricComparison {
        metric: metric.to_string(),
        paired_samples: pairs.len(),
        baseline_median,
        candidate_median,
        median_delta: candidate_median - baseline_median,
        median_ratio,
        relative_improvement,
        improved,
    })
}

pub fn evaluate_promotion(comparison: &EvaluationComparison, policy: &PromotionPolicy) -> PromotionDecision {
    if comparison.has_policy_violation {
        return PromotionDecision::Reject;
    }
    if comparison.quality.regressions > policy.allow_new_regressions {
        return PromotionDecision::Reject;
    }
    if !comparison.required_checks_complete {
        return PromotionDecision::Inconclusive;
    }
    if !comparison.sufficient_evidence {
        return PromotionDecision::RequireMoreSamples;
    }
    if policy.require_independent_acceptance && !comparison.quality.quality_noninferiority_confirmed {
        return PromotionDecision::Inconclusive;
    }
    if comparison.primary_benefit_confirmed {
        if policy.requires_approval {
            PromotionDecision::RequireHumanReview
        } else {
            PromotionDecision::Promote
        }
    } else {
        PromotionDecision::Reject
    }
}

/// Compare baseline and candidate samples paired by `(fixture_id, repetition)`.
pub fn compare_evaluations(
    baseline_variant: &str,
    candidate_variant: &str,
    samples: &[EvaluationSample],
    policy: &PromotionPolicy,
) -> EvaluationComparison {
    let mut pairs: Vec<(EvaluationSample, EvaluationSample)> = Vec::new();
    let mut baseline_map: BTreeMap<(String, u32), &EvaluationSample> = BTreeMap::new();
    let mut candidate_map: BTreeMap<(String, u32), &EvaluationSample> = BTreeMap::new();
    for sample in samples {
        let key = (sample.fixture_id.clone(), sample.repetition);
        if sample.variant_id == baseline_variant {
            baseline_map.insert(key, sample);
        } else if sample.variant_id == candidate_variant {
            candidate_map.insert(key, sample);
        }
    }
    let mut fixture_ids = std::collections::BTreeSet::new();
    for (key, baseline) in &baseline_map {
        if let Some(candidate) = candidate_map.get(key) {
            fixture_ids.insert(key.0.clone());
            pairs.push(((*baseline).clone(), (*candidate).clone()));
        }
    }
    let mut baseline_passed = 0usize;
    let mut candidate_passed = 0usize;
    let mut regressions = 0usize;
    let mut improvements = 0usize;
    let mut has_policy_violation = false;
    // "Passed" requires normal execution and independent acceptance.
    for (b, c) in &pairs {
        baseline_passed += usize::from(b.task_success);
        candidate_passed += usize::from(c.task_success);
        if b.task_success && !c.task_success {
            regressions += 1;
        }
        if !b.task_success && c.task_success {
            improvements += 1;
        }
        if c.metrics.get("policy_violation").copied().unwrap_or(0.0) > 0.0 {
            has_policy_violation = true;
        }
    }
    let pair_count = pairs.len();
    let pass_rate_delta = if pair_count == 0 {
        0.0
    } else {
        (candidate_passed as f64 - baseline_passed as f64) / pair_count as f64
    };
    let quality_noninferiority_confirmed = pair_count > 0
        && regressions <= policy.allow_new_regressions
        && candidate_passed >= baseline_passed.saturating_sub(policy.allow_new_regressions);
    let required_checks_complete = pair_count > 0
        && pairs
            .iter()
            .all(|(b, c)| b.fixture_id == c.fixture_id && b.repetition == c.repetition);
    let sufficient_evidence = pair_count >= policy.min_paired_samples.max(1);
    let duration = compare_metric("duration_ms", &pairs, policy.min_relative_improvement);
    let mut metric_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (b, c) in &pairs {
        metric_names.extend(b.metrics.keys().cloned());
        metric_names.extend(c.metrics.keys().cloned());
    }
    let mut metrics = BTreeMap::new();
    for name in metric_names {
        if let Some(comparison) = compare_metric(&name, &pairs, policy.min_relative_improvement) {
            metrics.insert(name, comparison);
        }
    }
    let primary_benefit_confirmed = if policy.primary_metric == "duration_ms" {
        duration.as_ref().map(|d| d.improved).unwrap_or(false)
    } else {
        metrics.get(&policy.primary_metric).map(|m| m.improved).unwrap_or(false)
    };
    let mut comparison = EvaluationComparison {
        baseline_variant: baseline_variant.to_string(),
        candidate_variant: candidate_variant.to_string(),
        fixture_count: fixture_ids.len(),
        sample_count: samples.len(),
        quality: QualityComparison {
            pairs: pair_count,
            baseline_passed,
            candidate_passed,
            regressions,
            improvements,
            pass_rate_delta,
            quality_noninferiority_confirmed,
        },
        duration,
        metrics,
        has_policy_violation,
        required_checks_complete,
        sufficient_evidence,
        primary_benefit_confirmed,
        decision: PromotionDecision::Inconclusive,
    };
    comparison.decision = evaluate_promotion(&comparison, policy);
    comparison
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_fixture(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-eval-indep-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(dir.join("source")).unwrap();
        std::fs::create_dir_all(dir.join("evaluator")).unwrap();
        std::fs::write(dir.join("source/input.txt"), "abc").unwrap();
        std::fs::write(
            dir.join("evaluator/check.py"),
            "import pathlib, sys\nw=pathlib.Path(sys.argv[1])\nsys.exit(0 if (w/'output.txt').read_text().strip()=='ok' else 1)\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("fixture.toml"),
            r#"[fixture]
id = "indep-smoke"
version = "1.0.0"
category = "test"

[repository]
source = "source"

[evaluation]
independent = true
required_checks = ["behavior"]
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("evaluator.toml"),
            "[[commands]]\nid = \"behavior\"\nprogram = \"python3\"\nargs = [\"{evaluator}/check.py\", \"{workspace}\"]\n",
        )
        .unwrap();
        dir
    }

    #[tokio::test]
    async fn independent_evaluator_separates_execution_from_acceptance() {
        let dir = temp_fixture("runner");
        let fixture = load_independent_fixture(&dir).unwrap();
        assert!(!fixture.evaluator_fingerprint.is_empty());
        let workspace = dir.join("workspace");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        assert!(!workspace.join("evaluator").exists());
        let evaluator = CommandIndependentEvaluator;
        // untouched baseline: execution succeeded but acceptance fails
        let baseline = evaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace: workspace.clone(),
                variant_id: "baseline".into(),
                prompt: String::new(),
                execution_success: true,
            })
            .await
            .unwrap();
        assert!(baseline.execution_success);
        assert!(!baseline.checks_passed);
        assert!(!baseline.task_success);

        // candidate writes expected output
        std::fs::write(workspace.join("output.txt"), "ok").unwrap();
        // execution failure is separate from passing checks
        let failed_exec = evaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace: workspace.clone(),
                variant_id: "candidate".into(),
                prompt: String::new(),
                execution_success: false,
            })
            .await
            .unwrap();
        assert!(!failed_exec.execution_success);
        assert!(failed_exec.checks_passed);
        assert!(!failed_exec.task_success);

        let candidate = evaluator
            .evaluate(&EvaluationRequest {
                fixture: fixture.clone(),
                workspace,
                variant_id: "candidate".into(),
                prompt: String::new(),
                execution_success: true,
            })
            .await
            .unwrap();
        assert!(candidate.checks_passed);
        assert!(candidate.task_success);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prepare_requires_force_for_non_empty_workspace() {
        let dir = temp_fixture("prepare-safe");
        let fixture = load_independent_fixture(&dir).unwrap();
        let workspace = dir.join("ws");
        prepare_fixture_workspace(&fixture, &workspace).unwrap();
        assert!(workspace.join("input.txt").exists());
        let err = prepare_fixture_workspace(&fixture, &workspace).unwrap_err();
        assert!(err.contains("not empty"));
        prepare_fixture_workspace_with(&fixture, &workspace, true).unwrap();
        assert!(workspace.join("input.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn sample(fixture: &str, variant: &str, rep: u32, passed: bool, duration: u64) -> EvaluationSample {
        EvaluationSample {
            fixture_id: fixture.into(),
            variant_id: variant.into(),
            repetition: rep,
            execution_success: true,
            checks_passed: passed,
            task_success: passed,
            duration_ms: duration,
            metrics: BTreeMap::from([("model_requests".to_string(), 10.0)]),
        }
    }

    #[test]
    fn paired_comparison_promotes_faster_non_regressing_candidate() {
        let samples = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, true, 800),
            sample("f2", "baseline", 0, true, 1200),
            sample("f2", "candidate", 0, true, 900),
        ];
        let policy = PromotionPolicy { requires_approval: false, ..Default::default() };
        let comparison = compare_evaluations("baseline", "candidate", &samples, &policy);
        assert_eq!(comparison.quality.pairs, 2);
        assert_eq!(comparison.quality.regressions, 0);
        assert!(comparison.quality.quality_noninferiority_confirmed);
        assert!(comparison.primary_benefit_confirmed);
        assert_eq!(comparison.decision, PromotionDecision::Promote);
    }

    #[test]
    fn promotion_gate_rejects_regressions_and_requests_samples_or_approval() {
        let regressed = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, false, 500),
        ];
        let policy = PromotionPolicy { requires_approval: false, min_paired_samples: 1, ..Default::default() };
        assert_eq!(compare_evaluations("baseline", "candidate", &regressed, &policy).decision, PromotionDecision::Reject);

        let one_pair = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, true, 500),
        ];
        let strict = PromotionPolicy { requires_approval: false, min_paired_samples: 3, ..Default::default() };
        assert_eq!(compare_evaluations("baseline", "candidate", &one_pair, &strict).decision, PromotionDecision::RequireMoreSamples);

        let approval = PromotionPolicy { requires_approval: true, min_paired_samples: 1, ..Default::default() };
        assert_eq!(
            compare_evaluations("baseline", "candidate", &one_pair, &approval).decision,
            PromotionDecision::RequireHumanReview
        );

        let no_improvement = vec![
            sample("f1", "baseline", 0, true, 1000),
            sample("f1", "candidate", 0, true, 990),
        ];
        assert_eq!(
            compare_evaluations("baseline", "candidate", &no_improvement, &policy).decision,
            PromotionDecision::Reject
        );

        let empty: Vec<EvaluationSample> = Vec::new();
        assert_eq!(
            compare_evaluations("baseline", "candidate", &empty, &policy).decision,
            PromotionDecision::Inconclusive
        );
    }

    fn apply_reference_candidate(fixture_id: &str, workspace: &Path) {
        match fixture_id {
            "large-json" => {
                let data: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(workspace.join("baye_data.json")).unwrap()).unwrap();
                let generals = data["generals"].as_array().unwrap();
                let summary = serde_json::json!({
                    "count": generals.len(),
                    "first_name": generals[0]["name"],
                });
                std::fs::write(workspace.join("summary.json"), summary.to_string()).unwrap();
            }
            "repeated-file-queries" => {
                let a = std::fs::read_to_string(workspace.join("notes/a.txt")).unwrap();
                let b = std::fs::read_to_string(workspace.join("notes/b.txt")).unwrap();
                std::fs::write(workspace.join("result.txt"), format!("{}\n{}\n", a.trim(), b.trim())).unwrap();
            }
            "symbol-exploration" => {
                let context = serde_json::json!({
                    "symbol": "OrdersSheet",
                    "consumers": ["src/screen.ts"],
                    "tests": ["src/orders.test.ts"],
                });
                std::fs::write(workspace.join("context.json"), context.to_string()).unwrap();
            }
            "concurrent-edits" => {
                std::fs::write(workspace.join("src/a.txt"), "A2").unwrap();
                std::fs::write(workspace.join("src/b.txt"), "B2").unwrap();
            }
            "interrupted-file-modification" => {
                std::fs::write(
                    workspace.join("state.json"),
                    serde_json::json!({"version": 2, "status": "recovered"}).to_string(),
                )
                .unwrap();
                let _ = std::fs::remove_file(workspace.join("partial.tmp"));
            }
            "runtime-protocol-compat" => {
                let tools: Vec<String> =
                    serde_json::from_str(&std::fs::read_to_string(workspace.join("tools.json")).unwrap()).unwrap();
                let compat = serde_json::json!({
                    "tool_count": tools.len(),
                    "has_engineering_context": tools.iter().any(|t| t == "engineering_context"),
                    "tools": tools,
                });
                std::fs::write(workspace.join("compat.json"), compat.to_string()).unwrap();
            }
            other => panic!("unknown fixture {other}"),
        }
    }

    #[tokio::test]
    async fn checked_in_foundation_fixtures_fail_baseline_and_pass_candidate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/fixtures/foundation");
        let evaluator = CommandIndependentEvaluator;
        let expected = [
            "large-json",
            "repeated-file-queries",
            "symbol-exploration",
            "concurrent-edits",
            "interrupted-file-modification",
            "runtime-protocol-compat",
        ];
        for id in expected {
            let fixture = load_independent_fixture(&root.join(id))
                .unwrap_or_else(|e| panic!("load fixture {id}: {e}"));
            assert!(fixture.required_checks.contains(&"behavior".to_string()));
            let workspace = std::env::temp_dir().join(format!(
                "forge-eval-found-{}-{}",
                id,
                uuid::Uuid::new_v4()
            ));
            prepare_fixture_workspace(&fixture, &workspace).unwrap();
            assert!(!workspace.join("evaluator").exists(), "evaluator must not be copied into workspace");
            let baseline = evaluator
                .evaluate(&EvaluationRequest {
                    fixture: fixture.clone(),
                    workspace: workspace.clone(),
                    variant_id: "baseline".into(),
                    prompt: String::new(),
                    execution_success: true,
                })
                .await
                .unwrap();
            assert!(baseline.execution_success);
            assert!(!baseline.checks_passed, "baseline for {id} should fail acceptance");
            assert!(!baseline.task_success);

            apply_reference_candidate(id, &workspace);
            let candidate = evaluator
                .evaluate(&EvaluationRequest {
                    fixture: fixture.clone(),
                    workspace: workspace.clone(),
                    variant_id: "candidate".into(),
                    prompt: String::new(),
                    execution_success: true,
                })
                .await
                .unwrap();
            assert!(
                candidate.checks_passed,
                "candidate for {id} failed checks: {:?}",
                candidate.checks
            );
            assert!(candidate.task_success);
            let _ = std::fs::remove_dir_all(workspace);
        }
    }
}
