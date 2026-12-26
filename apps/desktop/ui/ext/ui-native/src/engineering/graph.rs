use super::{limit_param, resolve_workspace, str_param};
use crate::forge_for;
use forge_codegraph::{EngineeringGraphService, EngineeringQuery, EngineeringQueryResult};
use serde_json::{json, Value};
use std::path::Path;

fn depth_param(params: &Value) -> usize {
    params
        .get("depth")
        .and_then(Value::as_u64)
        .unwrap_or(2)
        .clamp(1, 4) as usize
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    match route {
        "/graph/context" => {
            let root = resolve_workspace(&forge, params)?;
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
            let context = EngineeringGraphService::local()
                .context(&root, &symbols, depth_param(params), Some(max_tokens))
                .map_err(|e| e.to_string())?;
            Ok(json!({"context": context}).to_string())
        }
        "/graph/search" => {
            let root = resolve_workspace(&forge, params)?;
            let query = str_param(params, "query").unwrap_or_default().to_string();
            let limit = limit_param(params, 80, 100);
            match EngineeringGraphService::local()
                .query(
                    &root,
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
                } => Ok(
                    json!({"metadata": metadata, "symbols": symbols, "truncated": truncated})
                        .to_string(),
                ),
                _ => Err("unexpected graph search result".into()),
            }
        }
        "/graph/impact" => {
            let root = resolve_workspace(&forge, params)?;
            let symbol = str_param(params, "symbol")
                .ok_or("missing symbol")?
                .to_string();
            match EngineeringGraphService::local()
                .query(
                    &root,
                    &EngineeringQuery::Impact {
                        symbol,
                        depth: Some(depth_param(params)),
                    },
                )
                .map_err(|e| e.to_string())?
            {
                EngineeringQueryResult::Impact { report, .. } => {
                    Ok(json!({"report": report}).to_string())
                }
                _ => Err("unexpected graph impact result".into()),
            }
        }
        other => Err(format!("unknown engineering route: {other}")),
    }
}
