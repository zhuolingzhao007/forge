//! Engineering Action Graph (B08): verification/test actions keyed by snapshot,
//! environment and arguments, test-impact mapping, and evidence invalidation.

use crate::{VerificationCheck, VerificationEngine};
use forge_codegraph::{CodeGraphProvider, GraphContextRequest, LocalCodeGraphProvider};
use forge_domain::paths::path_matches;
use forge_domain::{ForgeError, VerificationLevel};
use forge_intelligence::{build_fingerprint, BuildFingerprint};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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

#[derive(Debug, Deserialize, Default)]
struct ActionConfig {
    #[serde(default)]
    test_targets: Vec<TestTarget>,
}

fn load_action_config(root: &Path) -> Result<ActionConfig, ForgeError> {
    let path = root.join(".agent/project.toml");
    if !path.exists() {
        return Ok(ActionConfig::default());
    }
    let text = std::fs::read_to_string(&path)?;
    toml::from_str::<ActionConfig>(&text)
        .map_err(|e| ForgeError::InvalidInput(format!(".agent/project.toml: {e}")))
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

fn graph_test_paths(root: &Path, changed: &[String]) -> BTreeSet<String> {
    let provider = LocalCodeGraphProvider::new();
    let mut tests = BTreeSet::new();
    for file in changed {
        let file = normalize_rel(file);
        let Ok(symbols) = provider.symbols_in_file(root, &file) else { continue };
        // shortcut: up to 64 symbols per changed file, each doing one context scan; add a
        // persistent graph cache/index when changed files routinely have more symbols.
        for symbol in symbols.into_iter().take(64) {
            let request = GraphContextRequest {
                symbol: symbol.name.clone(),
                include: Vec::new(),
                depth: 1,
                max_tokens: None,
            };
            let Ok(ctx) = provider.context(root, &request) else { continue };
            for test in ctx.tests {
                tests.insert(normalize_rel(&test.path));
            }
            for consumer in ctx.consumers {
                let p = normalize_rel(&consumer.path);
                if p.contains(".test.") || p.contains("_test.") || p.ends_with("Tests.swift") || p.starts_with("tests/") {
                    tests.insert(p);
                }
            }
        }
    }
    tests
}

/// Map changed paths to declared test targets using the priority order:
/// explicit project mapping -> compiler/build manifest -> codegraph references
/// -> naming conventions. If nothing matches, expand to all targets instead of
/// silently skipping tests.
pub fn plan_test_impact(root: &Path, changed_paths: &[String]) -> Result<TestImpactPlan, ForgeError> {
    let config = load_action_config(root)?;
    let changed: Vec<String> = changed_paths
        .iter()
        .map(|p| normalize_rel(p))
        .filter(|p| !p.is_empty())
        .collect();
    let graph_tests = graph_test_paths(root, &changed);
    let mut selected = Vec::new();
    for target in &config.test_targets {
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
                sources.push((
                    TestImpactSource::CompilerBuild,
                    matched.clone(),
                    format!("changed files under manifest {manifest}: {}", matched.join(", ")),
                ));
            }
        }
        // 3. codegraph references/imports -> test paths
        let declared_tests: BTreeSet<String> = target.test_paths.iter().map(|p| normalize_rel(p)).collect();
        let cg_hits: Vec<String> = graph_tests.intersection(&declared_tests).cloned().collect();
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
                if declared_tests.contains(&candidate) || target.test_paths.iter().any(|tp| normalize_rel(tp) == candidate) {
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
    if selected.is_empty() && !changed.is_empty() && !config.test_targets.is_empty() {
        expand_all = true;
        unknown_reason = Some("no explicit/compiler/codegraph/naming mapping matched changed paths; running all declared test targets".into());
        selected = config
            .test_targets
            .iter()
            .map(|target| SelectedTest {
                target: target.clone(),
                source: TestImpactSource::ExpandAll,
                matched_paths: changed.clone(),
                reason: "unknown mapping expands verification to all declared targets".into(),
            })
            .collect();
    } else if config.test_targets.is_empty() && !changed.is_empty() {
        unknown_reason = Some("no [[test_targets]] declared in .agent/project.toml; fall back to verification plan".into());
    }
    Ok(TestImpactPlan {
        changed_paths: changed,
        selected,
        expand_all,
        unknown_reason,
        all_targets_count: config.test_targets.len(),
    })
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
    let verification = engine.plan(&root, level, changed)?;
    let test_impact = plan_test_impact(&root, changed)?;
    let mut checks: Vec<VerificationCheck> = verification.checks;
    let existing: BTreeSet<(String, String)> = checks
        .iter()
        .map(|c| (c.program.clone(), c.args.join(" ")))
        .collect();
    for selected in &test_impact.selected {
        let target = &selected.target;
        if existing.contains(&(target.program.clone(), target.args.join(" "))) {
            continue;
        }
        checks.push(VerificationCheck {
            id: format!("test-target:{}", target.id),
            kind: "test".into(),
            program: target.program.clone(),
            args: target.args.clone(),
            cwd: target.cwd.clone(),
            timeout_seconds: target.timeout_seconds,
        });
    }
    let env_items: Vec<(String, String)> = snapshot
        .map(|s| vec![("FORGE_SNAPSHOT_ID".to_string(), s.to_string())])
        .unwrap_or_default();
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
        let cwd = {
            let candidate = root.join(&check.cwd);
            if candidate.is_dir() { candidate } else { root.clone() }
        };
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
        snapshot: snapshot.map(|s| s.to_string()),
        level,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-actions-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn test_impact_priority_and_unknown_expansion() {
        let root = temp_dir("impact");
        write(&root, "app/src/orders.ts", "export function OrdersSheet() { return 1; }\n");
        write(&root, "app/orders.test.tsx", "import { OrdersSheet } from './src/orders'; OrdersSheet();\n");
        write(&root, "ext/sanguo-core/src/lib.rs", "pub fn start_game() {}\n");
        write(&root, "ext/sanguo-core/Cargo.toml", "[package]\nname='sanguo-core'\n");
        write(&root, "ext/other/src/lib.rs", "pub fn other() {}\n");
        write(
            &root,
            ".agent/project.toml",
            r#"
[[test_targets]]
id = "orders-unit"
program = "sh"
args = ["-c", "true"]
paths = ["app/src/orders.ts"]
test_paths = ["app/orders.test.tsx"]

[[test_targets]]
id = "orders-naming"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/src/orders.test.ts"]

[[test_targets]]
id = "sanguo-core"
program = "cargo"
args = ["test", "--manifest-path", "ext/sanguo-core/Cargo.toml"]
manifest = "ext/sanguo-core/Cargo.toml"

[[test_targets]]
id = "ui-other"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/ui.test.tsx"]
"#,
        );
        // explicit mapping wins over naming convention for orders-unit
        let plan = plan_test_impact(&root, &["app/src/orders.ts".into(), "ext/sanguo-core/src/lib.rs".into()]).unwrap();
        let orders = plan.selected.iter().find(|s| s.target.id == "orders-unit").expect("orders-unit selected");
        assert_eq!(orders.source, TestImpactSource::ExplicitProjectMapping);
        let naming = plan.selected.iter().find(|s| s.target.id == "orders-naming").expect("naming target selected");
        assert_eq!(naming.source, TestImpactSource::NamingConvention);
        let core = plan.selected.iter().find(|s| s.target.id == "sanguo-core").expect("manifest target selected");
        assert_eq!(core.source, TestImpactSource::CompilerBuild);
        assert!(!plan.expand_all);

        // codegraph references map orders.ts symbol to orders.test.tsx even without explicit path glob
        let root2 = temp_dir("impact-cg");
        write(&root2, "app/src/orders.ts", "export function OrdersSheet() { return 1; }\n");
        write(&root2, "app/src/orders.test.ts", "import { OrdersSheet } from './orders'; OrdersSheet();\n");
        write(
            &root2,
            ".agent/project.toml",
            r#"
[[test_targets]]
id = "cg-target"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/src/orders.test.ts"]

[[test_targets]]
id = "unrelated"
program = "sh"
args = ["-c", "true"]
test_paths = ["app/unrelated.test.ts"]
"#,
        );
        let cg = plan_test_impact(&root2, &["app/src/orders.ts".into()]).unwrap();
        let hit = cg.selected.iter().find(|s| s.target.id == "cg-target").expect("codegraph target selected");
        assert_eq!(hit.source, TestImpactSource::CodeGraph);
        assert!(!cg.selected.iter().any(|s| s.target.id == "unrelated"));

        // unknown changed path expands to all declared targets
        let expanded = plan_test_impact(&root2, &["docs/readme.md".into()]).unwrap();
        assert!(expanded.expand_all);
        assert_eq!(expanded.selected.len(), 2);
        assert!(expanded.selected.iter().all(|s| s.source == TestImpactSource::ExpandAll));
        assert!(expanded.unknown_reason.is_some());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn action_graph_keys_cover_snapshot_env_and_arguments() {
        let root = temp_dir("graph");
        write(&root, "src/lib.rs", "pub fn a() {}\n");
        write(
            &root,
            ".agent/project.toml",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "echo check"]
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo unit"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let first = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        let second = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.nodes.len(), 2);
        let unit = first.nodes.iter().find(|n| n.kind == EngineeringActionKind::Test).unwrap();
        let check = first.nodes.iter().find(|n| n.kind == EngineeringActionKind::Check).unwrap();
        assert!(unit.depends_on.contains(&check.id));
        assert!(unit.fingerprint.inputs_hash != check.fingerprint.inputs_hash || unit.fingerprint.value != check.fingerprint.value);

        // snapshot change produces different action keys and invalidates evidence
        let new_snapshot = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-2")).unwrap();
        assert_ne!(new_snapshot.id, first.id);
        let old_stamp = first.evidence_stamp("api-1");
        let new_stamp = new_snapshot.evidence_stamp("api-1");
        let reasons = invalidation_reasons(&old_stamp, &new_stamp);
        assert!(reasons.contains(&EvidenceInvalidationReason::SnapshotChanged));
        assert!(reasons.contains(&EvidenceInvalidationReason::ActionKeysChanged));
        assert!(!reasons.contains(&EvidenceInvalidationReason::PublicApiChanged));

        // same snapshot but public API change invalidates evidence
        let api_stamp = new_snapshot.evidence_stamp("api-2");
        let api_reasons = invalidation_reasons(&new_stamp, &api_stamp);
        assert_eq!(api_reasons, vec![EvidenceInvalidationReason::PublicApiChanged]);

        // argument change changes fingerprint even with same snapshot
        write(
            &root,
            ".agent/project.toml",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "echo changed"]
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]
"#,
        );
        let changed_args = plan_action_graph(&engine, &root, VerificationLevel::L2, &[], Some("snap-1")).unwrap();
        assert_ne!(changed_args.id, first.id);
        let _ = std::fs::remove_dir_all(root);
    }
}
