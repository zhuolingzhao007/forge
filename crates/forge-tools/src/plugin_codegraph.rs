//! Builtin `codegraph` plugin provider: routes the three graph tools to the
//! gateway's code graph operations.

use async_trait::async_trait;
use serde_json::Value;

use crate::plugin_tools::ToolPlugin;
use crate::{ToolExecuteResult, ToolFailure, ToolGateway};

const CODEGRAPH_TOOLS: &[&str] = &[
    "codegraph_context",
    "codegraph_impact",
    "engineering_context",
];

pub(crate) struct CodeGraphPlugin;

#[async_trait]
impl ToolPlugin for CodeGraphPlugin {
    fn plugin_id(&self) -> &str {
        "codegraph"
    }

    fn tools(&self) -> Vec<&'static str> {
        CODEGRAPH_TOOLS.to_vec()
    }

    async fn execute(
        &self,
        gateway: &ToolGateway,
        name: &str,
        args: Value,
        _session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        match name {
            "codegraph_context" => gateway.codegraph_context(args),
            "codegraph_impact" => gateway.codegraph_impact(args),
            "engineering_context" => gateway.engineering_context(args),
            other => Err(ToolFailure::new(
                "UNKNOWN_TOOL",
                format!("unknown tool: {other}"),
            )),
        }
    }
}
