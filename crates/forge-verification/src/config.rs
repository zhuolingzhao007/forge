use crate::action_graph::TestTarget;
use forge_domain::ForgeError;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize, Default)]
pub(crate) struct ProjectConfig {
    #[serde(default)]
    pub(crate) commands: Vec<CommandConfig>,
    #[serde(default)]
    pub(crate) verification: VerificationRules,
    #[serde(default)]
    pub(crate) test_targets: Vec<TestTarget>,
}

fn parse_project_config(text: &str) -> Result<ProjectConfig, ForgeError> {
    toml::from_str(text).map_err(|e| ForgeError::InvalidInput(format!(".agent/project.toml: {e}")))
}

pub fn validate_project_config(text: &str) -> Result<(), ForgeError> {
    parse_project_config(text).map(|_| ())
}

pub(crate) fn load_project_config(root: &Path) -> Result<ProjectConfig, ForgeError> {
    let path = root.join(".agent/project.toml");
    if !path.try_exists()? {
        return Ok(ProjectConfig::default());
    }
    if !path.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(ForgeError::InvalidInput(
            "project config outside workspace".into(),
        ));
    }
    parse_project_config(&std::fs::read_to_string(path)?)
}

pub(crate) fn check_directory(root: &Path, cwd: &str) -> Result<PathBuf, ForgeError> {
    let rel = forge_environment::config::safe_relative(cwd).map_err(ForgeError::InvalidInput)?;
    let dir = root.join(rel).canonicalize()?;
    if !dir.starts_with(root) || !dir.is_dir() {
        return Err(ForgeError::InvalidInput(format!(
            "invalid verification directory: {cwd}"
        )));
    }
    Ok(dir)
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct VerificationRules {
    #[serde(default)]
    pub(crate) rules: Vec<VerificationRule>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct VerificationRule {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) paths: Vec<String>,
    pub(crate) minimum_level: u8,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CommandConfig {
    pub(crate) id: String,
    pub(crate) capability: String,
    pub(crate) program: String,
    #[serde(default)]
    pub(crate) args: Vec<String>,
    #[serde(default = "default_cwd")]
    pub(crate) cwd: String,
    #[serde(default = "default_timeout")]
    pub(crate) timeout_seconds: u64,
}

fn default_cwd() -> String {
    ".".into()
}
fn default_timeout() -> u64 {
    300
}
