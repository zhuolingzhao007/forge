use crate::ids::ArtifactId;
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
