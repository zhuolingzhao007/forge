//! Project overview/status used when the Code Graph plugin is disabled.

use std::path::Path;

use forge_codegraph::{workspace_files, GraphFreshness, GraphStatus, QueryMetadata};
use forge_domain::now_millis;

pub(super) fn disabled_graph_status(root: &Path) -> GraphStatus {
    let files = workspace_files(root).map(|list| list.len()).unwrap_or(0);
    GraphStatus {
        metadata: QueryMetadata {
            source_snapshot: None,
            graph_revision: 0,
            providers: vec!["disabled".into()],
            freshness: GraphFreshness::Unknown,
            incomplete_reasons: vec![],
        },
        files,
        symbols: 0,
        skipped: 0,
        updated_at: now_millis(),
        changed: 0,
    }
}
