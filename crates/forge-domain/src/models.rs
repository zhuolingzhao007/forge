use crate::ids::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub root: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStrategy {
    Direct,
    Focused,
    Planned,
    Parallel,
}

impl ExecutionStrategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Focused => "focused",
            Self::Planned => "planned",
            Self::Parallel => "parallel",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "direct" => Self::Direct,
            "focused" => Self::Focused,
            "planned" => Self::Planned,
            "parallel" => Self::Parallel,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Created,
    Exploring,
    Planning,
    WaitingApproval,
    Executing,
    Verifying,
    Integrating,
    Reviewing,
    Paused,
    Recovering,
    Completed,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Exploring => "exploring",
            Self::Planning => "planning",
            Self::WaitingApproval => "waiting_approval",
            Self::Executing => "executing",
            Self::Verifying => "verifying",
            Self::Integrating => "integrating",
            Self::Reviewing => "reviewing",
            Self::Paused => "paused",
            Self::Recovering => "recovering",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "created" => Self::Created,
            "exploring" => Self::Exploring,
            "planning" => Self::Planning,
            "waiting_approval" => Self::WaitingApproval,
            "executing" => Self::Executing,
            "verifying" => Self::Verifying,
            "integrating" => Self::Integrating,
            "reviewing" => Self::Reviewing,
            "paused" => Self::Paused,
            "recovering" => Self::Recovering,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

impl RiskLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "low" => Self::Low,
            "medium" => Self::Medium,
            "high" => Self::High,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationLevel {
    L1,
    L2,
    L3,
    L4,
    L5,
}

impl VerificationLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::L1 => "L1",
            Self::L2 => "L2",
            Self::L3 => "L3",
            Self::L4 => "L4",
            Self::L5 => "L5",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.to_ascii_uppercase().as_str() {
            "L1" => Self::L1,
            "L2" => Self::L2,
            "L3" => Self::L3,
            "L4" => Self::L4,
            "L5" => Self::L5,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub project_id: ProjectId,
    pub request: String,
    pub strategy: ExecutionStrategy,
    pub status: RunStatus,
    pub risk: RiskLevel,
    pub base_revision: Option<String>,
    pub plan_revision: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Explore,
    Analyze,
    Specify,
    Design,
    Implement,
    Test,
    Verify,
    Review,
    Integrate,
    Audit,
    Custom,
}

