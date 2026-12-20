//! Project configuration for deterministic execution: resource capacities, read-only
//! reference sources, command rules/constraints, and preflight checks.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub const CONFIG_PATH: &str = ".agent/project.toml";

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ProjectConfig {
    #[serde(default)]
    pub commands: Vec<CommandConfig>,
    #[serde(default)]
    pub resources: BTreeMap<String, usize>,
    #[serde(default)]
    pub references: Vec<ReferenceConfig>,
    #[serde(default, alias = "command_resources")]
    pub command_rules: Vec<CommandRule>,
    #[serde(default, alias = "command_constraints")]
    pub constraints: Vec<CommandConstraint>,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
    #[serde(default)]
    pub progress: ProgressConfig,
    #[serde(default)]
    pub execution: ExecutionConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ModelConfig {
    pub tier: String,
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProgressConfig {
    #[serde(default = "default_max_identical_probes")]
    pub max_identical_probes: usize,
    #[serde(default = "default_max_repeated_failures")]
    pub max_repeated_failures: usize,
    #[serde(default = "default_warn_requests")]
    pub warn_requests_without_edit: usize,
    #[serde(default = "default_intervene_requests")]
    pub intervene_requests_without_edit: usize,
}

impl Default for ProgressConfig {
    fn default() -> Self {
        Self {
            max_identical_probes: default_max_identical_probes(),
            max_repeated_failures: default_max_repeated_failures(),
            warn_requests_without_edit: default_warn_requests(),
            intervene_requests_without_edit: default_intervene_requests(),
        }
    }
}

fn default_max_identical_probes() -> usize { 8 }
fn default_max_repeated_failures() -> usize { 3 }
fn default_warn_requests() -> usize { 8 }
fn default_intervene_requests() -> usize { 18 }

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ExecutionConfig {
    #[serde(default)]
    pub reuse_workers: Option<bool>,
    #[serde(default)]
    pub max_tasks_per_worker: Option<usize>,
    #[serde(default)]
    pub max_context_tokens: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct CommandConfig {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub capability: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_cwd")]
    pub cwd: String,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ReferenceConfig {
    pub id: String,
    pub path: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default = "default_access")]
    pub access: String,
    #[serde(default = "default_required")]
    pub required: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct CommandRule {
    pub program: String,
    #[serde(default)]
    pub args_contain: Vec<String>,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default = "default_scope")]
    pub scope: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct CommandConstraint {
    pub program: String,
    #[serde(default)]
    pub args_contain: Vec<String>,
    #[serde(default)]
    pub forbidden_args: Vec<String>,
    #[serde(default)]
    pub reason: String,
}

fn default_cwd() -> String {
    ".".into()
}
fn default_timeout() -> u64 {
    300
}
fn default_kind() -> String {
    "source".into()
}
fn default_access() -> String {
    "read_only".into()
}
fn default_required() -> bool {
    true
}
fn default_scope() -> String {
    "host".into()
}

pub fn load(root: &Path) -> Result<ProjectConfig, String> {
    let path = root.join(CONFIG_PATH);
    if !path.exists() {
        return Ok(ProjectConfig::default());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Validate a command against configured and built-in deterministic constraints.
/// These constraints are about invalid argument combinations, not policy approval.
pub fn validate_command(config: &ProjectConfig, program: &str, args: &[String]) -> Result<(), String> {
    let base = program_base(program);
    for rule in &config.constraints {
        if !program_matches(&rule.program, program, &base) {
            continue;
        }
        if rule.args_contain.iter().all(|needle| arg_present(args, needle)) {
            for forbidden in &rule.forbidden_args {
                if args.iter().any(|a| a == forbidden || a.starts_with(&format!("{forbidden}="))) {
                    let reason = if rule.reason.trim().is_empty() {
                        format!("{program} does not accept {forbidden} with these arguments")
                    } else {
                        rule.reason.clone()
                    };
                    return Err(reason);
                }
            }
        }
    }
    // Built-in: the NSH test host takes its window size from the device/target, so
    // width/height overrides are only meaningful for headless targets.
    if base == "nsh"
        && args.iter().any(|a| a == "test")
        && args.iter().any(|a| a == "ios" || a == "--target=ios")
        && args.iter().any(|a| a == "--width" || a == "--height" || a.starts_with("--width=") || a.starts_with("--height="))
    {
        return Err("nsh test --target ios does not accept --width/--height; use a window size only on headless targets".into());
    }
    Ok(())
}

/// Reject attempts to mutate shared toolchain caches (Cargo registry/targets, pnpm store,
/// NSH cache). Builds that legitimately write a cache must be launched by the toolchain
/// itself (e.g. `cargo`), not by workers moving files around.
pub fn shared_cache_violation(program: &str, args: &[String]) -> Option<String> {
    const PROTECTED: &[&str] = &["/.cargo/targets", "/.cargo/registry", "/.cargo/git", "/.pnpm-store", "/.cache/nsh"];
    let base = program_base(program);
    let touched = args.iter().find(|arg| {
        let expanded = expand_home(arg);
        PROTECTED.iter().any(|p| expanded.contains(p))
    })?;
    if matches!(base.as_str(), "cargo" | "rustc" | "pnpm" | "npm" | "npx" | "node") {
        return None;
    }
    let mutators = ["mv", "cp", "rm", "chmod", "chown", "ln", "touch", "tee", "rsync", "install", "unlink"];
    if mutators.contains(&base.as_str()) || base == "sed" {
        return Some(format!("{base} would modify shared toolchain cache path {touched}"));
    }
    if matches!(base.as_str(), "sh" | "bash" | "zsh" | "fish") {
        let joined = args.join(" ").to_lowercase();
        let markers = ["mv ", "cp ", "rm ", "chmod ", "chown ", "ln ", "touch ", "tee ", "sed -i", " > ", ">>", "rsync ", "unlink "];
        if markers.iter().any(|m| joined.contains(m)) {
            return Some(format!("shell command would modify shared toolchain cache path {touched}"));
        }
    }
    None
}

fn expand_home(arg: &str) -> String {
    if let Some(rest) = arg.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest).to_string_lossy().into_owned();
        }
    }
    arg.to_string()
}

pub fn program_base(program: &str) -> String {
    Path::new(program)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.to_string())
}

