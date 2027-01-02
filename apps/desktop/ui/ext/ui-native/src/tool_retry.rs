//! Explicit retry of a failed historical tool call, re-executing its stored arguments
//! through the same Rust ToolGateway policy and updating the persisted call in place.

use crate::approvals;
use crate::handlers::tool_call_json;
use crate::host_runtime::forge_for;
use crate::ui_settings::{load_thread_policy, load_ui_settings};
use forge_application::Forge;
use forge_store::NewEvent;
use forge_tools::{ToolGateway, WritePolicy};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(crate) async fn retry_tool_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    retry_tool_with_forge(forge, data_dir, params).await
}

pub(crate) async fn retry_tool_with_forge(
    forge: Arc<Forge>,
    data_dir: &Path,
    params: &Value,
) -> Result<String, String> {
    let run_id = params
        .get("runId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing runId")?;
    let call_id = params
        .get("callId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing callId")?;
    let call = forge
        .storage
        .list_tool_calls(run_id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|call| call.id == call_id)
        .ok_or("工具调用不存在或已被清理")?;
    if call.success {
        return Err("该工具调用已成功，无需重试".into());
    }
    let run = forge
        .storage
        .get_run(run_id)
        .map_err(|e| e.to_string())?
        .ok_or("运行记录不存在")?;
    let project = forge
        .projects
        .project_for_workspace(run.project_id.as_str())
        .map_err(|e| e.to_string())?;
    let root = PathBuf::from(&project.root);
    let args: Value = serde_json::from_str(&call.arguments_json).map_err(|e| format!("无法解析原工具参数: {e}"))?;
    if args.is_null() {
        return Err("原工具参数为空，无法重试".into());
    }

    let thread_id = forge
        .storage
        .get_run_thread_id(run_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| run_id.to_string());
    let settings = load_ui_settings(data_dir);
    let policy = match load_thread_policy(data_dir, &thread_id).as_str() {
        "readonly" => WritePolicy::Deny,
        "ask" => {
            return Err("当前对话审批策略为「每次写入前询问」，历史工具重试不会绕过审批；请改为自动允许后重试，或在对话中重新发送。".into())
        }
        _ => WritePolicy::Allow,
    };
    let plugins = forge_tools::PluginTools::load(data_dir);
    let remembered = approvals::load(data_dir, &thread_id);
    let sandbox_tier = settings
        .sandbox_tier
        .clone()
        .unwrap_or_else(|| "workspace".into());
    let gateway = ToolGateway::new(&root, policy)
        .map_err(|e| e.to_string())?
        .with_storage(forge.storage.clone(), None)
        .with_codegraph(forge.workspace_graph(&project).map_err(|e|e.to_string())?)
        .with_plugins(plugins.clone())
        .with_mcp_dir(data_dir.to_path_buf())
        .with_command_allowlist(remembered.command_prefixes.clone())
        .with_action_allowlist(remembered.actions.clone())
        .with_sandbox_tier(forge_tools::SandboxTier::parse(&sandbox_tier));
    let started = Instant::now();
    let result = gateway
        .execute_direct(&call.name, args, &format!("retry-{}", call.id))
        .await;
    let duration_ms = started.elapsed().as_millis() as i64;
    if let Some(err) = &result.error {
        let plugin_disabled = plugins.disabled_error_codes();
        if matches!(
            err.code.as_str(),
            "PERMISSION_DENIED" | "APPROVAL_DENIED" | "SCOPE_DENIED"
        ) || plugin_disabled.iter().any(|code| code == &err.code)
        {
            return Err(format!("无法重试 {}: {} ({})", call.name, err.message, err.code));
        }
    }
    let result_json = serde_json::to_string(&result).unwrap_or_default();
    let changed = forge
        .storage
        .update_tool_call_result(&call.id, &result_json, result.success, duration_ms)
        .map_err(|e| e.to_string())?;
    if !changed {
        return Err("工具调用记录已不存在".into());
    }
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(run.project_id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "tool.retry".into(),
        payload_json: json!({
            "callId": call.id,
            "tool": call.name,
            "success": result.success,
            "durationMs": duration_ms,
        })
        .to_string(),
    });
    let mut updated = call.clone();
    updated.result_json = result_json;
    updated.success = result.success;
    updated.duration_ms = duration_ms;
    Ok(json!({"ok": true, "toolCall": tool_call_json(&updated)}).to_string())
}

#[cfg(test)]
#[path = "tool_retry_tests.rs"]
mod tests;
