use forge_domain::ForgeError;
use forge_domain::{now_millis, VerificationLevel};
use forge_store::{Storage, VerificationResultRecord};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationCheck {
    pub id: String,
    pub kind: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub timeout_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationPlan {
    pub id: String,
    pub revision: String,
    pub level: VerificationLevel,
    pub checks: Vec<VerificationCheck>,
    pub rationale: Vec<String>,
    pub confidence: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationOutcome {
    Passed,
    Failed,
    Inconclusive,
    Blocked,
    Cancelled,
    NotRun,
}

impl VerificationOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
            Self::NotRun => "not_run",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    pub check_id: String,
    pub kind: String,
    pub outcome: VerificationOutcome,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationResult {
    pub outcome: VerificationOutcome,
    pub executed_level: VerificationLevel,
    pub checks: Vec<CheckResult>,
    pub missing_checks: Vec<String>,
    pub duration_ms: u64,
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub deduplicated: bool,
}

#[derive(Debug, Deserialize, Default)]
struct ProjectConfig {
    #[serde(default)]
    commands: Vec<CommandConfig>,
    #[serde(default)]
    verification: VerificationRules,
}

#[derive(Debug, Deserialize, Default)]
struct VerificationRules {
    #[serde(default)]
    rules: Vec<VerificationRule>,
}

#[derive(Debug, Deserialize)]
struct VerificationRule {
    name: String,
    #[serde(default)]
    paths: Vec<String>,
    minimum_level: u8,
}

#[derive(Debug, Deserialize)]
struct CommandConfig {
    id: String,
    capability: String,
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default = "default_cwd")]
    cwd: String,
    #[serde(default = "default_timeout")]
    timeout_seconds: u64,
}

fn default_cwd() -> String {
    ".".into()
}
fn default_timeout() -> u64 {
    300
}

#[derive(Clone)]
pub struct VerificationEngine {
    storage: Option<Arc<Storage>>,
    cache_enabled: bool,
    inflight: Arc<tokio::sync::Mutex<HashMap<String, watch::Receiver<Option<VerificationResult>>>>>,
}

impl VerificationEngine {
    pub fn new(storage: Option<Arc<Storage>>) -> Self {
        Self { storage, cache_enabled: true, inflight: Arc::new(tokio::sync::Mutex::new(HashMap::new())) }
    }

    pub fn with_cache(mut self, enabled: bool) -> Self {
        self.cache_enabled = enabled;
        self
    }

