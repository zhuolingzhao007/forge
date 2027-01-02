use forge_codegraph::{CodeGraphProvider, LocalCodeGraphProvider};
use forge_domain::ForgeError;
use forge_domain::{VerificationLevel, VerificationRecord, VerificationStore, now_millis};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::watch;

pub mod action_graph;
pub use action_graph::*;

mod config;
mod fingerprint;
mod runner;

#[cfg(test)]
use forge_store::Storage;

pub use config::validate_project_config;
pub(crate) use config::{check_directory, load_project_config};
use fingerprint::*;
use runner::run_check;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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
    #[serde(default)]
    pub workspace_root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_generation: Option<u64>,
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
    #[serde(default)]
    pub resource_wait_ms: u64,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default)]
    pub cached: bool,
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
    #[serde(default)]
    pub feedback: Option<forge_intelligence::VerificationFeedback>,
}

#[derive(Clone)]
pub struct VerificationEngine {
    storage: Option<Arc<dyn VerificationStore>>,
    codegraph: Option<Arc<dyn CodeGraphProvider>>,
    cache_enabled: bool,
    inflight: Arc<tokio::sync::Mutex<HashMap<String, watch::Receiver<Option<VerificationResult>>>>>,
    data_dir: Option<std::path::PathBuf>,
}

impl VerificationEngine {
    pub fn new(storage: Option<Arc<dyn VerificationStore>>) -> Self {
        Self {
            storage,
            codegraph: None,
            cache_enabled: true,
            inflight: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            data_dir: None,
        }
    }

    pub fn with_cache(mut self, enabled: bool) -> Self {
        self.cache_enabled = enabled;
        self
    }

    pub fn with_codegraph(mut self, graph: Arc<dyn CodeGraphProvider>) -> Self {
        self.codegraph = Some(graph);
        self
    }

