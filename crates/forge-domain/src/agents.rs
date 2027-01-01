use crate::ids::{AgentId, CapabilityId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn default_version() -> String {
    "1.0.0".into()
}

fn default_true() -> bool {
    true
}

fn default_model_strategy() -> String {
    "adaptive".into()
}

fn default_preferred_tier() -> String {
    "standard".into()
}

fn default_max_initial_tokens() -> usize {
    16_000
}

fn default_max_knowledge_tokens() -> usize {
    2_500
}

fn default_max_source_tokens() -> usize {
    8_000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentDefinitionStatus {
    Active,
    Archived,
}

impl AgentDefinitionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => Self::Active,
            "archived" => Self::Archived,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentDefinition {
    pub id: AgentId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub active_revision: u64,
    #[serde(default = "active_agent_status")]
    pub status: AgentDefinitionStatus,
    pub created_at: i64,
    pub updated_at: i64,
}

fn active_agent_status() -> AgentDefinitionStatus {
    AgentDefinitionStatus::Active
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentIdentity {
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
}

impl Default for AgentIdentity {
    fn default() -> Self {
        Self {
            name: String::new(),
            version: default_version(),
            description: String::new(),
            role: None,
            avatar: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelPolicy {
    #[serde(default = "default_model_strategy")]
    pub strategy: String,
    #[serde(default = "default_preferred_tier")]
    pub preferred_tier: String,
    #[serde(default = "default_true")]
    pub allow_fallback: bool,
    /// Model binding used when the caller leaves the model unspecified.
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

impl Default for ModelPolicy {
    fn default() -> Self {
        Self {
            strategy: default_model_strategy(),
            preferred_tier: default_preferred_tier(),
            allow_fallback: true,
            provider: None,
            model: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CapabilityBinding {
    pub capability: String,
    #[serde(default)]
    pub declared_level: Option<f32>,
    #[serde(default)]
    pub measured_level: Option<f32>,
    #[serde(default = "default_confidence")]
    pub confidence: f32,
    #[serde(default)]
    pub evaluation_count: u32,
    #[serde(default)]
    pub evidence: Vec<String>,
}

fn default_confidence() -> f32 {
    0.5
}

impl CapabilityBinding {
    pub fn level(&self) -> f32 {
        self.measured_level
            .or(self.declared_level)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SkillBinding {
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default)]
    pub optional: Vec<String>,
}

impl SkillBinding {
    pub fn all(&self) -> Vec<String> {
        let mut out = self.required.clone();
        for skill in &self.optional {
            if !out.contains(skill) {
                out.push(skill.clone());
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.required.is_empty() && self.optional.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ToolRequirement {
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default)]
    pub optional: Vec<String>,
}

impl ToolRequirement {
    pub fn all(&self) -> Vec<String> {
        let mut out = self.required.clone();
        for tool in &self.optional {
            if !out.contains(tool) {
                out.push(tool.clone());
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.required.is_empty() && self.optional.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct KnowledgeRequirement {
    #[serde(default)]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AgentBehavior {
    #[serde(default)]
    pub max_tool_calls: Option<u32>,
    #[serde(default)]
    pub temperature: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CollaborationPolicy {
    #[serde(default = "default_true")]
    pub can_delegate: bool,
    #[serde(default = "default_true")]
    pub can_request_help: bool,
    #[serde(default = "default_true")]
    pub can_review: bool,
    #[serde(default = "default_true")]
    pub can_propose_contracts: bool,
}

impl Default for CollaborationPolicy {
    fn default() -> Self {
        Self {
            can_delegate: true,
            can_request_help: true,
            can_review: true,
            can_propose_contracts: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContextPolicy {
    #[serde(default = "default_max_initial_tokens")]
    pub max_initial_tokens: usize,
    #[serde(default = "default_max_knowledge_tokens")]
    pub max_knowledge_tokens: usize,
    #[serde(default = "default_max_source_tokens")]
    pub max_source_tokens: usize,
}

impl Default for ContextPolicy {
    fn default() -> Self {
        Self {
            max_initial_tokens: default_max_initial_tokens(),
            max_knowledge_tokens: default_max_knowledge_tokens(),
            max_source_tokens: default_max_source_tokens(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvolutionPolicy {
    #[serde(default)]
    pub collect_observations: bool,
    #[serde(default)]
    pub allow_candidate_generation: bool,
    #[serde(default)]
    pub automatic_promotion: bool,
}

impl Default for EvolutionPolicy {
    fn default() -> Self {
        Self {
            collect_observations: false,
            allow_candidate_generation: false,
            automatic_promotion: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoleWriteMode {
    ReadOnly,
    TaskScope,
    Workspace,
    Land,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoleOutputKind {
    Patch,
    Report,
    Spec,
    Triage,
    Review,
}

impl RoleOutputKind {
    pub fn is_report(self) -> bool {
        !matches!(self, Self::Patch)
    }
}

/// A frozen, immutable snapshot of an Agent at a revision. `instructions`
/// holds the resolved instruction text; revisions are never mutated in place.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentRevision {
    pub agent_id: AgentId,
    pub revision: u64,
    pub identity: AgentIdentity,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub instructions_source: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<CapabilityBinding>,
    #[serde(default)]
    pub model_policy: ModelPolicy,
    #[serde(default)]
    pub skills: SkillBinding,
    #[serde(default)]
    pub tools: ToolRequirement,
    #[serde(default)]
    pub knowledge: KnowledgeRequirement,
    #[serde(default)]
    pub behavior: AgentBehavior,
    #[serde(default)]
    pub collaboration: CollaborationPolicy,
    #[serde(default)]
    pub context_policy: ContextPolicy,
    #[serde(default)]
    pub evolution: EvolutionPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_write: Option<RoleWriteMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_kind: Option<RoleOutputKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    pub content_hash: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub parent_revision: Option<u64>,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityCategory {
    Engineering,
    Framework,
    Language,
    Platform,
    Domain,
    Design,
    Analysis,
    Verification,
    Coordination,
    Tool,
}

impl CapabilityCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Engineering => "engineering",
            Self::Framework => "framework",
            Self::Language => "language",
            Self::Platform => "platform",
            Self::Domain => "domain",
            Self::Design => "design",
            Self::Analysis => "analysis",
            Self::Verification => "verification",
            Self::Coordination => "coordination",
            Self::Tool => "tool",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "engineering" => Self::Engineering,
            "framework" => Self::Framework,
            "language" => Self::Language,
            "platform" => Self::Platform,
            "domain" => Self::Domain,
            "design" => Self::Design,
            "analysis" => Self::Analysis,
            "verification" => Self::Verification,
            "coordination" => Self::Coordination,
            "tool" => Self::Tool,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Capability {
    pub id: CapabilityId,
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub category: CapabilityCategory,
    #[serde(default)]
    pub parents: Vec<CapabilityId>,
    #[serde(default)]
    pub prerequisites: Vec<CapabilityId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CapabilityRequirement {
    pub capability: String,
    #[serde(default = "default_level")]
    pub minimum_level: f32,
    #[serde(default = "default_importance")]
    pub importance: f32,
    #[serde(default = "default_true")]
    pub mandatory: bool,
    #[serde(default)]
    pub estimated_work_ms: u64,
}

fn default_level() -> f32 {
    0.5
}

fn default_importance() -> f32 {
    1.0
}

/// Display an agent revision without deserializing the full manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentRevisionSummary {
    pub agent_id: AgentId,
    pub revision: u64,
    pub name: String,
    pub version: String,
    pub description: String,
    pub content_hash: String,
    pub source: String,
    pub parent_revision: Option<u64>,
    pub capabilities: Vec<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub model_policy: ModelPolicy,
    pub created_at: i64,
}

impl From<&AgentRevision> for AgentRevisionSummary {
    fn from(rev: &AgentRevision) -> Self {
        Self {
            agent_id: rev.agent_id.clone(),
            revision: rev.revision,
            name: rev.identity.name.clone(),
            version: rev.identity.version.clone(),
            description: rev.identity.description.clone(),
            content_hash: rev.content_hash.clone(),
            source: rev.source.clone(),
            parent_revision: rev.parent_revision,
            capabilities: rev.capabilities.iter().map(|c| c.capability.clone()).collect(),
            skills: rev.skills.all(),
            tools: rev.tools.all(),
            model_policy: rev.model_policy.clone(),
            created_at: rev.created_at,
        }
    }
}

/// Manifest metadata stored alongside a revision row. This is the raw
/// serialized revision payload; callers should use `AgentRevision`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRevisionRecord {
    pub agent_id: AgentId,
    pub revision: u64,
    pub manifest_json: String,
    pub content_hash: String,
    pub parent_revision: Option<u64>,
    pub source: String,
    #[serde(default)]
    pub metadata: Value,
    pub created_at: i64,
}