    pub fn plan(
        &self,
        project_root: &Path,
        level: VerificationLevel,
        changed: &[String],
    ) -> Result<VerificationPlan, ForgeError> {
        let root = project_root.canonicalize()?;
        let config_path = root.join(".agent/project.toml");
        let parsed = if config_path.exists() {
            let text = std::fs::read_to_string(&config_path)?;
            Some(toml::from_str::<ProjectConfig>(&text)
                .map_err(|e| ForgeError::InvalidInput(format!(".agent/project.toml: {e}")))?)
        } else {
            None
        };
        let mut effective_level = level;
        let mut rule_reasons = Vec::new();
        if let Some(config) = &parsed {
            for rule in &config.verification.rules {
                let lvl = match rule.minimum_level {
                    1 => VerificationLevel::L1,
                    2 => VerificationLevel::L2,
                    3 => VerificationLevel::L3,
                    4 => VerificationLevel::L4,
                    _ => VerificationLevel::L5,
                };
                if changed.iter().any(|path| rule.paths.iter().any(|p| forge_domain::paths::path_matches(p, path))) {
                    if lvl as u8 > effective_level as u8 {
                        effective_level = lvl;
                    }
                    rule_reasons.push(format!("rule '{}' matches changed paths -> min {}", rule.name, lvl.as_str()));
                }
            }
        }
        let level = effective_level;
        let configured = parsed.map(|c| c.commands).unwrap_or_default();

        let mut checks = Vec::new();
        let mut rationale = Vec::new();
        let wanted: &[&str] = match level {
            VerificationLevel::L1 => &["type-check", "lint"],
            VerificationLevel::L2 | VerificationLevel::L3 => {
                &["type-check", "lint", "targeted-test", "test"]
            }
            VerificationLevel::L4 | VerificationLevel::L5 => {
                &["type-check", "lint", "targeted-test", "test", "integration-test", "verify"]
            }
        };

        rationale.extend(rule_reasons);
        if !configured.is_empty() {
            for command in configured {
                if !wanted.contains(&command.capability.as_str()) {
                    continue;
                }
                checks.push(VerificationCheck {
                    id: command.id,
                    kind: command.capability,
                    program: command.program,
                    args: command.args,
                    cwd: command.cwd,
                    timeout_seconds: command.timeout_seconds,
                });
            }
            rationale.push(format!(
                "using {} declared command(s) from .agent/project.toml for {}",
                checks.len(),
                level.as_str()
            ));
        } else {
            let level_num = match level {
                VerificationLevel::L1 => 1,
                VerificationLevel::L2 => 2,
                VerificationLevel::L3 => 3,
                VerificationLevel::L4 => 4,
                VerificationLevel::L5 => 5,
            };
            let registry = forge_provider_sdk::ProviderRegistry::load_for_project(&root);
            for plan in registry.verification_commands(&root, level_num, changed) {
                checks.push(VerificationCheck {
                    id: plan.id,
                    kind: plan.kind,
                    program: plan.program,
                    args: plan.args,
                    cwd: plan.cwd,
                    timeout_seconds: plan.timeout_seconds,
                });
            }
            if !checks.is_empty() {
                rationale.push("discovered verification commands via provider registry".into());
            }
        }

        if !changed.is_empty() {
            rationale.push(format!("changed paths considered: {}", changed.join(", ")));
        }
        if checks.is_empty() {
            rationale.push("no verification commands discovered for this level".into());
        }

        let checks_json = serde_json::to_string(&checks).unwrap_or_default();
        let revision = blake3::hash(checks_json.as_bytes()).to_hex().to_string()[..12].to_string();
        Ok(VerificationPlan {
            id: uuid::Uuid::new_v4().to_string(),
            revision,
            level,
            checks,
            rationale,
            confidence: 0.8,
        })
    }

