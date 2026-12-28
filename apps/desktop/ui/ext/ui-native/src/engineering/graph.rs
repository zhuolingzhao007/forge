use super::str_param;
use crate::forge_for;
use forge_codegraph::{EngineeringContextResult, GraphContextRequest, SymbolInfo};
use forge_codegraph::{EngineeringGraphService, EngineeringQuery, EngineeringQueryResult};
use forge_protocol::desktop::decode;
use forge_protocol::graph::{GraphSearchRequest, GraphSearchResponse};
use serde_json::{Value, json};
use std::path::Path;

fn depth_param(params: &Value) -> usize {
    params
        .get("depth")
        .and_then(Value::as_u64)
        .unwrap_or(2)
        .clamp(1, 4) as usize
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    if !matches!(route, "/graph/search" | "/graph/context" | "/graph/impact") {
        return Err(format!("unknown engineering route: {route}"));
    }
    let forge = forge_for(data_dir)?;
    let root = super::resolve_workspace(&forge, params)?;
    let project = forge
        .storage
        .find_project_by_root(&root.to_string_lossy())
        .map_err(|e| e.to_string())?;
    let service = match project {
        Some(p) => {
            EngineeringGraphService::new(forge.workspace_graph(&p).map_err(|e| e.to_string())?)
        }
        None => EngineeringGraphService::local(),
    };
    let root = root.as_path();
    let graph = service.provider();
    let selection = params
        .get("selection")
        .map(decode::<SymbolInfo>)
        .transpose()?;
    let check_revision = || {
        if params
            .get("revision")
            .and_then(Value::as_u64)
            .is_some_and(|rev| rev != graph.metadata().graph_revision)
        {
            return Err("代码图已变化，请重新搜索并选择定义".to_string());
        }
        Ok(())
    };
    check_revision()?;
    match route {
        "/graph/context" => {
            let mut symbols: Vec<String> = Vec::new();
            if let Some(list) = params.get("symbols").and_then(|v| v.as_array()) {
                for item in list {
                    if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        if !symbols.iter().any(|x| x == s) {
                            symbols.push(s.to_string());
                        }
                    }
                }
            } else if let Some(raw) = str_param(params, "symbols") {
                for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !symbols.iter().any(|x| x == part) {
                        symbols.push(part.to_string());
                    }
                }
            }
            if symbols.is_empty() {
                return Err("missing symbols".into());
            }
            let max_tokens = params
                .get("max_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(6000)
                .clamp(500, 40000) as usize;
            let context = if let Some(location) = selection {
                if symbols != [location.name.as_str()] {
                    return Err("符号与选择不匹配".into());
                }
                let request = GraphContextRequest {
                    symbol: location.name.clone(),
                    depth: depth_param(params),
                    include: vec![],
                    max_tokens: Some(max_tokens),
                };
                let result = graph
                    .context_at(root, &request, &location)
                    .map_err(|e| e.to_string())?;
                EngineeringContextResult {
                    metadata: graph.metadata(),
                    truncated: result.truncated,
                    results: vec![result],
                    symbols_not_found: vec![],
                }
            } else {
                service
                    .context(root, &symbols, depth_param(params), Some(max_tokens))
                    .map_err(|e| e.to_string())?
            };
            check_revision()?;
            Ok(json!({"context": context}).to_string())
        }
        "/graph/search" => {
            let request: GraphSearchRequest = decode(params)?;
            let query = request.query.trim().to_string();
            let limit = request.limit.unwrap_or(80).clamp(1, 100);
            match service
                .query(
                    root,
                    &EngineeringQuery::FindSymbol {
                        query,
                        limit: Some(limit),
                    },
                )
                .map_err(|e| e.to_string())?
            {
                EngineeringQueryResult::Symbols {
                    metadata,
                    symbols,
                    truncated,
                } => serde_json::to_string(&GraphSearchResponse {
                    metadata,
                    symbols,
                    truncated,
                })
                .map_err(|e| e.to_string()),
                _ => Err("unexpected graph search result".into()),
            }
        }
        "/graph/impact" => {
            let symbol = str_param(params, "symbol")
                .ok_or("missing symbol")?
                .to_string();
            let report = if let Some(location) = selection {
                if symbol != location.name {
                    return Err("符号与选择不匹配".into());
                }
                graph.impact_at(root, &location, depth_param(params))
            } else {
                graph.impact(root, &symbol, depth_param(params))
            }
            .map_err(|e| e.to_string())?;
            check_revision()?;
            Ok(json!({"report": report}).to_string())
        }
        _ => unreachable!(),
    }
}