    /// Journal managed verification commands under `<data_dir>/process-journal/`
    /// so a crashed run's child process trees can be reconciled on next start.
    pub fn with_data_dir(mut self, data_dir: impl Into<std::path::PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    pub fn plan(
        &self,
        project_root: &Path,
        level: VerificationLevel,
        changed: &[String],
    ) -> Result<VerificationPlan, ForgeError> {
        self.plan_with_impact(project_root, level, changed, false)
            .map(|(plan, _)| plan)
    }

    fn workspace_identity(&self, root: &Path) -> String {
        let revision = self
            .codegraph
            .as_ref()
            .map(|g| g.metadata().graph_revision)
            .unwrap_or_default();
        format!("{}:{revision}", root.display())
    }

    fn workspace_generation(&self, root: &Path) -> Result<Option<u64>, ForgeError> {
        match &self.codegraph {
            Some(provider) => provider.workspace_generation(root),
            None => Ok(None),
        }
    }

    fn plan_with_impact(
        &self,
        project_root: &Path,
        level: VerificationLevel,
        changed: &[String],
        include_l1_targets: bool,
    ) -> Result<(VerificationPlan, TestImpactPlan), ForgeError> {
        let root = project_root.canonicalize()?;
        let workspace_generation = self.workspace_generation(&root)?;
        let config = load_project_config(&root)?;
        for path in changed {
            forge_environment::config::safe_relative(path).map_err(ForgeError::InvalidInput)?;
        }
        let mut effective_level = level;
        let mut rule_reasons = Vec::new();
        for rule in &config.verification.rules {
            let lvl = match rule.minimum_level {
                1 => VerificationLevel::L1,
                2 => VerificationLevel::L2,
                3 => VerificationLevel::L3,
                4 => VerificationLevel::L4,
                _ => VerificationLevel::L5,
            };
            if changed.iter().any(|path| {
                rule.paths
                    .iter()
                    .any(|p| forge_domain::paths::path_matches(p, path))
            }) {
                if lvl as u8 > effective_level as u8 {
                    effective_level = lvl;
                }
                rule_reasons.push(format!(
                    "rule '{}' matches changed paths -> min {}",
                    rule.name,
                    lvl.as_str()
                ));
            }
        }
        let level = effective_level;
        let env_config = forge_environment::load_config(&root).map_err(ForgeError::InvalidInput)?;
        let configured = config.commands;

        let mut checks = Vec::new();
        let mut rationale = Vec::new();
        let wanted: &[&str] = match level {
            VerificationLevel::L1 => &["type-check", "lint"],
            VerificationLevel::L2 | VerificationLevel::L3 => {
                &["type-check", "lint", "targeted-test", "test"]
            }
            VerificationLevel::L4 | VerificationLevel::L5 => {
                &[
                    "type-check",
                    "lint",
                    "targeted-test",
                    "test",
                    "integration-test",
                    "verify",
                    "model-check",
                ]
            }
        };

        rationale.extend(rule_reasons);
        if !configured.is_empty() {
            for command in configured {
                if !wanted.contains(&command.capability.as_str()) {
                    continue;
                }
                forge_environment::validate_command(&env_config, &command.program, &command.args)
                    .map_err(|reason| ForgeError::InvalidInput(format!("command '{}': {reason}", command.id)))?;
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
            // Optimize built-in Cargo plans:
            // 1) For L1..L3 with concrete changed files inside 1..=3 Cargo workspace member crates
            //    (without root Cargo.toml/Cargo.lock edits), scope `cargo check/test` to `-p <crate>`.
            // 2) Drop redundant `cargo check` when `cargo test` already compiles the exact same target.
            if matches!(level, VerificationLevel::L1 | VerificationLevel::L2 | VerificationLevel::L3) {
                if let Some(crates) = affected_cargo_workspace_crates(&root, changed) {
                    let mut scoped = Vec::new();
                    for check in checks.drain(..) {
                        if check.program == "cargo"
                            && matches!(check.args.first().map(String::as_str), Some("check" | "test"))
                            && !check.args.iter().any(|a| a == "-p" || a == "--package")
                        {
                            let mut args = check.args.clone();
                            for pkg in &crates {
                                args.push("-p".into());
                                args.push(pkg.clone());
                            }
                            scoped.push(VerificationCheck {
                                id: format!("{}-scoped", check.id),
                                args,
                                ..check
                            });
                        } else {
                            scoped.push(check);
                        }
                    }
                    checks = scoped;
                    rationale.push(format!(
                        "scoped Cargo checks to affected workspace crate(s): {}",
                        crates.join(", ")
                    ));
                }
            }
            deduplicate_subsumed_cargo_checks(&mut checks);
        }

        let local = LocalCodeGraphProvider::new();
        let graph = self.codegraph.as_deref().unwrap_or(&local);
        let targets = if level != VerificationLevel::L1 || include_l1_targets {
            config.test_targets.as_slice()
        } else {
            &[]
        };
        let impact = action_graph::test_impact(&root, changed, targets, graph);
        for selected in &impact.selected {
            let target = &selected.target;
            if checks
                .iter()
                .any(|c| c.program == target.program && c.args == target.args && c.cwd == target.cwd)
            {
                continue;
            }
            forge_environment::validate_command(&env_config, &target.program, &target.args).map_err(
                |reason| ForgeError::InvalidInput(format!("test target '{}': {reason}", target.id)),
            )?;
            rationale.push(format!("{}: {}", target.id, selected.reason));
            checks.push(VerificationCheck {
                id: format!("test-target:{}", target.id),
                kind: "test".into(),
                program: target.program.clone(),
                args: target.args.clone(),
                cwd: target.cwd.clone(),
                timeout_seconds: target.timeout_seconds,
            });
        }
        for check in &checks {
            check_directory(&root, &check.cwd)?;
        }
        if !changed.is_empty() {
            rationale.push(format!("changed paths considered: {}", changed.join(", ")));
        }
        if checks.is_empty() {
            rationale.push("no verification commands discovered for this level".into());
        }

        let checks_json = serde_json::to_string(&checks).unwrap_or_default();
        let revision = blake3::hash(checks_json.as_bytes()).to_hex().to_string()[..12].to_string();
        Ok((
            VerificationPlan {
                id: uuid::Uuid::new_v4().to_string(),
                workspace_root: root,
                workspace_generation,
                revision,
                level,
                checks,
                rationale,
                confidence: 0.8,
            },
            impact,
        ))
    }

    pub async fn execute(
        &self,
        project_root: &Path,
        plan: &VerificationPlan,
        project_id: Option<&str>,
        run_id: Option<&str>,
    ) -> Result<VerificationResult, ForgeError> {
        let root = project_root.canonicalize()?;
        if (!plan.workspace_root.as_os_str().is_empty() && plan.workspace_root != root)
            || self.workspace_generation(&root)? != plan.workspace_generation
        {
            return Err(ForgeError::InvalidInput(
                "verification plan belongs to another workspace".into(),
            ));
        }
        for check in &plan.checks {
            check_directory(&root, &check.cwd)?;
        }
        // Compute workspace state hash ONCE off the async executor thread and reuse it for
        // both the plan fingerprint and every per-check cache key.
        let state_fp = if self.cache_enabled {
            let root_for_hash = root.clone();
            let hash = tokio::task::spawn_blocking(move || workspace_state_hash(&root_for_hash))
                .await
                .unwrap_or_else(|_| workspace_state_hash(&root));
            format!("{}:{}:{hash}", project_id.unwrap_or_default(), self.workspace_identity(&root))
        } else {
            String::new()
        };
        let cache_key = if self.cache_enabled {
            Some(project_fingerprint_with_state(&state_fp, plan))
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
        let env_config = forge_environment::load_config(&root).map_err(ForgeError::InvalidInput)?;
        let coordinator = forge_environment::ResourceCoordinator::from_config(root.clone(), &env_config);
        let supervisor = forge_environment::ProcessSupervisor::new(self.data_dir.clone());
        let mut results = Vec::new();
        for check in &plan.checks {
            let check_key = check_cache_key(check, &state_fp);
            if self.cache_enabled {
                if let Some(storage) = &self.storage {
                    if let Ok(Some((_outcome, json))) = storage.cache_get(&check_key) {
                        if let Ok(mut cached) = serde_json::from_str::<CheckResult>(&json) {
                            cached.cached = true;
                            results.push(cached);
                            continue;
                        }
                    }
                }
            }
            let mut result = run_check(&root, check, &env_config, &coordinator, &supervisor).await;
            result.cached = false;
            if self.cache_enabled {
                if let Some(storage) = &self.storage {
                    let _ = storage.cache_put(&check_key, result.outcome.as_str(), &serde_json::to_string(&result).unwrap_or_default());
                }
            }
            results.push(result);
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
        let feedback_inputs: Vec<forge_intelligence::CheckDiagnosticInput> = results
            .iter()
            .map(|c| forge_intelligence::CheckDiagnosticInput {
                check_id: c.check_id.clone(),
                outcome: c.outcome.as_str().to_string(),
                stdout: c.stdout_tail.clone(),
                stderr: c.stderr_tail.clone(),
                error: c.error.clone(),
            })
            .collect();
        let feedback = forge_intelligence::aggregate_diagnostics(&feedback_inputs, outcome.as_str());
        let all_cached = !results.is_empty() && results.iter().all(|c| c.cached);
        let result = VerificationResult {
            outcome,
            executed_level: plan.level,
            checks: results,
            missing_checks,
            duration_ms: started.elapsed().as_millis() as u64,
            cached: all_cached,
            deduplicated: false,
            feedback: Some(feedback),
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
            let record = VerificationRecord {
                id: uuid::Uuid::new_v4().to_string(),
                project_id: project_id.map(|s| s.to_string()),
                run_id: run_id.map(|s| s.to_string()),
                outcome: result.outcome.as_str().to_string(),
                executed_level: plan.level.as_str().to_string(),
                plan_json: serde_json::to_string(plan).unwrap_or_default(),
                result_json: serde_json::to_string(&result).unwrap_or_default(),
                created_at: now_millis(),
            };
            if let Err(err) = storage.insert_verification(&record) {
                eprintln!("[forge] failed to record verification result: {err}");
            }
        }
        Ok(result)
    }
}

/// Ties cache reuse to the verification plan and the actual workspace state:
/// git revision/diff plus untracked file contents, or a deterministic tree hash
/// outside git or before the first commit. Untracked contents matter because
/// agents create files before the integrator commits them.
#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