    pub async fn execute(
        &self,
        project_root: &Path,
        plan: &VerificationPlan,
        project_id: Option<&str>,
        run_id: Option<&str>,
    ) -> Result<VerificationResult, ForgeError> {
        let root = project_root.canonicalize()?;
        let cache_key = if self.cache_enabled {
            Some(project_fingerprint(&root, plan))
        } else {
            None
        };
        if let (Some(storage), Some(key)) = (&self.storage, &cache_key) {
            if let Ok(Some((_outcome, json))) = storage.cache_get(key) {
                if let Ok(mut cached) = serde_json::from_str::<VerificationResult>(&json) {
                    cached.cached = true;
                    return Ok(cached);
                }
            }
        }
        // In-flight dedup: identical inputs share one running verification job.
        let mut leader_tx: Option<watch::Sender<Option<VerificationResult>>> = None;
        if let Some(key) = &cache_key {
            let mut map = self.inflight.lock().await;
            if let Some(mut rx) = map.get(key).cloned() {
                drop(map);
                loop {
                    if let Some(result) = rx.borrow().clone() {
                        let mut shared = result;
                        shared.deduplicated = true;
                        return Ok(shared);
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
            } else {
                let (tx, _rx) = watch::channel(None);
                map.insert(key.clone(), tx.subscribe());
                leader_tx = Some(tx);
            }
        }
        let started = Instant::now();
        let mut results = Vec::new();
        for check in &plan.checks {
            results.push(run_check(&root, check).await);
        }
        let outcome = if results.is_empty() {
            VerificationOutcome::Blocked
        } else if results.iter().any(|c| c.outcome != VerificationOutcome::Passed) {
            VerificationOutcome::Failed
        } else {
            VerificationOutcome::Passed
        };
        let missing_checks = if results.is_empty() {
            vec!["no runnable verification checks discovered".into()]
        } else {
            Vec::new()
        };
        let result = VerificationResult {
            outcome,
            executed_level: plan.level,
            checks: results,
            missing_checks,
            duration_ms: started.elapsed().as_millis() as u64,
            cached: false,
            deduplicated: false,
        };
        if let Some(tx) = leader_tx {
            let _ = tx.send(Some(result.clone()));
            if let Some(key) = &cache_key {
                self.inflight.lock().await.remove(key);
            }
        }
        if let (Some(storage), Some(key)) = (&self.storage, &cache_key) {
            let _ = storage.cache_put(
                key,
                result.outcome.as_str(),
                &serde_json::to_string(&result).unwrap_or_default(),
            );
        }
        if let Some(storage) = &self.storage {
            let record = VerificationResultRecord {
                id: uuid::Uuid::new_v4().to_string(),
                project_id: project_id.map(|s| s.to_string()),
                run_id: run_id.map(|s| s.to_string()),
                outcome: result.outcome.as_str().to_string(),
                executed_level: plan.level.as_str().to_string(),
                plan_json: serde_json::to_string(plan).unwrap_or_default(),
                result_json: serde_json::to_string(&result).unwrap_or_default(),
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_verification_result(&record) {
                eprintln!("[forge] failed to record verification result: {err}");
            }
        }
        Ok(result)
    }
}

/// Ties cache reuse to the verification plan and the actual workspace state:
/// git revision/diff plus untracked file contents, or a deterministic tree hash
/// outside git. Untracked contents matter because agents create files before the
/// integrator commits them.
fn project_fingerprint(root: &Path, plan: &VerificationPlan) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(plan.revision.as_bytes());
    hasher.update(plan.level.as_str().as_bytes());
    let in_git = git_output(root, &["rev-parse", "--is-inside-work-tree"])
        .map(|out| String::from_utf8_lossy(&out).trim() == "true")
        .unwrap_or(false);
    if in_git {
        hasher.update(b"git\0");
        match git_output(root, &["rev-parse", "HEAD"]) {
            Some(head) => {
                hasher.update(b"head\0");
                hasher.update(&head);
                if let Some(diff) = git_output(root, &["diff", "HEAD"]) {
                    hasher.update(b"diff\0");
                    hasher.update(&diff);
                }
            }
            None => {
                hasher.update(b"unborn\0");
            }
        }
        if let Some(status) = git_output(root, &["status", "--porcelain"]) {
            hasher.update(b"status\0");
            hasher.update(&status);
        }
        if let Some(list) = git_output(root, &["ls-files", "--others", "--exclude-standard", "-z"]) {
            let mut files: Vec<Vec<u8>> = list
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_vec())
                .collect();
            files.sort();
            for file in files {
                hasher.update(b"untracked\0");
                hasher.update(&file);
                let path = root.join(String::from_utf8_lossy(&file).as_ref());
                if let Ok(bytes) = std::fs::read(&path) {
                    hasher.update(&bytes);
                }
            }
        }
    } else {
        hasher.update(b"tree\0");
        hash_workspace_tree(&mut hasher, root, root);
    }
    if let Ok(config) = std::fs::read(root.join(".agent/project.toml")) {
        hasher.update(&config);
    }
    hasher.finalize().to_hex().to_string()
}

fn git_output(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| output.stdout)
}

fn hash_workspace_tree(hasher: &mut blake3::Hasher, root: &Path, dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(name, ".git" | "node_modules" | "target" | "dist" | ".forge") {
                continue;
            }
            hash_workspace_tree(hasher, root, &path);
        } else if let Ok(rel) = path.strip_prefix(root) {
            hasher.update(rel.to_string_lossy().as_bytes());
            if let Ok(bytes) = std::fs::read(&path) {
                hasher.update(&bytes);
            }
        }
    }
}

