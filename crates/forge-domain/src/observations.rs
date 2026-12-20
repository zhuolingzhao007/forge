//! Structured execution observations. Detectors are deterministic Rust code;
//! LLM retrospection is optional and not required to produce observations.

use crate::fabric::ContentId;
use crate::ids::{AgentInstanceId, AttemptId, ObservationId, RunId, TaskId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationKind {
    RepeatedDiagnostic,
    RepeatedFileRead,
    RepeatedCommand,
    RepeatedProbe,
    ExcessiveModelRequests,
    ExcessiveContext,
    ContextOverflow,
    SuccessfulCorrection,
    FailedCorrection,
    MissingKnowledge,
    MissingTool,
    MissingCapability,
    ContractMismatch,
    DuplicateImplementation,
    BuildContention,
    ResourceWait,
    UnnecessaryAgent,
    LongCriticalPath,
    UserCorrection,
    UserRejectedChange,
    Regression,
    SuccessfulStrategy,
}

impl ObservationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RepeatedDiagnostic => "repeated_diagnostic",
            Self::RepeatedFileRead => "repeated_file_read",
            Self::RepeatedCommand => "repeated_command",
            Self::RepeatedProbe => "repeated_probe",
            Self::ExcessiveModelRequests => "excessive_model_requests",
            Self::ExcessiveContext => "excessive_context",
            Self::ContextOverflow => "context_overflow",
            Self::SuccessfulCorrection => "successful_correction",
            Self::FailedCorrection => "failed_correction",
            Self::MissingKnowledge => "missing_knowledge",
            Self::MissingTool => "missing_tool",
            Self::MissingCapability => "missing_capability",
            Self::ContractMismatch => "contract_mismatch",
            Self::DuplicateImplementation => "duplicate_implementation",
            Self::BuildContention => "build_contention",
            Self::ResourceWait => "resource_wait",
            Self::UnnecessaryAgent => "unnecessary_agent",
            Self::LongCriticalPath => "long_critical_path",
            Self::UserCorrection => "user_correction",
            Self::UserRejectedChange => "user_rejected_change",
            Self::Regression => "regression",
            Self::SuccessfulStrategy => "successful_strategy",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "repeated_diagnostic" => Self::RepeatedDiagnostic,
            "repeated_file_read" => Self::RepeatedFileRead,
            "repeated_command" => Self::RepeatedCommand,
            "repeated_probe" => Self::RepeatedProbe,
            "excessive_model_requests" => Self::ExcessiveModelRequests,
            "excessive_context" => Self::ExcessiveContext,
            "context_overflow" => Self::ContextOverflow,
            "successful_correction" => Self::SuccessfulCorrection,
            "failed_correction" => Self::FailedCorrection,
            "missing_knowledge" => Self::MissingKnowledge,
            "missing_tool" => Self::MissingTool,
            "missing_capability" => Self::MissingCapability,
            "contract_mismatch" => Self::ContractMismatch,
            "duplicate_implementation" => Self::DuplicateImplementation,
            "build_contention" => Self::BuildContention,
            "resource_wait" => Self::ResourceWait,
            "unnecessary_agent" => Self::UnnecessaryAgent,
            "long_critical_path" => Self::LongCriticalPath,
            "user_correction" => Self::UserCorrection,
            "user_rejected_change" => Self::UserRejectedChange,
            "regression" => Self::Regression,
            "successful_strategy" => Self::SuccessfulStrategy,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationSeverity {
    Low,
    Medium,
    High,
}

impl ObservationSeverity {
    pub fn as_i64(self) -> i64 {
        match self {
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }

    pub fn parse_i64(value: i64) -> Option<Self> {
        Some(match value {
            1 => Self::Low,
            2 => Self::Medium,
            3 => Self::High,
            _ => return None,
        })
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    pub id: ObservationId,
    pub kind: ObservationKind,
    pub run_id: RunId,
    #[serde(default)]
    pub task_id: Option<TaskId>,
    #[serde(default)]
    pub attempt_id: Option<AttemptId>,
    #[serde(default)]
    pub agent_instance_id: Option<AgentInstanceId>,
    #[serde(default)]
    pub agent_genome: Option<String>,
    #[serde(default)]
    pub subject: Value,
    pub fingerprint: ContentId,
    #[serde(default)]
    pub context: Value,
    #[serde(default)]
    pub metrics: Value,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub severity: ObservationSeverity,
    pub created_at: i64,
}

/// Draft observation produced by a detector before it is assigned an id/time
/// and persisted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ObservationDraft {
    pub kind: ObservationKind,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub agent_instance_id: Option<String>,
    #[serde(default)]
    pub subject: Value,
    #[serde(default)]
    pub context: Value,
    #[serde(default)]
    pub metrics: Value,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub severity: ObservationSeverity,
    /// Stable normalization key (e.g. path or normalized command) used for
    /// fingerprinting and future cross-run opportunity aggregation.
    pub subject_key: String,
}