pub fn program_matches(rule: &str, program: &str, base: &str) -> bool {
    rule == "*" || rule == program || rule == base
}

pub fn arg_present(args: &[String], needle: &str) -> bool {
    args.iter().any(|a| a == needle || a == &format!("--{needle}") || a.starts_with(&format!("--{needle}=")))
}

/// Resolve a project-relative path, refusing absolute paths, `..`, and `.git`.
pub fn safe_relative(raw: &str) -> Result<PathBuf, String> {
    let path = Path::new(raw);
    if raw.is_empty() {
        return Err("path must not be empty".into());
    }
    if path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
        return Err(format!("{raw} must be a relative path inside the project"));
    }
    if path.components().any(|c| c.as_os_str() == ".git") {
        return Err(format!("{raw} points into .git"));
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_resources_references_and_rules() {
        let toml = r#"
[resources]
nsh_test = 1
cargo_target = 2

[[references]]
id = "legacy"
path = ".ref/swift-legacy"
kind = "source"

[[command_resources]]
program = "nsh"
args_contain = ["test"]
resources = ["nsh_test"]
scope = "host"
"#;
        let cfg: ProjectConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.resources.get("nsh_test"), Some(&1));
        assert_eq!(cfg.resources.get("cargo_target"), Some(&2));
        assert_eq!(cfg.references.len(), 1);
        assert_eq!(cfg.references[0].access, "read_only");
        assert!(cfg.references[0].required);
        assert_eq!(cfg.command_rules[0].args_contain, vec!["test"]);
    }

    #[test]
    fn rejects_ios_test_with_window_size() {
        let cfg = ProjectConfig::default();
        assert!(validate_command(&cfg, "nsh", &args(&["test", "--target", "ios", "--width", "402"])).is_err());
        assert!(validate_command(&cfg, "nsh", &args(&["test", "--target", "ios"])).is_ok());
        assert!(validate_command(&cfg, "nsh", &args(&["test", "--width", "402"])).is_ok());
    }

    #[test]
    fn configured_constraint_applies() {
        let cfg: ProjectConfig = toml::from_str(
            r#"
[[constraints]]
program = "nsh"
args_contain = ["test", "ios"]
forbidden_args = ["--timeout"]
reason = "ios tests use the device timeout"
"#,
        )
        .unwrap();
        let err = validate_command(&cfg, "/usr/local/bin/nsh", &args(&["test", "--target", "ios", "--timeout", "5"])).unwrap_err();
        assert!(err.contains("device timeout"));
        assert!(validate_command(&cfg, "nsh", &args(&["test", "macos", "--timeout", "5"])).is_ok());
    }

    #[test]
    fn shared_cache_mutations_are_flagged_but_cargo_builds_are_allowed() {
        assert!(shared_cache_violation("sh", &args(&["-c", "mv ~/.cargo/targets/shared-deps /tmp/x"])).is_some());
        assert!(shared_cache_violation("mv", &args(&["/Users/x/.cargo/targets/a", "/tmp/a"])).is_some());
        assert!(shared_cache_violation("cargo", &args(&["test"])).is_none());
        assert!(shared_cache_violation("sh", &args(&["-c", "CARGO_TARGET_DIR=$HOME/.cargo/targets cargo test"])).is_none());
        assert!(shared_cache_violation("sh", &args(&["-c", "echo hi"])).is_none());
    }
}
