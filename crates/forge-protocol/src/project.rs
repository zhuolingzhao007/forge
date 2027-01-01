//! Public desktop contract for preparing a workspace. Paths inside a project are relative.
use crate::graph::GraphFreshness;
use crate::runtime::ModelRef;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ProjectProvider {
    #[default]
    Builtin,
    External,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ProjectPhase {
    #[default]
    Starting,
    Scanning,
    Ready,
    Empty,
    Paused,
    Failed,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ProjectAction {
    Start,
    Pause,
    Resume,
    Rebuild,
    Check,
    ExternalInit,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct ProjectPrepareRequest {
    pub project_id: String,
    pub action: Option<ProjectAction>,
    pub provider: Option<ProjectProvider>,
    pub module: Option<String>,
    pub collapsed: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectStatusRequest {
    pub project_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct ProjectRebindRequest {
    pub project_id: String,
    pub path: String,
    pub replacement: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ProjectRemovalMode {
    Archive,
    Delete,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectRemoveRequest {
    pub project_id: String,
    pub mode: ProjectRemovalMode,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectRemoveResult {
    pub ok: bool,
    pub mode: ProjectRemovalMode,
    pub removed_runs: u64,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectModule {
    pub path: String,
    pub name: String,
    pub markers: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectRule {
    pub path: String,
    pub preview: String,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectCommand {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub source: String,
    pub available: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectOverview {
    pub project_id: String,
    pub root: String,
    pub generation: u64,
    pub revision: u64,
    pub updated_at: i64,
    pub phase: ProjectPhase,
    pub provider: ProjectProvider,
    pub active_provider: ProjectProvider,
    pub external_available: bool,
    pub replaced: bool,
    pub collapsed: bool,
    pub git: bool,
    pub modules: Vec<ProjectModule>,
    pub module: String,
    pub rules: Vec<ProjectRule>,
    pub commands: Vec<ProjectCommand>,
    pub config_draft: String,
    pub issues: Vec<String>,
    pub files: usize,
    pub total: usize,
    pub symbols: usize,
    pub skipped: usize,
    pub current_path: String,
    pub recent: Vec<String>,
    pub freshness: GraphFreshness,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct ProjectAnalyzeRequest {
    pub project_id: String,
    #[cfg_attr(test, ts(optional = nullable))]
    pub model: Option<ModelRef>,
    pub thinking_level: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectAnalysis {
    pub project_id: String,
    pub revision: u64,
    pub content: String,
    pub sources: Vec<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ProjectRuleTarget {
    #[serde(rename = "AGENTS.md")]
    Agents,
    #[serde(rename = ".agent/project.toml")]
    Config,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectRuleRequest {
    pub project_id: String,
    pub target: ProjectRuleTarget,
    pub content: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectRuleApplyRequest {
    #[serde(flatten)]
    pub rule: ProjectRuleRequest,
    pub expected_hash: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectRulePreview {
    pub diff: String,
    pub expected_hash: String,
}
