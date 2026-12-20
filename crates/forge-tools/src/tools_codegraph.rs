use super::*;

impl ToolGateway {
    pub(crate) fn codegraph_context(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CodegraphContextArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("codegraph_context: {e}")))?;
        if args.symbol.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "codegraph_context: symbol is required"));
        }
        let request = forge_codegraph::GraphContextRequest {
            symbol: args.symbol.clone(),
            include: args.include.unwrap_or_default(),
            depth: args.depth.unwrap_or(2).clamp(1, 4),
            max_tokens: args.max_tokens,
        };
        let context = self
            .codegraph
            .context(&self.root, &request)
            .map_err(|e| graph_failure("codegraph_context", e))?;
        let text = serde_json::to_string_pretty(&context)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "provider": self.codegraph.descriptor().id,
                "symbol": context.symbol.name,
                "kind": context.symbol.kind,
                "path": context.symbol.path,
                "line": context.symbol.line,
                "consumers": context.consumers.len(),
                "dependencies": context.dependencies.len(),
                "tests": context.tests.len(),
                "truncated": context.truncated,
            }),
        ))
    }

    pub(crate) fn codegraph_impact(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: CodegraphImpactArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("codegraph_impact: {e}")))?;
        if args.symbol.trim().is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "codegraph_impact: symbol is required"));
        }
        let report = self
            .codegraph
            .impact(&self.root, &args.symbol, args.depth.unwrap_or(2))
            .map_err(|e| graph_failure("codegraph_impact", e))?;
        let text = serde_json::to_string_pretty(&report)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "provider": self.codegraph.descriptor().id,
                "symbol": report.symbol.name,
                "affectedFiles": report.affected_files.len(),
                "tests": report.tests.len(),
                "truncated": report.truncated,
            }),
        ))
    }

    pub(crate) fn engineering_context(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let args: EngineeringContextArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("engineering_context: {e}")))?;
        let service = forge_codegraph::EngineeringGraphService::new(self.codegraph.clone());
        let request = forge_codegraph::ExploreRequest {
            symbols: args.symbols,
            files: args.files,
            include: args.include,
            depth: args.depth.unwrap_or(2).clamp(1, 4),
            max_tokens: args.max_tokens,
        };
        let result = service
            .explore(&self.root, &request)
            .map_err(|e| graph_failure("engineering_context", e))?;
        let mut value = serde_json::to_value(&result)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        if let Some(objective) = args.objective.filter(|s| !s.trim().is_empty()) {
            if let Some(map) = value.as_object_mut() {
                map.insert("objective".into(), json!(objective));
            }
        }
        let text = serde_json::to_string_pretty(&value)
            .map_err(|e| ToolFailure::new("CODEGRAPH_ERROR", e.to_string()))?;
        Ok(ToolExecuteResult::text(
            text,
            json!({
                "provider": self.codegraph.descriptor().id,
                "contexts": result.results.len(),
                "symbolsNotFound": result.symbols_not_found.len(),
                "truncated": result.truncated,
                "freshness": result.metadata.freshness,
            }),
        ))
    }
}