impl TaskKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Explore => "explore",
            Self::Analyze => "analyze",
            Self::Specify => "specify",
            Self::Design => "design",
            Self::Implement => "implement",
            Self::Test => "test",
            Self::Verify => "verify",
            Self::Review => "review",
            Self::Integrate => "integrate",
            Self::Audit => "audit",
            Self::Custom => "custom",
        }
    }

    /// Worker tasks run an LLM agent. A `Verify` task whose skills carry a
    /// `verify:<level>` marker runs Forge's deterministic verification engine instead.
    pub fn profile(&self, skills: &[String]) -> &'static str {
        if *self == Self::Verify && skills.iter().any(|s| s.trim().starts_with("verify:")) {
            "verification"
        } else {
            "worker"
        }
    }

    /// Default skill phase for a worker task of this kind.
    pub fn skill_phase(&self) -> &'static str {
        match self {
            Self::Verify | Self::Test | Self::Audit => "verify",
            Self::Review => "review",
            _ => "implement",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Ready,
    WaitingResources,
    WaitingApproval,
    Running,
    Verifying,
    Blocked,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
    Skipped,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::WaitingResources => "waiting_resources",
            Self::WaitingApproval => "waiting_approval",
            Self::Running => "running",
            Self::Verifying => "verifying",
            Self::Blocked => "blocked",
            Self::Cancelling => "cancelling",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Skipped => "skipped",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "ready" => Self::Ready,
            "waiting_resources" => Self::WaitingResources,
            "waiting_approval" => Self::WaitingApproval,
            "running" => Self::Running,
            "verifying" => Self::Verifying,
            "blocked" => Self::Blocked,
            "cancelling" => Self::Cancelling,
            "succeeded" => Self::Succeeded,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "skipped" => Self::Skipped,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileScope {
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub exclude: Vec<String>,
    pub protected: Vec<String>,
}

impl Default for FileScope {
    fn default() -> Self {
        Self { read: vec!["**".into()], write: vec![], exclude: vec![], protected: vec![] }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub run_id: RunId,
    pub objective: String,
    pub kind: TaskKind,
    pub status: TaskStatus,
    pub dependencies: Vec<TaskId>,
    pub profile: String,
    pub skills: Vec<String>,
    pub scope: FileScope,
    pub isolation: String,
    pub risk: RiskLevel,
    pub acceptance: Vec<AcceptanceId>,
    pub resources: Vec<ResourceRequirement>,
    pub revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Inconclusive,
}

impl AttemptStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Inconclusive => "inconclusive",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "running" => Self::Running,
            "succeeded" => Self::Succeeded,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "inconclusive" => Self::Inconclusive,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attempt {
    pub id: AttemptId,
    pub task_id: TaskId,
    pub number: u32,
    pub session_id: Option<SessionId>,
    pub workspace_id: Option<WorkspaceId>,
    pub status: AttemptStatus,
    pub input_revision: Option<String>,
    pub result_json: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceAccess {
    Shared,
    Exclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceRequirement {
    pub key: String,
    pub units: u32,
    pub access: ResourceAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperienceStatus {
    Candidate,
    Validated,
    Active,
    Promoted,
    Deprecated,
}

impl ExperienceStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Validated => "validated",
            Self::Active => "active",
            Self::Promoted => "promoted",
            Self::Deprecated => "deprecated",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "candidate" => Self::Candidate,
            "validated" => Self::Validated,
            "active" => Self::Active,
            "promoted" => Self::Promoted,
            "deprecated" => Self::Deprecated,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeItem {
    pub id: String,
    pub project_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub content: String,
    pub source: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default = "default_knowledge_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub applied_count: u32,
    #[serde(default)]
    pub last_applied_at: Option<i64>,
}

fn default_knowledge_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Experience {
    pub id: String,
    pub title: String,
    pub rule: String,
    pub scope_json: String,
    pub status: ExperienceStatus,
    pub evidence_json: String,
    pub occurrences: u32,
    pub confidence: f32,
    pub created_at: i64,
    pub last_applied_at: Option<i64>,
    /// Injection policy: `auto` (follow status/confidence) | `pinned` (always
    /// inject) | `muted` (never inject). Learning status stays independent.
    #[serde(default = "default_experience_policy")]
    pub policy: String,
    /// Structured trigger facets (`{"when":{"agent":..,"skills":[..],"paths":[..],"keywords":[..]}}`).
    #[serde(default = "default_facets_json")]
    pub facets_json: String,
}

fn default_experience_policy() -> String {
    "auto".into()
}

fn default_facets_json() -> String {
    "{}".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybookRevision {
    pub id: String,
    pub project_id: String,
    pub revision: u64,
    pub content: String,
    #[serde(default)]
    pub source_ids_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Measurement {
    pub id: String,
    pub project_id: Option<String>,
    pub key: String,
    pub value: String,
    pub unit: Option<String>,
    pub revision: String,
    pub measured_at: i64,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskTransition {
    DependenciesSatisfied,
    ResourcesUnavailable,
    ResourcesAcquired,
    ApprovalRequired,
    ApprovalGranted,
    ImplementationFinished,
    VerificationPassed,
    VerificationFailed,
    DependencyFailed,
    CancelRequested,
    CancelCompleted,
    ExecutionFailed,
    RetryRequested,
    SkipApproved,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_tasks_with_level_marker_use_the_verification_engine() {
        let marker = vec!["verify:L4".to_string()];
        assert_eq!(TaskKind::Verify.profile(&marker), "verification");
        assert_eq!(TaskKind::Verify.profile(&["model-check".into()]), "worker");
        assert_eq!(TaskKind::Implement.profile(&marker), "worker");
        assert_eq!(TaskKind::Verify.skill_phase(), "verify");
        assert_eq!(TaskKind::Test.skill_phase(), "verify");
        assert_eq!(TaskKind::Audit.skill_phase(), "verify");
        assert_eq!(TaskKind::Review.skill_phase(), "review");
        assert_eq!(TaskKind::Implement.skill_phase(), "implement");
    }
}
