//! Code graph results shared by local providers and the desktop bridge.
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