fn detect_fallback(
    root: &Path,
    level: VerificationLevel,
    checks: &mut Vec<VerificationCheck>,
    rationale: &mut Vec<String>,
) {
    if root.join("Cargo.toml").exists() {
        checks.push(VerificationCheck {
            id: "cargo-check".into(),
            kind: "type-check".into(),
            program: "cargo".into(),
            args: vec!["check".into()],
            cwd: ".".into(),
            timeout_seconds: 600,
        });
        rationale.push("detected Cargo.toml: cargo check".into());
        if level != VerificationLevel::L1 {
            checks.push(VerificationCheck {
                id: "cargo-test".into(),
                kind: "test".into(),
                program: "cargo".into(),
                args: vec!["test".into()],
                cwd: ".".into(),
                timeout_seconds: 900,
            });
            rationale.push("detected Cargo.toml: cargo test".into());
        }
        return;
    }
    if root.join("package.json").exists() {
        let scripts: serde_json::Value = std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(serde_json::Value::Null);
        let has_script = |name: &str| scripts["scripts"][name].is_string();
        if has_script("lint") {
            checks.push(npm_script("npm-lint", "lint", "lint"));
            rationale.push("detected package.json script: lint".into());
        } else if has_script("typecheck") {
            checks.push(npm_script("npm-typecheck", "type-check", "typecheck"));
            rationale.push("detected package.json script: typecheck".into());
        }
        if level != VerificationLevel::L1 && has_script("test") {
            checks.push(npm_script("npm-test", "test", "test"));
            rationale.push("detected package.json script: test".into());
        }
        return;
    }
    rationale.push("no known project manifest (Cargo.toml/package.json) detected".into());
}

fn npm_script(id: &str, kind: &str, script: &str) -> VerificationCheck {
    VerificationCheck {
        id: id.into(),
        kind: kind.into(),
        program: "npm".into(),
        args: vec!["run".into(), script.into()],
        cwd: ".".into(),
        timeout_seconds: 600,
    }
}

async fn run_check(root: &Path, check: &VerificationCheck) -> CheckResult {
    let started = Instant::now();
    let cwd = root.join(&check.cwd);
    let mut command = tokio::process::Command::new(&check.program);
    command
        .args(&check.args)
        .current_dir(&cwd)
        .env("CI", "1")
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let timeout = Duration::from_secs(check.timeout_seconds.max(1));
    let output = tokio::time::timeout(timeout, command.output()).await;

    let (outcome, exit_code, stdout_tail, stderr_tail, error) = match output {
        Ok(Ok(output)) => {
            let outcome = if output.status.success() {
                VerificationOutcome::Passed
            } else {
                VerificationOutcome::Failed
            };
            (
                outcome,
                output.status.code(),
                tail(&String::from_utf8_lossy(&output.stdout)),
                tail(&String::from_utf8_lossy(&output.stderr)),
                None,
            )
        }
        Ok(Err(err)) => (
            VerificationOutcome::Failed,
            None,
            String::new(),
            String::new(),
            Some(format!("failed to run {}: {err}", check.program)),
        ),
        Err(_) => (
            VerificationOutcome::Failed,
            None,
            String::new(),
            String::new(),
            Some(format!("timed out after {}s", timeout.as_secs())),
        ),
    };

    CheckResult {
        check_id: check.id.clone(),
        kind: check.kind.clone(),
        outcome,
        exit_code,
        duration_ms: started.elapsed().as_millis() as u64,
        stdout_tail,
        stderr_tail,
        error,
    }
}

