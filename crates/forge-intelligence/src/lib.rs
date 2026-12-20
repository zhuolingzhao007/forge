//! Shared run intelligence: fact store, contract registry, probe/progress tracking,
//! verification diagnostics, structured handoffs, worker-session reuse, model routing,
//! output classification, variant scoring, build fingerprints and in-flight dedup.
pub mod analysis;
pub mod build;
pub mod contracts;
pub mod diagnostics;
pub mod facts;
pub mod handoff;
pub mod probes;

pub use analysis::{
    classify_output, evaluate_variants, ModelCandidate, ModelObservation, ModelRouter, ModelStats, ModelTier,
    OutputBreakdown, VariantObservation, VariantScore,
};
pub use build::{build_fingerprint, project_state_hash, BuildCoordinator, BuildFingerprint};
pub use contracts::{ContractChange, ContractRegistry, PlanContract, RegisteredContract};
pub use diagnostics::{aggregate_diagnostics, CheckDiagnosticInput, Diagnostic, VerificationFeedback};
pub use facts::{Fact, FactStore};
pub use handoff::{render_handoffs, AssignmentKind, ContextDelta, ReusePolicy, StructuredHandoff, WorkerAssignment, WorkerPool};
pub use probes::{ProbeDecision, ProbeManager, ProgressPolicy, ProgressTracker, ProgressVerdict};
