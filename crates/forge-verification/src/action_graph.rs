//! Engineering Action Graph (B08): verification/test actions keyed by snapshot,
//! environment and arguments, test-impact mapping, and evidence invalidation.

use crate::{VerificationCheck, VerificationEngine};
use forge_codegraph::{CodeGraphProvider, LocalCodeGraphProvider};
use forge_domain::paths::path_matches;
use forge_domain::{now_millis, ForgeError, VerificationLevel};
#[cfg(test)]
use forge_store::Storage;
use forge_environment::{ProcessSpec, ProcessSupervisor};
use forge_intelligence::{build_fingerprint, BuildFingerprint};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineeringActionKind {
    Compile,
    Generate,
    Check,
    Test,
}

impl EngineeringActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compile => "compile",
            Self::Generate => "generate",
            Self::Check => "check",
            Self::Test => "test",
        }
    }

    pub fn from_check_kind(kind: &str) -> Self {
        match kind {
            "compile" | "build" => Self::Compile,
            "generate" | "codegen" => Self::Generate,
            "test" | "targeted-test" | "integration-test" => Self::Test,
            _ => Self::Check,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestImpactSource {
    ExplicitProjectMapping,
    CompilerBuild,
    CodeGraph,
    NamingConvention,
    ExpandAll,
}

impl TestImpactSource {
    fn priority(self) -> u8 {
        match self {
            Self::ExplicitProjectMapping => 0,
            Self::CompilerBuild => 1,
            Self::CodeGraph => 2,
            Self::NamingConvention => 3,
            Self::ExpandAll => 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TestTarget {
    pub id: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_cwd")]
    pub cwd: String,
    /// Explicit mapping globs: a changed path matching any runs this target.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Compiler/build mapping: manifest file (e.g. `ext/sanguo-core/Cargo.toml`);
    /// changes to the manifest or any file under its directory run this target.
    #[serde(default)]
    pub manifest: Option<String>,
    /// Test files that codegraph references/naming conventions may point at.
    #[serde(default)]
    pub test_paths: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
}

fn default_cwd() -> String {
    ".".into()
}
fn default_timeout() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SelectedTest {
    pub target: TestTarget,
    pub source: TestImpactSource,
    pub matched_paths: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TestImpactPlan {
    pub changed_paths: Vec<String>,
    pub selected: Vec<SelectedTest>,
    pub expand_all: bool,
    pub unknown_reason: Option<String>,
    pub all_targets_count: usize,
}

fn normalize_rel(path: &str) -> String {
    let trimmed = path.trim().trim_start_matches("./");
    trimmed.replace('\\', "/")
}

fn naming_candidates(path: &str) -> Vec<String> {
    let path = normalize_rel(path);
    let p = Path::new(&path);
    let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
        return Vec::new();
    };
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let parent = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let prefix = |name: &str| {
        if parent.is_empty() || parent == "." {
            name.to_string()
        } else {
            format!("{parent}/{name}")
        }
    };
    let mut out = Vec::new();
    if matches!(ext, "ts" | "tsx" | "js" | "jsx") {
        for suffix in ["test", "spec"] {
            out.push(prefix(&format!("{stem}.{suffix}.{ext}")));
        }
        out.push(prefix(&format!("__tests__/{stem}.test.{ext}")));
    } else if ext == "rs" {
        out.push(prefix(&format!("{stem}_test.rs")));
        out.push(prefix(&format!("{stem}_tests.rs")));
        // crate-level tests/<stem>.rs relative to the manifest directory
    } else if ext == "swift" {
        out.push(prefix(&format!("{stem}Tests.swift")));
    }
    out
}

fn graph_test_paths(root: &Path, file: &str, provider: &dyn CodeGraphProvider) -> Option<BTreeSet<String>> {
    let symbols = provider.symbols_in_file(root, file).ok()?;
    // A partial traversal cannot safely exclude test targets.
    if symbols.is_empty() || symbols.len() > 64 || symbols.iter().any(|symbol| symbol.path != file) {
        return None;
    }
    let reports = provider.impacts_at(root, &symbols, 1).ok()?;
    if reports.len() != symbols.len() {
        return None;
    }
    let mut tests = BTreeSet::new();
    for (symbol, report) in symbols.into_iter().zip(reports) {
        if report.truncated || report.symbol != symbol || !report.freshness.eq_ignore_ascii_case("current") {
            return None;
        }
        tests.extend(report.tests.into_iter().map(|p| normalize_rel(&p)));
    }
    Some(tests)
}

/// Map changed paths to declared test targets using the priority order:
/// explicit project mapping -> compiler/build manifest -> codegraph references
/// -> naming conventions. If nothing matches, expand to all targets instead of
/// silently skipping tests.
pub fn plan_test_impact(root: &Path, changed_paths: &[String]) -> Result<TestImpactPlan, ForgeError> {
    let config = crate::load_project_config(root)?;
    Ok(test_impact(root, changed_paths, &config.test_targets, &LocalCodeGraphProvider::new()))
}

pub(super) fn test_impact(
    root: &Path,
    changed_paths: &[String],
    targets: &[TestTarget],
    graph: &dyn CodeGraphProvider,
) -> TestImpactPlan {
    let changed: Vec<String> = changed_paths
        .iter()
        .map(|p| normalize_rel(p))
        .filter(|p| !p.is_empty())
        .collect();
    let mut covered = BTreeSet::new();
    let mut graph_tests = BTreeMap::new();
    if targets.iter().any(|target| !target.test_paths.is_empty()) {
        for file in &changed {
            if let Some(tests) = graph_test_paths(root, file, graph) {
                graph_tests.insert(file, tests);
            }
        }
    }
    let mut selected = Vec::new();
    for target in targets {
        let mut sources: Vec<(TestImpactSource, Vec<String>, String)> = Vec::new();
        // 1. explicit project mapping (glob paths or declared test file changed itself)
        let mut explicit = Vec::new();
        for path in &changed {
            if target.paths.iter().any(|pattern| path_matches(pattern, path))
                || target.test_paths.iter().any(|tp| normalize_rel(tp) == *path)
            {
                explicit.push(path.clone());
            }
        }
        if !explicit.is_empty() {
            covered.extend(explicit.iter().cloned());
            sources.push((
                TestImpactSource::ExplicitProjectMapping,
                explicit.clone(),
                format!("changed path matches explicit mapping: {}", explicit.join(", ")),
            ));
        }
        // 2. compiler/build manifest mapping
        if let Some(manifest) = &target.manifest {
            let manifest = normalize_rel(manifest);
            let dir = Path::new(&manifest).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let dir_prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
            let matched: Vec<String> = changed
                .iter()
                .filter(|p| **p == manifest || (!dir_prefix.is_empty() && p.starts_with(&dir_prefix)))
                .cloned()
                .collect();
            if !matched.is_empty() {
                covered.extend(matched.iter().cloned());
                sources.push((
                    TestImpactSource::CompilerBuild,
                    matched.clone(),
                    format!("changed files under manifest {manifest}: {}", matched.join(", ")),
                ));
            }
        }
        // 3. codegraph references/imports -> test paths
        let declared_tests: BTreeSet<String> = target.test_paths.iter().map(|p| normalize_rel(p)).collect();
        let mut cg_hits = Vec::new();
        for (file, tests) in &graph_tests {
            if !tests.is_disjoint(&declared_tests) {
                covered.insert((*file).clone());
                cg_hits.extend(tests.intersection(&declared_tests).cloned());
            }
        }
        cg_hits.sort();
        cg_hits.dedup();
        if !cg_hits.is_empty() {
            sources.push((
                TestImpactSource::CodeGraph,
                cg_hits.clone(),
                format!("codegraph references changed symbols from tests: {}", cg_hits.join(", ")),
            ));
        }
        // 4. naming conventions
        let mut naming_hits = Vec::new();
        for path in &changed {
            for candidate in naming_candidates(path) {
                if declared_tests.contains(&candidate) {
                    if graph_tests.contains_key(path) { covered.insert(path.clone()); }
                    naming_hits.push(path.clone());
                }
            }
        }
        naming_hits.sort();
        naming_hits.dedup();
        if !naming_hits.is_empty() {
            sources.push((
                TestImpactSource::NamingConvention,
                naming_hits.clone(),
                format!("naming convention maps changed file to declared test target: {}", naming_hits.join(", ")),
            ));
        }
        if let Some((source, matched, reason)) = sources.into_iter().min_by_key(|(s, _, _)| s.priority()) {
            selected.push(SelectedTest { target: target.clone(), source, matched_paths: matched, reason });
        }
    }
    let mut expand_all = false;
    let mut unknown_reason = None;
    if !targets.is_empty() && changed.iter().any(|path| !covered.contains(path)) {
        expand_all = true;
        unknown_reason = Some("one or more changed paths have incomplete test mapping; running all declared test targets".into());
        selected = targets.iter()
            .map(|target| SelectedTest {
                target: target.clone(),
                source: TestImpactSource::ExpandAll,
                matched_paths: changed.clone(),
                reason: "unknown mapping expands verification to all declared targets".into(),
            })
            .collect();
    } else if targets.is_empty() && !changed.is_empty() {
        unknown_reason = Some("no [[test_targets]] declared in .agent/project.toml; fall back to verification plan".into());
    }
    TestImpactPlan {
        changed_paths: changed,
        selected,
        expand_all,
        unknown_reason,
        all_targets_count: targets.len(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionNode {
    pub id: String,
    pub kind: EngineeringActionKind,
    pub check: VerificationCheck,
    pub depends_on: Vec<String>,
    pub fingerprint: BuildFingerprint,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionGraphPlan {
    pub id: String,
    #[serde(default)]
    pub workspace_root: PathBuf,
    pub snapshot: Option<String>,
    pub level: VerificationLevel,
    pub environment_fingerprint: String,
    pub nodes: Vec<ActionNode>,
    pub test_impact: TestImpactPlan,
}

impl ActionGraphPlan {
    pub fn evidence_stamp(&self, public_api_fingerprint: &str) -> EvidenceStamp {
        let mut keys: Vec<String> = self.nodes.iter().map(|n| n.fingerprint.value.clone()).collect();
        keys.sort();
        EvidenceStamp {
            snapshot: self.snapshot.clone(),
            public_api_fingerprint: public_api_fingerprint.to_string(),
            action_keys: keys,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceStamp {
    pub snapshot: Option<String>,
    pub public_api_fingerprint: String,
    pub action_keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceInvalidationReason {
    SnapshotChanged,
    PublicApiChanged,
    ActionKeysChanged,
}

impl EvidenceInvalidationReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SnapshotChanged => "snapshot_changed",
            Self::PublicApiChanged => "public_api_changed",
            Self::ActionKeysChanged => "action_keys_changed",
        }
    }
}

pub fn invalidation_reasons(previous: &EvidenceStamp, current: &EvidenceStamp) -> Vec<EvidenceInvalidationReason> {
    let mut reasons = Vec::new();
    if previous.snapshot != current.snapshot {
        reasons.push(EvidenceInvalidationReason::SnapshotChanged);
    }
    if previous.public_api_fingerprint != current.public_api_fingerprint {
        reasons.push(EvidenceInvalidationReason::PublicApiChanged);
    }
    if previous.action_keys != current.action_keys {
        reasons.push(EvidenceInvalidationReason::ActionKeysChanged);
    }
    reasons
}

/// Build the action graph from the verification plan plus mapped test targets.
/// Every action is fingerprinted with snapshot id + workspace inputs + env + args.
pub fn plan_action_graph(
    engine: &VerificationEngine,
    root: &Path,
    level: VerificationLevel,
    changed: &[String],
    snapshot: Option<&str>,
) -> Result<ActionGraphPlan, ForgeError> {
    let root = root.canonicalize()?;
    let (verification, test_impact) = engine.plan_with_impact(&root, level, changed, true)?;
    let checks = verification.checks;
    let mut env_items: Vec<(String, String)> = snapshot
        .map(|s| vec![("FORGE_SNAPSHOT_ID".to_string(), s.to_string())])
        .unwrap_or_default();
    env_items.push(("FORGE_WORKSPACE_ID".into(), engine.workspace_identity(&root)));
    let env_hash_items: Vec<(String, String)> = {
        let mut items = env_items.clone();
        items.sort();
        items
    };
    let environment_fingerprint = blake3::hash(format!("{env_hash_items:?}").as_bytes()).to_hex().to_string()[..16].to_string();
    let extra_env: Vec<(&str, &str)> = env_items.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut typed: Vec<(EngineeringActionKind, VerificationCheck)> = checks
        .into_iter()
        .map(|check| (EngineeringActionKind::from_check_kind(&check.kind), check))
        .collect();
    // Deterministic order: generate -> compile -> check -> test, then id.
    typed.sort_by_key(|(kind, check)| {
        let rank = match kind {
            EngineeringActionKind::Generate => 0,
            EngineeringActionKind::Compile => 1,
            EngineeringActionKind::Check => 2,
            EngineeringActionKind::Test => 3,
        };
        (rank, check.id.clone())
    });
    let generate_ids: Vec<String> = typed.iter().filter(|(k, _)| *k == EngineeringActionKind::Generate).map(|(_, c)| c.id.clone()).collect();
    let compile_ids: Vec<String> = typed.iter().filter(|(k, _)| *k == EngineeringActionKind::Compile).map(|(_, c)| c.id.clone()).collect();
    let check_ids: Vec<String> = typed.iter().filter(|(k, _)| *k == EngineeringActionKind::Check).map(|(_, c)| c.id.clone()).collect();
    let mut nodes = Vec::new();
    for (kind, check) in typed {
        let cwd = crate::check_directory(&root, &check.cwd)?;
        let fingerprint = build_fingerprint(&root, &check.program, &check.args, &cwd, &extra_env);
        let depends_on = match kind {
            EngineeringActionKind::Generate => Vec::new(),
            EngineeringActionKind::Compile => generate_ids.clone(),
            EngineeringActionKind::Check => {
                let mut deps = generate_ids.clone();
                deps.extend(compile_ids.clone());
                deps
            }
            EngineeringActionKind::Test => {
                let mut deps = generate_ids.clone();
                deps.extend(compile_ids.clone());
                deps.extend(check_ids.clone());
                deps
            }
        };
        nodes.push(ActionNode {
            id: check.id.clone(),
            kind,
            check,
            depends_on,
            fingerprint,
        });
    }
    let id_hash = blake3::hash(serde_json::to_string(&(snapshot, &environment_fingerprint, &nodes)).unwrap_or_default().as_bytes())
        .to_hex()
        .to_string()[..16]
        .to_string();
    Ok(ActionGraphPlan {
        id: format!("ag-{id_hash}"),
        workspace_root: root,
        snapshot: snapshot.map(|s| s.to_string()),
        level: verification.level,
        environment_fingerprint,
        nodes,
        test_impact,
    })
}

/// Convenience: group actions by their action id for stable reporting.
pub fn action_summary(plan: &ActionGraphPlan) -> BTreeMap<String, String> {
    plan.nodes
        .iter()
        .map(|n| (n.id.clone(), format!("{}:{}", n.kind.as_str(), n.fingerprint.value)))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionOutcome {
    pub node_id: String,
    pub kind: EngineeringActionKind,
    /// passed | failed | cached | skipped
    pub status: String,
    pub cache_key: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionGraphRun {
    pub graph_id: String,
    pub snapshot: Option<String>,
    pub outcome: String,
    pub started_at: i64,
    pub finished_at: i64,
    pub cached_count: usize,
    pub results: Vec<ActionOutcome>,
}

fn action_tail(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}

/// Execute an action graph in dependency order. Results are cached under the
/// node fingerprint in `verification_cache` (prefix `action:`), so identical
/// snapshots/environment/arguments reuse previous outcomes; any input change
/// produces a new fingerprint and reruns only affected nodes.
pub async fn execute_action_graph(
    storage: Option<Arc<dyn forge_domain::VerificationStore>>,
    root: &Path,
    plan: &ActionGraphPlan,
    data_dir: Option<PathBuf>,
) -> Result<ActionGraphRun, ForgeError> {
    let root = root.canonicalize()?;
    if !plan.workspace_root.as_os_str().is_empty() && plan.workspace_root != root {
        return Err(ForgeError::InvalidInput("action plan belongs to another workspace".into()));
    }
    let started_at = now_millis();
    let supervisor = ProcessSupervisor::new(data_dir);
    let mut results: Vec<ActionOutcome> = Vec::new();
    let mut passed: BTreeMap<String, bool> = BTreeMap::new();
    for node in &plan.nodes {
        let failed_dep = node
            .depends_on
            .iter()
            .find(|dep| passed.get(*dep).copied() == Some(false));
        if let Some(dep) = failed_dep {
            let outcome = ActionOutcome {
                node_id: node.id.clone(),
                kind: node.kind,
                status: "skipped".into(),
                cache_key: format!("action:{}", node.fingerprint.value),
                success: false,
                exit_code: None,
                duration_ms: 0,
                stdout_tail: String::new(),
                stderr_tail: String::new(),
                error: Some(format!("dependency failed: {dep}")),
            };
            passed.insert(node.id.clone(), false);
            results.push(outcome);
            continue;
        }
        let cache_key = format!("action:{}", node.fingerprint.value);
        if let Some(store) = &storage {
            if let Ok(Some((_status, json))) = store.cache_get(&cache_key) {
                if let Ok(mut cached) = serde_json::from_str::<ActionOutcome>(&json) {
                    cached.status = "cached".into();
                    passed.insert(node.id.clone(), cached.success);
                    results.push(cached);
                    continue;
                }
            }
        }
        let cwd = crate::check_directory(&root, &node.check.cwd)?;
        let spec = ProcessSpec::new(
            node.check.program.clone(),
            node.check.args.clone(),
            cwd,
            node.check.timeout_seconds.max(1),
        );
        let outcome = match supervisor.run(spec).await {
            Ok(output) => {
                let success = output.exit_code == Some(0);
                ActionOutcome {
                    node_id: node.id.clone(),
                    kind: node.kind,
                    status: if success { "passed".into() } else { "failed".into() },
                    cache_key: cache_key.clone(),
                    success,
                    exit_code: output.exit_code,
                    duration_ms: output.duration_ms,
                    stdout_tail: action_tail(&output.stdout, 4000),
                    stderr_tail: action_tail(&output.stderr, 4000),
                    error: None,
                }
            }
            Err(err) => ActionOutcome {
                node_id: node.id.clone(),
                kind: node.kind,
                status: "failed".into(),
                cache_key: cache_key.clone(),
                success: false,
                exit_code: None,
                duration_ms: 0,
                stdout_tail: String::new(),
                stderr_tail: String::new(),
                error: Some(err.to_string()),
            },
        };
        if let Some(store) = &storage {
            let _ = store.cache_put(
                &cache_key,
                &outcome.status,
                &serde_json::to_string(&outcome).unwrap_or_default(),
            );
        }
        passed.insert(node.id.clone(), outcome.success);
        results.push(outcome);
    }
    let outcome = if results.is_empty() {
        "blocked".to_string()
    } else if results.iter().all(|r| r.success) {
        "passed".to_string()
    } else {
        "failed".to_string()
    };
    let cached_count = results.iter().filter(|r| r.status == "cached").count();
    Ok(ActionGraphRun {
        graph_id: plan.id.clone(),
        snapshot: plan.snapshot.clone(),
        outcome,
        started_at,
        finished_at: now_millis(),
        cached_count,
        results,
    })
}

#[cfg(test)]
#[path = "action_graph_tests.rs"]
mod tests;
