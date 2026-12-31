//! Code graph results shared by local providers and the desktop bridge.
use crate::project::ProjectCommand;
use serde::{Deserialize, Serialize};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: u32,
    pub end_line: u32,
    pub signature: String,
    // Line-independent identity (`path::kind::name`); survives insertions at the
    // top of a file. File renames still change it (rename mapping deferred).
    #[serde(default)]
    pub stable_key: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphFreshness {
    Current,
    Updating,
    PartiallyStale,
    Stale,
    Unknown,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QueryMetadata {
    #[serde(default)]
    pub source_snapshot: Option<String>,
    #[serde(default)]
    pub graph_revision: u64,
    #[serde(default)]
    pub providers: Vec<String>,
    pub freshness: GraphFreshness,
    #[serde(default)]
    pub incomplete_reasons: Vec<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct GraphSearchRequest {
    #[serde(default)]
    pub workspace: String,
    pub project_id: Option<String>,
    #[serde(default)]
    pub query: String,
    pub limit: Option<usize>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct GraphSearchResponse {
    pub metadata: QueryMetadata,
    pub symbols: Vec<SymbolInfo>,
    pub truncated: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeMapNodeKind {
    Module,
    Group,
    File,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeMapEdgeKind {
    Import,
    Bridge,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeMapExternalRef {
    pub node_id: String,
    pub label: String,
    // `"out"` means this node depends on the external node; `"in"` means it is depended on.
    pub direction: String,
    pub count: u32,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct CodeMapNode {
    // Stable node identity: module/directory relative path, `"."` for root, or file path.
    pub id: String,
    pub kind: CodeMapNodeKind,
    pub label: String,
    pub path: String,
    pub summary: Option<String>,
    // `"manifest"` | `"readme"` | null when absent.
    pub summary_source: Option<String>,
    // Topological layer from left (0, caller side) to right (depended-on side).
    pub layer: u32,
    pub file_count: u32,
    pub test_file_count: u32,
    // True when the node participates in a dependency cycle or self-loop.
    pub cyclic: bool,
    pub top_files: Vec<String>,
    pub external_deps: Vec<CodeMapExternalRef>,
    pub commands: Vec<ProjectCommand>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeMapEdge {
    // Dependent node id.
    pub from: String,
    // Depended-on node id (arrow points to `to`; `layer(from) < layer(to)`).
    pub to: String,
    pub kind: CodeMapEdgeKind,
    pub weight: u32,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct CodeMapResponse {
    pub metadata: QueryMetadata,
    pub scope: String,
    pub nodes: Vec<CodeMapNode>,
    // Only inter-layer edges with `layer(from) < layer(to)`; intra-cycle edges are summarized by `cyclic`.
    pub edges: Vec<CodeMapEdge>,
    // Internal (relative or workspace-package) imports that could not be mapped to a workspace file.
    pub unresolved_imports: u64,
    pub truncated: bool,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct CodeMapRequest {
    #[serde(default)]
    pub workspace: String,
    pub project_id: Option<String>,
    pub scope: Option<String>,
    pub revision: Option<u64>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct CodeMapSummaryRequest {
    #[serde(default)]
    pub workspace: String,
    pub project_id: Option<String>,
    pub scope: Option<String>,
    pub revision: Option<u64>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeMapSummaryItem {
    pub module_id: String,
    pub summary: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct CodeMapSummaryResponse {
    pub graph_revision: u64,
    pub summaries: Vec<CodeMapSummaryItem>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct FileSymbolsRequest {
    #[serde(default)]
    pub workspace: String,
    pub project_id: Option<String>,
    #[serde(default)]
    pub path: String,
    pub revision: Option<u64>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct FileSymbolsResponse {
    pub metadata: QueryMetadata,
    pub path: String,
    pub symbols: Vec<SymbolInfo>,
}
