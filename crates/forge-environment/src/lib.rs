//! Deterministic execution environment: project config, process supervision,
//! host/workspace resource coordination, read-only reference sources and preflight.
pub mod config;
pub mod preflight;
pub mod references;
pub mod resources;
pub mod sandbox;
pub mod supervisor;

pub use config::{
    load as load_config, program_base, shared_cache_violation, validate_command, CommandConfig, CommandConstraint,
    CommandRule, ExecutionConfig, ModelConfig, ProgressConfig, ProjectConfig, ReferenceConfig, CONFIG_PATH,
};
pub use preflight::{preflight, program_available, PreflightReport};
pub use references::{link_references, ReferenceRegistry, ReferenceStatus};
pub use resources::{ResourceCoordinator, ResourceKey, ResourceLease};
pub use sandbox::{
    default_system_read_roots, sandbox_available, sandbox_preflight, sandbox_profile, wrap_command,
    SandboxError, SandboxSpec,
};
pub use supervisor::{ProcessError, ProcessOutput, ProcessRecord, ProcessSpec, ProcessSupervisor, ReconcileReport};
