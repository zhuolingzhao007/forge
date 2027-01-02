//! Forge Fabric shared contracts: content identity, immutable trees and project
//! snapshots. These types are serialized with a stable representation so they can
//! be shared by storage, workspace, graph and evaluation modules.

use crate::ids::{ProjectId, SnapshotId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// 32-byte BLAKE3 content digest. Serialized as a lowercase hex string so it
/// matches the existing artifact store (`artifacts.content_id`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentId([u8; 32]);

impl ContentId {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    pub fn from_raw(raw: [u8; 32]) -> Self {
        Self(raw)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }

    pub fn parse_hex(value: &str) -> Option<Self> {
        if value.len() != 64 {
            return None;
        }
        let mut raw = [0u8; 32];
        let bytes = value.as_bytes();
        for i in 0..32 {
            let hi = (bytes[i * 2] as char).to_digit(16)?;
            let lo = (bytes[i * 2 + 1] as char).to_digit(16)?;
            raw[i] = (hi * 16 + lo) as u8;
        }
        Some(Self(raw))
    }
}

impl fmt::Debug for ContentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentId({})", self.to_hex())
    }
}

impl fmt::Display for ContentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for ContentId {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s.trim()).ok_or_else(|| format!("invalid BLAKE3 content id: {s}"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CasObjectRecord {
    pub content_id: ContentId,
    pub object_kind: String,
    pub size_bytes: u64,
    pub storage_kind: String,
    pub created_at: i64,
    pub last_accessed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CasReferenceRecord {
    pub owner_kind: String,
    pub owner_id: String,
    pub content_id: ContentId,
    pub created_at: i64,
}

impl Serialize for ContentId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for ContentId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse_hex(&value).ok_or_else(|| serde::de::Error::custom(format!("invalid content id: {value}")))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TreeEntry {
    File {
        content: ContentId,
        size: u64,
        mode: u32,
    },
    Directory {
        tree: ContentId,
    },
    Symlink {
        target: String,
    },
}

/// Stable directory manifest. Entry names are UTF-8; non-UTF-8 paths are skipped
/// during snapshot capture (reported in snapshot metadata) until a byte-path
/// representation is introduced.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TreeObject {
    pub entries: BTreeMap<String, TreeEntry>,
}

impl TreeObject {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn directory(&self, name: &str) -> Option<ContentId> {
        match self.entries.get(name) {
            Some(TreeEntry::Directory { tree }) => Some(*tree),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotSource {
    GitBaseline,
    Incremental,
    Full,
    ExistingManifest,
    NativeFilesystemSnapshot,
    VirtualWorkspace,
}

impl SnapshotSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GitBaseline => "git_baseline",
            Self::Incremental => "incremental",
            Self::Full => "full",
            Self::ExistingManifest => "existing_manifest",
            Self::NativeFilesystemSnapshot => "native_filesystem_snapshot",
            Self::VirtualWorkspace => "virtual_workspace",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "git_baseline" => Self::GitBaseline,
            "incremental" => Self::Incremental,
            "full" => Self::Full,
            "existing_manifest" => Self::ExistingManifest,
            "native_filesystem_snapshot" => Self::NativeFilesystemSnapshot,
            "virtual_workspace" => Self::VirtualWorkspace,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotCaptureMode {
    GitBaseline,
    Incremental,
    Full,
}

impl Default for SnapshotCaptureMode {
    fn default() -> Self {
        Self::GitBaseline
    }
}

impl SnapshotCaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GitBaseline => "git_baseline",
            Self::Incremental => "incremental",
            Self::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GitBaseline {
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub dirty_paths: Vec<String>,
    #[serde(default)]
    pub untracked_paths: Vec<String>,
}

/// Immutable project baseline captured from the effective working tree
/// (including uncommitted and untracked changes).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectSnapshot {
    pub id: SnapshotId,
    pub project_id: ProjectId,
    pub root_tree: ContentId,
    #[serde(default)]
    pub parent: Option<SnapshotId>,
    pub source: SnapshotSource,
    #[serde(default)]
    pub git: Option<GitBaseline>,
    #[serde(default)]
    pub metadata: serde_json::Value,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotChangeKind {
    Created,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotChange {
    pub path: String,
    pub kind: SnapshotChangeKind,
    #[serde(default)]
    pub before: Option<ContentId>,
    #[serde(default)]
    pub after: Option<ContentId>,
    #[serde(default)]
    pub before_size: Option<u64>,
    #[serde(default)]
    pub after_size: Option<u64>,
    #[serde(default)]
    pub before_mode: Option<u32>,
    #[serde(default)]
    pub after_mode: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotDiff {
    pub from: SnapshotId,
    pub to: SnapshotId,
    pub changes: Vec<SnapshotChange>,
    pub fingerprint: ContentId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeVersion {
    pub content: ContentId,
    pub mode: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MergeFile {
    pub path: String,
    pub before: Option<MergeVersion>,
    pub after: Option<MergeVersion>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorkspaceMerge {
    pub root: PathBuf,
    pub root_identity: Option<(u64, u64)>,
    pub files: Vec<MergeFile>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MissionMerge {
    pub mission_id: String,
    pub attempt_id: String,
    pub project_id: String,
    pub generation: i64,
    pub workspace: WorkspaceMerge,
}

impl MissionMerge {
    pub fn id(&self) -> Result<ContentId, crate::ForgeError> {
        let bytes = serde_json::to_vec(self)?;
        Ok(ContentId::from_bytes(&bytes))
    }
}

impl SnapshotDiff {
    pub fn new(from: SnapshotId, to: SnapshotId, changes: Vec<SnapshotChange>) -> Self {
        let canonical = serde_json::to_string(&changes).unwrap_or_default();
        let mut hasher = blake3::Hasher::new();
        hasher.update(from.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(to.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(canonical.as_bytes());
        let fingerprint = ContentId::from_raw(*hasher.finalize().as_bytes());
        Self { from, to, changes, fingerprint }
    }
}

// ----- Logical workspace layers (Phase B03) --------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlayEntry {
    File {
        content: ContentId,
        size: u64,
        mode: u32,
    },
    Deleted,
    Symlink {
        target: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerStatus {
    Active,
    Discarded,
}

impl LayerStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Discarded => "discarded",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => Self::Active,
            "discarded" => Self::Discarded,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceLayer {
    pub id: crate::ids::LayerId,
    pub project_id: ProjectId,
    pub base_snapshot: SnapshotId,
    #[serde(default)]
    pub root_tree: Option<ContentId>,
    #[serde(default)]
    pub overlay: BTreeMap<String, OverlayEntry>,
    #[serde(default)]
    pub owner: Option<String>,
    pub status: LayerStatus,
    pub revision: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Persistence boundary used by copy-on-write workspace layers.
pub trait WorkspaceRepository: Send + Sync {
    fn insert_workspace_layer(&self, layer: &WorkspaceLayer) -> Result<(), crate::ForgeError>;
    fn get_workspace_layer(
        &self,
        id: &str,
    ) -> Result<Option<WorkspaceLayer>, crate::ForgeError>;
    fn update_workspace_layer(
        &self,
        id: &str,
        expected_revision: u64,
        overlay: &BTreeMap<String, OverlayEntry>,
        root_tree: Option<ContentId>,
        status: LayerStatus,
        updated_at: i64,
    ) -> Result<bool, crate::ForgeError>;
    fn set_workspace_layer_root_tree(
        &self,
        id: &str,
        root_tree: &ContentId,
        updated_at: i64,
    ) -> Result<bool, crate::ForgeError>;
    fn insert_project_snapshot(&self, snapshot: &ProjectSnapshot)
        -> Result<(), crate::ForgeError>;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayerOperation {
    Create {
        path: String,
        content: Vec<u8>,
        #[serde(default)]
        mode: Option<u32>,
    },
    Modify {
        path: String,
        expected: ContentId,
        content: Vec<u8>,
        #[serde(default)]
        mode: Option<u32>,
    },
    Delete {
        path: String,
        expected: ContentId,
    },
    Rename {
        from: String,
        to: String,
        expected: ContentId,
    },
}
