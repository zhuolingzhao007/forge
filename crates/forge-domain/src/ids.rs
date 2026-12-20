use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

macro_rules! id_type {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(pub String);

            impl $name {
                pub fn new() -> Self {
                    Self(Uuid::new_v4().to_string())
                }
                pub fn as_str(&self) -> &str {
                    &self.0
                }
            }

            impl Default for $name {
                fn default() -> Self {
                    Self::new()
                }
            }

            impl From<&str> for $name {
                fn from(value: &str) -> Self {
                    Self(value.to_string())
                }
            }

            impl From<String> for $name {
                fn from(value: String) -> Self {
                    Self(value)
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str(&self.0)
                }
            }
        )*
    };
}

id_type!(
    ProjectId,
    RunId,
    TaskId,
    AttemptId,
    SessionId,
    WorkspaceId,
    ArtifactId,
    EvidenceId,
    FindingId,
    ApprovalId,
    AcceptanceId,
    BaselineId,
    ExperienceId,
    VerificationPlanId,
    InvocationId,
    ToolCallId,
    CheckpointId,
    LeaseId,
    AgentId,
    AgentInstanceId,
    TeamId,
    TeamInstanceId,
    ConversationId,
    MessageId,
    AttachmentId,
    CapabilityId,
    ObservationId,
    ExperimentId,
    EvolutionProposalId,
    OpportunityId,
    PromotionId,
    ContractId,
    WorkflowId,
    NodeId,
    ChangeSetId,
    DiagnosticId,
    SnapshotId,
    LayerId,
    AssignmentId,
    LabCandidateId,
    RuntimeBundleId,
);
