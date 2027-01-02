//! L5 self-bootstrap ("Forge updates Forge") proposal payload, validation and service bridge.
//!
//! Safety invariants enforced here:
//! - Patch paths are restricted to source subdirectories; `migrations/`, `.git/`, credentials
//!   and Cargo manifests/lockfiles can never be touched.
//! - Patches are ONLY written into a forked `VirtualWorkspace` layer and materialized into
//!   a Lab slot under `<data_dir>`. The user's live repository is never written to.
//! - Builds run through `LabService::build_candidate` (macOS Seatbelt sandbox, no network,
//!   offline cargo). Bundles require `built` + `sandboxed` + matching BLAKE3 hashes.

use super::*;
#[allow(unused_imports)]
use crate::lab::{BuildSpec, LabService};
#[allow(unused_imports)]
use crate::lab_harness::{CommandSubject, SubjectExecution, SubjectKind, SubjectRequest, SubjectRuntime};
#[allow(unused_imports)]
use forge_artifacts::{CaptureOptions, ObjectStore};
#[allow(unused_imports)]
use forge_domain::LabCandidate;
#[allow(unused_imports)]
use forge_evaluation::{load_independent_fixture, IndependentFixture};
#[allow(unused_imports)]
use serde::{Deserialize, Serialize};
#[allow(unused_imports)]
use similar::TextDiff;
#[allow(unused_imports)]
use std::collections::BTreeMap;
#[allow(unused_imports)]
use std::path::{Path, PathBuf};

mod service;
mod spec;
mod subjects;

pub use spec::{
    CodePatchFile, CodePatchSpec, FileDiffSummary, find_forge_repo_root, is_security_sensitive_path,
    parse_code_patch, sandbox_code_build_spec, validate_code_patch_spec, validate_patch_path,
    CODE_PATCH_KIND, CODE_PATCH_TARGET_ID,
};
#[allow(unused_imports)]
pub(crate) use spec::*;
pub use subjects::{DesktopAgentReplaySubject, DesktopContractSubject};
#[allow(unused_imports)]
use subjects::*;

#[cfg(test)]
mod tests;
