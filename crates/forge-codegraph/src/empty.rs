//! Provider used when the Code Graph plugin is disabled.

use std::path::Path;

use forge_domain::ForgeError;

use crate::{
    CodeGraphProvider, GraphCapabilities, GraphContext, GraphContextRequest, GraphDescriptor,
    ImpactReport, SymbolInfo,
};

#[derive(Debug, Default, Clone, Copy)]
pub struct EmptyCodeGraphProvider;

impl EmptyCodeGraphProvider {
    pub fn new() -> Self {
        Self
    }
}

impl CodeGraphProvider for EmptyCodeGraphProvider {
    fn descriptor(&self) -> GraphDescriptor {
        GraphDescriptor {
            id: "disabled".into(),
            name: "Code Graph plugin disabled".into(),
            version: "1.0.0".into(),
        }
    }

    fn capabilities(&self) -> GraphCapabilities {
        GraphCapabilities {
            symbols: false,
            references: false,
            callers: false,
            tests: false,
            impact: false,
            incremental: false,
        }
    }

    fn search(
        &self,
        _root: &Path,
        _query: &str,
        _limit: usize,
    ) -> Result<Vec<SymbolInfo>, ForgeError> {
        Ok(Vec::new())
    }

    fn context(
        &self,
        _root: &Path,
        _request: &GraphContextRequest,
    ) -> Result<GraphContext, ForgeError> {
        Err(ForgeError::InvalidInput(
            "Code Graph plugin is disabled".into(),
        ))
    }

    fn impact(
        &self,
        _root: &Path,
        _symbol: &str,
        _depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        Err(ForgeError::InvalidInput(
            "Code Graph plugin is disabled".into(),
        ))
    }

    fn symbols_in_file(&self, _root: &Path, _path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        Ok(Vec::new())
    }
}
