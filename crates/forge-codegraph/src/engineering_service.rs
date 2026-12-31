//! High-level engineering graph queries built on a `CodeGraphProvider`.

use std::path::Path;
use std::sync::Arc;

use forge_domain::ForgeError;

use super::{
    CodeGraphProvider, EngineeringContextResult, EngineeringQuery, EngineeringQueryResult,
    ExploreRequest, GraphContextRequest, LocalCodeGraphProvider, QueryMetadata, SymbolInfo,
};

/// High-level engineering graph queries built on a `CodeGraphProvider`.
pub struct EngineeringGraphService {
    provider: Arc<dyn CodeGraphProvider>,
}

impl EngineeringGraphService {
    pub fn new(provider: Arc<dyn CodeGraphProvider>) -> Self {
        Self { provider }
    }

    pub fn local() -> Self {
        Self::new(Arc::new(LocalCodeGraphProvider::new()))
    }

    pub fn provider(&self) -> &Arc<dyn CodeGraphProvider> {
        &self.provider
    }

    pub fn metadata(&self) -> QueryMetadata {
        self.provider.metadata()
    }

    /// Assemble bounded context for multiple symbols in one call. Unknown
    /// symbols are reported in `symbols_not_found` instead of failing the whole
    /// request.
    pub fn context(
        &self,
        root: &Path,
        symbols: &[String],
        depth: usize,
        max_tokens: Option<usize>,
    ) -> Result<EngineeringContextResult, ForgeError> {
        let wanted: Vec<_> = symbols
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|name| (name.to_string(), None))
            .collect();
        self.contexts(root, wanted, depth, max_tokens)
    }

    fn contexts(
        &self,
        root: &Path,
        wanted: Vec<(String, Option<SymbolInfo>)>,
        depth: usize,
        max_tokens: Option<usize>,
    ) -> Result<EngineeringContextResult, ForgeError> {
        if wanted.is_empty() {
            return Err(ForgeError::InvalidInput(
                "engineering.context requires at least one symbol or file".into(),
            ));
        }
        let per_symbol_budget = max_tokens.map(|tokens| (tokens / wanted.len().max(1)).max(200));
        let mut results = Vec::new();
        let mut symbols_not_found = Vec::new();
        let mut truncated = false;
        for (symbol, selection) in wanted {
            let request = GraphContextRequest {
                symbol,
                include: Vec::new(),
                depth: depth.clamp(1, 4),
                max_tokens: per_symbol_budget,
            };
            let result = match selection {
                Some(location) => self.provider.context_at(root, &request, &location),
                None => self.provider.context(root, &request),
            };
            match result {
                Ok(ctx) => {
                    truncated |= ctx.truncated;
                    results.push(ctx);
                }
                Err(err) if err.to_string().contains("symbol not found") => {
                    symbols_not_found.push(request.symbol);
                }
                Err(err) => return Err(err),
            }
        }
        Ok(EngineeringContextResult {
            metadata: self.metadata(),
            results,
            symbols_not_found,
            truncated,
        })
    }

    pub fn explore(
        &self,
        root: &Path,
        request: &ExploreRequest,
    ) -> Result<EngineeringContextResult, ForgeError> {
        let mut symbols = Vec::new();
        for symbol in &request.symbols {
            let symbol = symbol.trim();
            if !symbol.is_empty() && !symbols.iter().any(|(name, _)| name == symbol) {
                symbols.push((symbol.to_string(), None));
            }
        }
        for file in &request.files {
            let found = self.provider.symbols_in_file(root, file.trim())?;
            for symbol in found.into_iter().take(3) {
                if let Some((_, location)) = symbols
                    .iter_mut()
                    .find(|(name, location)| name == &symbol.name && location.is_none())
                {
                    *location = Some(symbol);
                } else if !symbols
                    .iter()
                    .any(|(_, location)| location.as_ref() == Some(&symbol))
                {
                    symbols.push((symbol.name.clone(), Some(symbol)));
                }
            }
        }
        self.contexts(
            root,
            symbols,
            request.depth_or_default(),
            request.max_tokens,
        )
    }

    pub fn query(
        &self,
        root: &Path,
        query: &EngineeringQuery,
    ) -> Result<EngineeringQueryResult, ForgeError> {
        match query {
            EngineeringQuery::FindSymbol { query, limit } => {
                let limit = limit.unwrap_or(20).clamp(1, 100);
                let symbols = self.provider.search(root, query, limit + 1)?;
                let truncated = symbols.len() > limit;
                let symbols = symbols.into_iter().take(limit).collect();
                Ok(EngineeringQueryResult::Symbols {
                    metadata: self.metadata(),
                    symbols,
                    truncated,
                })
            }
            EngineeringQuery::Definition { symbol } => {
                let ctx = self.provider.context(
                    root,
                    &GraphContextRequest {
                        symbol: symbol.clone(),
                        include: vec![],
                        depth: 1,
                        max_tokens: None,
                    },
                )?;
                let truncated = ctx.truncated;
                Ok(EngineeringQueryResult::Context {
                    metadata: self.metadata(),
                    contexts: vec![ctx],
                    missing: vec![],
                    truncated,
                })
            }
            EngineeringQuery::References { symbol } => {
                let ctx = self.provider.context(
                    root,
                    &GraphContextRequest {
                        symbol: symbol.clone(),
                        include: vec![],
                        depth: 1,
                        max_tokens: None,
                    },
                )?;
                let truncated = ctx.truncated;
                Ok(EngineeringQueryResult::References {
                    metadata: self.metadata(),
                    symbol: ctx.symbol,
                    consumers: ctx.consumers,
                    truncated,
                })
            }
            EngineeringQuery::RelatedTests { symbol } => {
                let ctx = self.provider.context(
                    root,
                    &GraphContextRequest {
                        symbol: symbol.clone(),
                        include: vec![],
                        depth: 1,
                        max_tokens: None,
                    },
                )?;
                let truncated = ctx.truncated;
                Ok(EngineeringQueryResult::Tests {
                    metadata: self.metadata(),
                    symbol: ctx.symbol,
                    tests: ctx.tests,
                    truncated,
                })
            }
            EngineeringQuery::Impact { symbol, depth } => {
                let report = self
                    .provider
                    .impact(root, symbol, depth.unwrap_or(2).clamp(1, 4))?;
                let truncated = report.truncated;
                Ok(EngineeringQueryResult::Impact {
                    metadata: self.metadata(),
                    report,
                    truncated,
                })
            }
            EngineeringQuery::Context {
                symbols,
                depth,
                max_tokens,
                ..
            } => {
                let result = self.context(root, symbols, depth.unwrap_or(2), *max_tokens)?;
                Ok(EngineeringQueryResult::Context {
                    metadata: result.metadata,
                    contexts: result.results,
                    missing: result.symbols_not_found,
                    truncated: result.truncated,
                })
            }
        }
    }
}
