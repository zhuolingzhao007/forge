use std::path::Path;
use std::sync::Arc;

use forge_tools::{SandboxTier, ToolGateway, WritePolicy};

/// Builds a workspace-scoped ToolGateway for mission roles.
/// Workers get the write scope from their task card; planners are read-only.
pub(crate) fn scoped_gateway_with_storage(
    workspace: &Path,
    data_dir: &Path,
    policy: WritePolicy,
    write_scope: Option<Vec<String>>,
    sandbox: SandboxTier,
    write_guard: Option<Arc<dyn forge_tools::WriteGuard>>,
    storage: Option<Arc<forge_store::Storage>>,
) -> Result<Arc<ToolGateway>, String> {
    let mut gateway = ToolGateway::new(workspace, policy)
        .map_err(|e| e.to_string())?
        .with_sandbox_tier(sandbox)
        .with_mcp_dir(data_dir.to_path_buf());
    if let Some(scope) = write_scope {
        gateway = gateway.with_write_scope(scope);
    }
    if let Some(guard) = write_guard {
        gateway = gateway.with_write_guard(guard);
    }
    let limits_store = if let Some(store) = storage {
        gateway = gateway.with_storage(store.clone(), None);
        Some(store)
    } else {
        forge_store::Storage::open(data_dir).ok().map(Arc::new)
    };
    if let Some(store) = limits_store {
        let evo = forge_application::EvolutionService::new(store, data_dir);
        let (chars, timeout) = evo.tool_runtime_limits();
        gateway = gateway.with_runtime_tool_limits(chars, timeout);
    }
    Ok(Arc::new(gateway))
}

#[allow(dead_code)]
pub(crate) fn scoped_gateway(
    workspace: &Path,
    data_dir: &Path,
    policy: WritePolicy,
    write_scope: Option<Vec<String>>,
    sandbox: SandboxTier,
    write_guard: Option<Arc<dyn forge_tools::WriteGuard>>,
) -> Result<Arc<ToolGateway>, String> {
    let mut gateway = ToolGateway::new(workspace, policy)
        .map_err(|e| e.to_string())?
        .with_sandbox_tier(sandbox)
        .with_mcp_dir(data_dir.to_path_buf());
    if let Some(scope) = write_scope {
        gateway = gateway.with_write_scope(scope);
    }
    if let Some(guard) = write_guard {
        gateway = gateway.with_write_guard(guard);
    }
    if let Ok(store) = forge_store::Storage::open(data_dir) {
        let evo = forge_application::EvolutionService::new(Arc::new(store), data_dir);
        let (chars, timeout) = evo.tool_runtime_limits();
        gateway = gateway.with_runtime_tool_limits(chars, timeout);
    }
    Ok(Arc::new(gateway))
}
