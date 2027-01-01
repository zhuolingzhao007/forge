use crate::agents::{CapabilityRequirement, EvolutionPolicy};
use crate::ids::{
    AgentId, AgentInstanceId, ConversationId, ProjectId, SessionId, TeamId, TeamInstanceId,
};
use serde::{Deserialize, Serialize};
pub use crate::team_policies::*;

fn default_version() -> String {
    "1.0.0".into()
}

fn default_true() -> bool {
    true
}

fn default_max_agents() -> usize {
    4
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamDefinitionStatus {
    Active,
    Archived,
    Temporary,
}

impl TeamDefinitionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
            Self::Temporary => "temporary",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => Self::Active,
            "archived" => Self::Archived,
            "temporary" => Self::Temporary,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamStatus {
    Active,
    Paused,
    Completed,
    Failed,
    Archived,
}

impl TeamStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Archived => "archived",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => Self::Active,
            "paused" => Self::Paused,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "archived" => Self::Archived,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinationMode {
    Single,
    LeadWorker,
    Peer,
    Parallel,
    GeneratorReviewer,
    Competitive,
    Dynamic,
    Adaptive,
}

impl CoordinationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::LeadWorker => "lead_worker",
            Self::Peer => "peer",
            Self::Parallel => "parallel",
            Self::GeneratorReviewer => "generator_reviewer",
            Self::Competitive => "competitive",
            Self::Dynamic => "dynamic",
            Self::Adaptive => "adaptive",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace('-', "_");
        Some(match normalized.as_str() {
            "single" => Self::Single,
            "lead_worker" | "leadworker" => Self::LeadWorker,
            "peer" => Self::Peer,
            "parallel" => Self::Parallel,
            "generator_reviewer" | "reviewer" => Self::GeneratorReviewer,
            "competitive" => Self::Competitive,
            "dynamic" => Self::Dynamic,
            "adaptive" | "auto" => Self::Adaptive,
            _ => return None,
        })
    }
}

