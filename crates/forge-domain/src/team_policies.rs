use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MembershipPolicy {
    #[serde(default = "default_true")]
    pub dynamic: bool,
    #[serde(default)]
    pub allow_temporary_agents: bool,
    #[serde(default = "default_max_members")]
    pub max_members: u32,
    #[serde(default = "default_max_active_agents")]
    pub max_active_agents: u32,
}

fn default_max_members() -> u32 {
    12
}

fn default_max_active_agents() -> u32 {
    4
}

impl Default for MembershipPolicy {
    fn default() -> Self {
        Self {
            dynamic: true,
            allow_temporary_agents: false,
            max_members: default_max_members(),
            max_active_agents: default_max_active_agents(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SelectionPolicy {
    #[serde(default = "default_capability_weight")]
    pub capability_weight: f32,
    #[serde(default = "default_quality_weight")]
    pub historical_quality_weight: f32,
    #[serde(default = "default_affinity_weight")]
    pub project_affinity_weight: f32,
    #[serde(default = "default_reuse_weight")]
    pub context_reuse_weight: f32,
    #[serde(default = "default_cost_weight")]
    pub cost_weight: f32,
    #[serde(default = "default_delay_weight")]
    pub delay_weight: f32,
    #[serde(default = "default_coordination_weight")]
    pub coordination_weight: f32,
}

fn default_capability_weight() -> f32 {
    0.35
}
fn default_quality_weight() -> f32 {
    0.25
}
fn default_affinity_weight() -> f32 {
    0.10
}
fn default_reuse_weight() -> f32 {
    0.10
}
fn default_cost_weight() -> f32 {
    0.08
}
fn default_delay_weight() -> f32 {
    0.07
}
fn default_coordination_weight() -> f32 {
    0.05
}

impl Default for SelectionPolicy {
    fn default() -> Self {
        Self {
            capability_weight: default_capability_weight(),
            historical_quality_weight: default_quality_weight(),
            project_affinity_weight: default_affinity_weight(),
            context_reuse_weight: default_reuse_weight(),
            cost_weight: default_cost_weight(),
            delay_weight: default_delay_weight(),
            coordination_weight: default_coordination_weight(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CommunicationPolicy {
    #[serde(default = "default_broadcast")]
    pub broadcast: String,
    #[serde(default = "default_true")]
    pub prefer_artifacts: bool,
    #[serde(default = "default_true")]
    pub prefer_contracts: bool,
    #[serde(default = "default_question_depth")]
    pub max_question_depth: u32,
    #[serde(default = "default_followups")]
    pub max_followups_per_question: u32,
    #[serde(default = "default_delegation_depth")]
    pub max_delegation_depth: u32,
    #[serde(default = "default_pending_questions")]
    pub max_pending_questions_per_agent: u32,
}

fn default_broadcast() -> String {
    "restricted".into()
}
fn default_question_depth() -> u32 {
    3
}
fn default_followups() -> u32 {
    3
}
fn default_delegation_depth() -> u32 {
    2
}
fn default_pending_questions() -> u32 {
    8
}

impl Default for CommunicationPolicy {
    fn default() -> Self {
        Self {
            broadcast: default_broadcast(),
            prefer_artifacts: true,
            prefer_contracts: true,
            max_question_depth: default_question_depth(),
            max_followups_per_question: default_followups(),
            max_delegation_depth: default_delegation_depth(),
            max_pending_questions_per_agent: default_pending_questions(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TeamExecutionPolicy {
    #[serde(default = "default_planning")]
    pub planning: String,
    #[serde(default = "default_workspace")]
    pub workspace: String,
    #[serde(default = "default_integration")]
    pub integration: String,
}

fn default_planning() -> String {
    "adaptive".into()
}
fn default_workspace() -> String {
    "auto".into()
}
fn default_integration() -> String {
    "incremental".into()
}

impl Default for TeamExecutionPolicy {
    fn default() -> Self {
        Self {
            planning: default_planning(),
            workspace: default_workspace(),
            integration: default_integration(),
        }
    }
}
