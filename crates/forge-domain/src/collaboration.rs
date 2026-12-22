use crate::ids::{AgentInstanceId, TeamInstanceId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessagePayload {
    Question {
        question_id: String,
        #[serde(default)]
        subject: String,
        question: String,
        #[serde(default)]
        references: Vec<String>,
        #[serde(default)]
        depth: u32,
    },
    Answer {
        question_id: String,
        answer: String,
        #[serde(default)]
        evidence: Vec<String>,
    },
    RequestHelp {
        capability: String,
        reason: String,
    },
    DelegateTask {
        task_id: String,
        reason: String,
    },
    ContractPublished {
        contract_id: String,
        revision: u64,
    },
    ContractChanged {
        contract_id: String,
        previous: u64,
        current: u64,
    },
    DependencyReady {
        task_id: String,
    },
    ReviewRequest {
        change_set: String,
        #[serde(default)]
        requirements: Vec<String>,
    },
    FindingReported {
        finding_id: String,
    },
    HandoffReady {
        artifact_id: String,
    },
    UserInstruction {
        message_id: String,
    },
    Note {
        text: String,
        #[serde(default)]
        key: Option<String>,
    },
}

impl AgentMessagePayload {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Question { .. } => "question",
            Self::Answer { .. } => "answer",
            Self::RequestHelp { .. } => "request_help",
            Self::DelegateTask { .. } => "delegate_task",
            Self::ContractPublished { .. } => "contract_published",
            Self::ContractChanged { .. } => "contract_changed",
            Self::DependencyReady { .. } => "dependency_ready",
            Self::ReviewRequest { .. } => "review_request",
            Self::FindingReported { .. } => "finding_reported",
            Self::HandoffReady { .. } => "handoff_ready",
            Self::UserInstruction { .. } => "user_instruction",
            Self::Note { .. } => "note",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MailboxMessage {
    pub recipient_id: String,
    pub message_id: String,
    pub sequence: u64,
    pub sender_id: String,
    #[serde(default)]
    pub priority: i32,
    pub payload: AgentMessagePayload,
    pub delivery_status: String,
    pub created_at: i64,
    #[serde(default)]
    pub consumed_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlackboardEntryKind {
    Objective,
    Fact,
    Decision,
    Contract,
    Artifact,
    Question,
    Finding,
    TaskResult,
    Verification,
    Handoff,
}

impl BlackboardEntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Objective => "objective",
            Self::Fact => "fact",
            Self::Decision => "decision",
            Self::Contract => "contract",
            Self::Artifact => "artifact",
            Self::Question => "question",
            Self::Finding => "finding",
            Self::TaskResult => "task_result",
            Self::Verification => "verification",
            Self::Handoff => "handoff",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "objective" => Self::Objective,
            "fact" => Self::Fact,
            "decision" => Self::Decision,
            "contract" => Self::Contract,
            "artifact" => Self::Artifact,
            "question" => Self::Question,
            "finding" => Self::Finding,
            "task_result" | "taskresult" => Self::TaskResult,
            "verification" => Self::Verification,
            "handoff" => Self::Handoff,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BlackboardEntry {
    pub team_instance_id: TeamInstanceId,
    pub key: String,
    pub revision: u64,
    pub kind: BlackboardEntryKind,
    pub payload: Value,
    #[serde(default)]
    pub author: Option<String>,
    pub created_at: i64,
}

/// Structured handoff passed between agents when a member is replaced or work
/// is transferred. Field names follow the Forge 2.0 specification (section 13.3).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Handoff {
    pub source_instance: AgentInstanceId,
    pub objective: String,
    #[serde(default)]
    pub completed_items: Vec<String>,
    #[serde(default)]
    pub remaining_items: Vec<String>,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub contracts: Vec<String>,
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub diagnostics: Vec<String>,
    #[serde(default)]
    pub unresolved_questions: Vec<String>,
    #[serde(default)]
    pub workspace_snapshot: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredHandoff {
    pub id: String,
    pub team_instance_id: TeamInstanceId,
    pub handoff: Handoff,
}