impl Default for CoordinationMode {
    fn default() -> Self {
        Self::Adaptive
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamDefinition {
    pub id: TeamId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub active_revision: u64,
    #[serde(default = "active_team_definition_status")]
    pub status: TeamDefinitionStatus,
    pub created_at: i64,
    pub updated_at: i64,
}

fn active_team_definition_status() -> TeamDefinitionStatus {
    TeamDefinitionStatus::Active
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamIdentity {
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
}

impl Default for TeamIdentity {
    fn default() -> Self {
        Self {
            name: String::new(),
            version: default_version(),
            description: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamMemberDefinition {
    pub agent_id: AgentId,
    #[serde(default)]
    pub revision: Option<u64>,
    #[serde(default)]
    pub responsibility: Option<String>,
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub slot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub parent_slot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub max_swarm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub overrides: Option<crate::org::SlotOverrides>,
}

/// A frozen Team template revision. `members` are resolved against
/// AgentDefinitions at instantiation time; `revision: None` pins the active
/// agent revision at that moment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamRevision {
    pub team_id: TeamId,
    pub revision: u64,
    pub identity: TeamIdentity,
    #[serde(default)]
    pub members: Vec<TeamMemberDefinition>,
    #[serde(default)]
    pub coordination: CoordinationMode,
    #[serde(default)]
    pub membership_policy: MembershipPolicy,
    #[serde(default)]
    pub selection_policy: SelectionPolicy,
    #[serde(default)]
    pub communication_policy: CommunicationPolicy,
    #[serde(default)]
    pub execution_policy: TeamExecutionPolicy,
    #[serde(default)]
    pub evolution_policy: EvolutionPolicy,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub org_edges: Vec<crate::org::OrgEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub approver_title: Option<String>,
    #[serde(default)]
    pub content_hash: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)] pub claim_gate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub landing: Option<crate::org::OrgLandingPolicy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MembershipOrigin {
    UserSelected,
    TeamTemplate,
    AutoSelected,
    Delegated,
    TemporarySpecialist,
}

impl MembershipOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserSelected => "user_selected",
            Self::TeamTemplate => "team_template",
            Self::AutoSelected => "auto_selected",
            Self::Delegated => "delegated",
            Self::TemporarySpecialist => "temporary_specialist",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "user_selected" => Self::UserSelected,
            "team_template" => Self::TeamTemplate,
            "auto_selected" => Self::AutoSelected,
            "delegated" => Self::Delegated,
            "temporary_specialist" => Self::TemporarySpecialist,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemberBinding {
    pub instance_id: AgentInstanceId,
    pub agent_id: AgentId,
    pub agent_revision: u64,
    pub joined_at: i64,
    pub origin: MembershipOrigin,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub responsibility: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamInstance {
    pub id: TeamInstanceId,
    #[serde(default)]
    pub team_id: Option<TeamId>,
    #[serde(default)]
    pub team_revision: Option<u64>,
    #[serde(default)]
    pub conversation_id: Option<ConversationId>,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    pub status: TeamStatus,
    pub revision: u64,
    #[serde(default)]
    pub members: Vec<MemberBinding>,
    #[serde(default)]
    pub coordination: CoordinationMode,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentInstanceStatus {
    Created,
    Initializing,
    Idle,
    Assigned,
    Running,
    WaitingTool,
    WaitingDependency,
    WaitingApproval,
    Reviewing,
    Draining,
    Interrupted,
    Suspended,
    Failed,
    Disposed,
}

impl AgentInstanceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Initializing => "initializing",
            Self::Idle => "idle",
            Self::Assigned => "assigned",
            Self::Running => "running",
            Self::WaitingTool => "waiting_tool",
            Self::WaitingDependency => "waiting_dependency",
            Self::WaitingApproval => "waiting_approval",
            Self::Reviewing => "reviewing",
            Self::Draining => "draining",
            Self::Interrupted => "interrupted",
            Self::Suspended => "suspended",
            Self::Failed => "failed",
            Self::Disposed => "disposed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "created" => Self::Created,
            "initializing" => Self::Initializing,
            "idle" => Self::Idle,
            "assigned" => Self::Assigned,
            "running" => Self::Running,
            "waiting_tool" => Self::WaitingTool,
            "waiting_dependency" => Self::WaitingDependency,
            "waiting_approval" => Self::WaitingApproval,
            "reviewing" => Self::Reviewing,
            "draining" => Self::Draining,
            "interrupted" => Self::Interrupted,
            "suspended" => Self::Suspended,
            "failed" => Self::Failed,
            "disposed" => Self::Disposed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentInstance {
    pub id: AgentInstanceId,
    pub agent_id: AgentId,
    pub agent_revision: u64,
    #[serde(default)]
    pub team_instance_id: Option<TeamInstanceId>,
    #[serde(default)]
    pub conversation_id: Option<ConversationId>,
    pub display_name: String,
    pub status: AgentInstanceStatus,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub current_assignment: Option<String>,
    #[serde(default)]
    pub session_id: Option<SessionId>,
    #[serde(default)]
    pub assignment_json: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SelectionBudget {
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    #[serde(default)]
    pub max_cost: Option<f64>,
    #[serde(default)]
    pub max_total_ms: Option<u64>,
}

impl Default for SelectionBudget {
    fn default() -> Self {
        Self {
            max_agents: default_max_agents(),
            max_cost: None,
            max_total_ms: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamSelectionMode {
    Minimal,
    Balanced,
    Fastest,
}

impl Default for TeamSelectionMode {
    fn default() -> Self {
        Self::Balanced
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CandidateScore {
    pub capability: f64,
    pub project_affinity: f64,
    pub historical_quality: f64,
    pub context_reuse: f64,
    pub expected_cost: f64,
    pub expected_delay: f64,
    pub coordination_cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SelectedAgent {
    pub agent_id: AgentId,
    pub agent_revision: u64,
    pub display_name: String,
    pub score: f64,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamAlternative {
    pub label: String,
    pub members: Vec<AgentId>,
    pub estimated_quality: f64,
    pub estimated_makespan_ms: u64,
    pub estimated_cost: f64,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SelectionReason {
    pub agent_id: Option<AgentId>,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SelectionResult {
    pub members: Vec<SelectedAgent>,
    #[serde(default)]
    pub uncovered: Vec<CapabilityRequirement>,
    pub complete: bool,
    #[serde(default)]
    pub estimated_duration_ms: Option<u64>,
    #[serde(default)]
    pub estimated_cost: Option<f64>,
    pub confidence: f32,
    #[serde(default)]
    pub alternatives: Vec<TeamAlternative>,
    #[serde(default)]
    pub reasons: Vec<SelectionReason>,
}
