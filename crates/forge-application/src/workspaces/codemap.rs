//! Code Map entry module: pure builder re-exports plus `Forge` orchestration over workspace providers.

mod aggregate;
mod graph_algo;
mod grouping;
mod hints;
mod prompt;
mod prompt_limits;

use std::path::Path;

use forge_domain::{ForgeError, Project};
use forge_protocol::graph::CodeMapResponse;

use crate::Forge;

pub use aggregate::{build_code_map, CodeMapBuildInput};
pub use prompt::{build_summary_prompt, parse_summary_items};

pub const OTHER_NODE_ID: &str = "__other__";

impl Forge {
    /// Build the Code Map snapshot from the workspace's active graph provider and project discovery.
    pub fn code_map_for(
        &self,
        project: Option<&Project>,
        root: &Path,
        graph: &dyn forge_codegraph::CodeGraphProvider,
        scope: Option<&str>,
    ) -> Result<CodeMapResponse, ForgeError> {
        let metadata = graph.metadata();
        let files = graph.workspace_files(root)?;
        let imports = graph.file_imports(root)?;
        let bridge_links = forge_codegraph::imports::collect_bridge_links(root, &files);

        let mut modules = Vec::new();
        let mut commands = Vec::new();
        if let Some(p) = project {
            if Path::new(&p.root) == root {
                if let Ok(overview) = self.project_status(p.id.as_str()) {
                    modules = overview.modules;
                    commands = overview.commands;
                }
            }
        }
        let (summaries, package_names) = hints::collect_node_hints(root, &files, &modules);

        Ok(build_code_map(&CodeMapBuildInput {
            metadata,
            files,
            imports,
            bridge_links,
            modules,
            commands,
            summaries,
            package_names,
            scope: scope.unwrap_or("").to_string(),
            max_nodes: 0,
        }))
    }
}

#[cfg(test)]
#[path = "codemap_tests.rs"]
mod codemap_tests;