fn tail(text: &str) -> String {
    const LIMIT: usize = 4000;
    if text.len() <= LIMIT {
        return text.to_string();
    }
    let mut start = text.len() - LIMIT;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

#[allow(dead_code)]
fn _unused(_: PathBuf) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_project(tag: &str, config: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("forge-verify-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join(".agent")).unwrap();
        std::fs::write(dir.join(".agent/project.toml"), config).unwrap();
        dir.canonicalize().unwrap()
    }

    #[tokio::test]
    async fn executes_configured_checks_and_reports_pass() {
        let root = temp_project(
            "pass",
            r#"
[[commands]]
id = "check"
capability = "type-check"
program = "sh"
args = ["-c", "echo ok"]

[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo tests-pass"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        assert_eq!(plan.checks.len(), 2);
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Passed);
        assert_eq!(result.checks.len(), 2);
        let l1 = engine.plan(&root, VerificationLevel::L1, &[]).unwrap();
        assert_eq!(l1.checks.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn failing_check_makes_result_failed() {
        let root = temp_project(
            "fail",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo boom >&2; exit 3"]
"#,
        );
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &["src/lib.rs".into()]).unwrap();
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Failed);
        assert_eq!(result.checks[0].exit_code, Some(3));
        assert!(result.checks[0].stderr_tail.contains("boom"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn no_commands_is_blocked_not_passed() {
        let root = temp_project("empty", "");
        let engine = VerificationEngine::new(None);
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        assert!(plan.checks.is_empty());
        let result = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(result.outcome, VerificationOutcome::Blocked);
        let _ = std::fs::remove_dir_all(root);
    }

    fn git_init(root: &Path) {
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").args(args).current_dir(root).output().unwrap();
            assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["-c", "user.name=Forge", "-c", "user.email=forge@example.com", "commit", "-q", "-m", "init"]);
    }

    #[tokio::test]
    async fn caches_repeat_results_for_unchanged_project_state() {
        let root = temp_project(
            "cache",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "echo run >> count.txt; echo ok"]
"#,
        );
        std::fs::write(root.join(".gitignore"), "count.txt\n").unwrap();
        git_init(&root);
        let storage = std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap());
        let engine = VerificationEngine::new(Some(storage));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(first.outcome, VerificationOutcome::Passed);
        assert!(!first.cached);
        let second = engine.execute(&root, &plan, None, None).await.unwrap();
        assert_eq!(second.outcome, VerificationOutcome::Passed);
        assert!(second.cached);
        let lines = std::fs::read_to_string(root.join("count.txt")).unwrap().lines().count();
        assert_eq!(lines, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn invalidates_cache_when_untracked_file_content_changes() {
        let root = temp_project(
            "untracked",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]
"#,
        );
        git_init(&root);
        let engine = VerificationEngine::new(Some(std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap())));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        std::fs::write(root.join("new-file.txt"), "v1").unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!first.cached);
        let repeat = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(repeat.cached);
        std::fs::write(root.join("new-file.txt"), "v2").unwrap();
        let changed = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!changed.cached);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn invalidates_cache_when_non_git_workspace_changes() {
        let root = temp_project(
            "nongit",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]
"#,
        );
        std::fs::write(root.join("source.txt"), "v1").unwrap();
        let engine = VerificationEngine::new(Some(std::sync::Arc::new(forge_store::Storage::open_in_memory().unwrap())));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let first = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!first.cached);
        std::fs::write(root.join("source.txt"), "v2").unwrap();
        let changed = engine.execute(&root, &plan, None, None).await.unwrap();
        assert!(!changed.cached);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn verification_rules_escalate_level_for_contract_paths() {
        let root = temp_project(
            "rules",
            r#"
[[commands]]
id = "unit"
capability = "test"
program = "sh"
args = ["-c", "true"]

[[verification.rules]]
name = "docs"
paths = ["docs/**", "**/*.md"]
minimum_level = 1

[[verification.rules]]
name = "public-contract"
paths = ["contracts/**"]
minimum_level = 4
"#,
        );
        let engine = VerificationEngine::new(None);
        let docs = engine.plan(&root, VerificationLevel::L2, &["docs/readme.md".into()]).unwrap();
        assert_eq!(docs.level, VerificationLevel::L2);
        let contract = engine.plan(&root, VerificationLevel::L2, &["contracts/api.proto".into()]).unwrap();
        assert_eq!(contract.level, VerificationLevel::L4);
        assert!(contract.rationale.iter().any(|r| r.contains("public-contract")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn concurrent_identical_verifications_share_one_job() {
        let root = temp_project(
            "inflight",
            r#"
[[commands]]
id = "slow"
capability = "test"
program = "sh"
args = ["-c", "sleep 0.2; echo run >> count.txt; echo ok"]
"#,
        );
        let engine = std::sync::Arc::new(VerificationEngine::new(None));
        let plan = engine.plan(&root, VerificationLevel::L2, &[]).unwrap();
        let (a, b) = tokio::join!(
            engine.execute(&root, &plan, None, None),
            engine.execute(&root, &plan, None, None),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(a.outcome, VerificationOutcome::Passed);
        assert_eq!(b.outcome, VerificationOutcome::Passed);
        assert!(a.deduplicated ^ b.deduplicated);
        let lines = std::fs::read_to_string(root.join("count.txt")).unwrap().lines().count();
        assert_eq!(lines, 1);
        let _ = std::fs::remove_dir_all(root);
    }
}
