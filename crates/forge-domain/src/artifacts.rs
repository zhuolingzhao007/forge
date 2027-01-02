use crate::fabric::{CasObjectRecord, CasReferenceRecord, ContentId, ProjectSnapshot};
use crate::ids::ArtifactId;
use crate::ForgeError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    Source,
    Image,
    Document,
    Log,
    Patch,
    Screenshot,
    TestResult,
    Specification,
    Plan,
    Contract,
    ContextManifest,
    Knowledge,
    BenchmarkResult,
    Other,
}

impl ArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Image => "image",
            Self::Document => "document",
            Self::Log => "log",
            Self::Patch => "patch",
            Self::Screenshot => "screenshot",
            Self::TestResult => "test_result",
            Self::Specification => "specification",
            Self::Plan => "plan",
            Self::Contract => "contract",
            Self::ContextManifest => "context_manifest",
            Self::Knowledge => "knowledge",
            Self::BenchmarkResult => "benchmark_result",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "source" => Self::Source,
            "image" => Self::Image,
            "document" => Self::Document,
            "log" => Self::Log,
            "patch" => Self::Patch,
            "screenshot" => Self::Screenshot,
            "test_result" => Self::TestResult,
            "specification" => Self::Specification,
            "plan" => Self::Plan,
            "contract" => Self::Contract,
            "context_manifest" => Self::ContextManifest,
            "knowledge" => Self::Knowledge,
            "benchmark_result" => Self::BenchmarkResult,
            "other" => Self::Other,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Artifact {
    pub id: ArtifactId,
    /// BLAKE3 hex digest of the immutable object bytes.
    pub content_id: String,
    pub kind: ArtifactKind,
    pub media_type: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub metadata: Value,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArtifactReference {
    pub artifact_id: ArtifactId,
    pub owner_kind: String,
    pub owner_id: String,
    pub created_at: i64,
}

/// Persistence boundary for content-addressed objects, artifact metadata and
/// snapshots. Filesystem layout remains in `forge-artifacts`; transaction and
/// SQLite concerns remain behind this port.
pub trait ArtifactRepository: Send + Sync {
    fn insert_artifact(&self, artifact: &Artifact) -> Result<(), ForgeError>;
    fn get_artifact(&self, id: &str) -> Result<Option<Artifact>, ForgeError>;
    fn find_artifact_by_content(
        &self,
        content_id: &str,
        kind: ArtifactKind,
    ) -> Result<Option<Artifact>, ForgeError>;
    fn list_artifacts(&self, limit: usize) -> Result<Vec<Artifact>, ForgeError>;
    fn retain_artifact(
        &self,
        artifact_id: &str,
        owner_kind: &str,
        owner_id: &str,
        created_at: i64,
    ) -> Result<(), ForgeError>;
    fn release_artifact(
        &self,
        artifact_id: &str,
        owner_kind: &str,
        owner_id: &str,
    ) -> Result<bool, ForgeError>;
    fn artifact_reference_count(&self, artifact_id: &str) -> Result<u64, ForgeError>;

    fn ensure_cas_object(
        &self,
        content_id: &ContentId,
        object_kind: &str,
        size_bytes: u64,
        storage_kind: &str,
    ) -> Result<bool, ForgeError>;
    fn get_cas_object(
        &self,
        content_id: &ContentId,
    ) -> Result<Option<CasObjectRecord>, ForgeError>;
    fn touch_cas_object(&self, content_id: &ContentId, at: i64) -> Result<bool, ForgeError>;
    fn list_cas_objects(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CasObjectRecord>, ForgeError>;
    fn delete_unreferenced_cas_object(
        &self,
        content_id: &ContentId,
    ) -> Result<bool, ForgeError>;
    fn insert_cas_reference(
        &self,
        owner_kind: &str,
        owner_id: &str,
        content_id: &ContentId,
    ) -> Result<(), ForgeError>;
    fn release_cas_reference(
        &self,
        owner_kind: &str,
        owner_id: &str,
        content_id: &ContentId,
    ) -> Result<bool, ForgeError>;
    fn list_cas_references_for_content(
        &self,
        content_id: &ContentId,
    ) -> Result<Vec<CasReferenceRecord>, ForgeError>;

    fn insert_project_snapshot(&self, snapshot: &ProjectSnapshot) -> Result<(), ForgeError>;
    fn get_project_snapshot(&self, id: &str) -> Result<Option<ProjectSnapshot>, ForgeError>;
    fn list_project_snapshots(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProjectSnapshot>, ForgeError>;
    fn latest_project_snapshot(
        &self,
        project_id: &str,
    ) -> Result<Option<ProjectSnapshot>, ForgeError>;
}
