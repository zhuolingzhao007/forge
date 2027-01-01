pub mod agents;
pub mod agent_admin;
pub mod agent_lanes;
pub mod app;
pub mod attachments;
pub mod collaboration;
pub mod conversations;
pub mod evolution;
mod execution;
pub mod execution_manifest;
pub mod lab;
pub mod lab_harness;
pub mod mission;
pub mod observations;
pub mod org_seed;
pub mod org_snapshot;
pub mod org_team;
pub mod org_view;
pub mod recovery;
pub mod storage_admin;
pub mod team_selection;
pub mod teams;
pub mod workspaces;
pub use agents::{resolve_agent_tools, tool_aliases, AgentRegistry, ToolResolution};
pub use agent_admin::{role_info_view, ModelInput, RoleInfo, SaveAgentInput};
pub use app::*;
pub use attachments::{base64_encode, AttachmentService};
pub use collaboration::{AskOptions, AskOutcome, TeamCollaborationService};
pub use conversations::ConversationService;
pub use evolution::{
    desktop_ui_active_marker, replay_promotion_decision, variant_spec_for_proposal,
    workflow_policy_from_config, EvolutionService, ExperimentVariantSpec, KnowledgeScopeOverride,
    WorkflowPolicy, REPROPOSE_COOLDOWN_MS,
};
pub use execution::{PreparedTurn, RunExecution};
pub use execution_manifest::{policy_fingerprint, ExecutionManifestService};
pub use lab::{bundle_pi_runtime_dir, BuildSpec, LabService};
pub use lab_harness::{
    CandidateForgeSubject, CommandSubject, InstalledForgeSubject, LabHarness, MockSubject,
    ReplaySubject, SubjectEvaluation, SubjectExecution, SubjectKind, SubjectRequest,
    SubjectRuntime,
};
pub use mission::*;
pub use observations::{
    default_detectors, mission_attempt_drafts, normalize_subject_key, observation_fingerprint,
    ContextWasteDetector, ExcessiveModelRequestsDetector, ExecutionAnalysisInput,
    MissionAttemptObservationInput, ObservationDetector, ObservationPolicy, ObservationService,
    RepeatedCommandDetector, RepeatedDiagnosticDetector, RepeatedFileReadDetector,
    ResourceContentionDetector,
};
pub use org_team::{member_slot_key, OrgSlotInput, SaveOrgTeamInput};
pub use recovery::*;
pub use storage_admin::*;
pub use team_selection::{select_team, AgentCandidate};
pub use teams::TeamService;
