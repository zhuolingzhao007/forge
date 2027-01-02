//! Forge native bridge: exposes a single JSON request interface to the TSX UI,
//! keeping all agent execution, tools and persistence in Rust.
use async_trait::async_trait;
use forge_application::{Forge, default_data_dir};
use forge_context::{ContextItem, assemble_context};
#[cfg(test)]
use forge_domain::{ExecutionStrategy, RiskLevel};
use forge_domain::{RunStatus, VerificationLevel};
use forge_observability::build_run_report;
use forge_protocol::desktop::decode;
use forge_protocol::runtime::{PromptImage, SessionPersistence};
use forge_store::NewEvent;
use forge_tools::{
    ApprovalGate, ApprovalRequest, PlanApprovalGate, PlanDecision, PluginTools, ToolGateway,
    UserQuestionGate, UserQuestionRequest, WritePolicy, session_tool_names,
};
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod host_runtime;
#[cfg(test)]
pub(crate) use host_runtime::{TestRuntimeCleanup, find_ancestor_dir, install_test_runtime};
pub(crate) use host_runtime::{
    crate_root, forge_for, resources_dir, runtime_dir, shared_runtime, tokio_rt, tool_router,
};

mod icons;
mod routes;
#[cfg(test)]
use icons::icon_markup;
pub use icons::{Icon, IconProps, SvgIcon, SvgIconProps};
use routes::dispatch;
#[cfg(test)]
use routes::open_path_allowed;

mod agent_lanes;
mod agents;
mod agents_admin;
mod approvals;
mod attachments;
mod compact;
mod delegation;
mod engineering;
mod evolution_ai;
mod evolution_auto;
mod evolution_code;
mod evolution_eval;
mod evolution_insights;
mod evolution_scope;
mod export;
mod file_icons;
mod files;
mod git;
mod git_ai;
mod history;
mod memory;
mod memory_curator;
mod mentions;
mod mission;
mod model_once;
mod observability;
mod org_teams;
mod plugins_admin;
mod project;
mod review;
mod services;
mod settings_admin;
mod skills;
mod tasks;
mod tool_retry;
mod ui_settings_scope;

#[native_module("ui-native")]
fn native(registry: &mut Registry) {
    registry.module::<ForgeApi>();
    registry.register::<Icon>();
    registry.register::<SvgIcon>();
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Persists one `model_inference` span from an `agent.usage` event's timing payload.
pub(crate) fn record_usage_span(
    storage: &forge_store::Storage,
    run_id: &str,
    task_id: Option<&str>,
    params: &Value,
) {
    let Some(timing) = params.get("timing").filter(|v| v.is_object()) else {
        return;
    };
    let started = timing
        .get("startedAt")
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| now_ms().max(0) as u64);
    let duration = timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
    forge_observability::record_model_span(
        storage,
        run_id,
        task_id,
        started,
        duration,
        timing.clone(),
    );
}

mod chat_run;
mod handlers;
mod instructions;
mod ui_live;
mod ui_settings;
mod ui_sync;

pub(crate) use compact::compact_thread_route;
pub(crate) use handlers::*;
pub(crate) use tasks::*;
pub(crate) use ui_live::*;
pub(crate) use ui_settings::*;

// ---------------------------------------------------------------------------
// Helpers: tool argument summaries, truncation, timestamps, session dirs.
// ---------------------------------------------------------------------------

pub(crate) fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

pub(crate) fn summarize_args(name: &str, args: &Value) -> String {
    let s = |key: &str| args.get(key).and_then(|v| v.as_str()).unwrap_or("");
    let arr = |key: &str| {
        args.get(key)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };
    let first_plus = |items: Vec<String>| match items.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    };
    match name {
        "read_file" | "write_file" | "edit_file" | "get_file_outline" | "get_public_api"
        | "inspect_file" => {
            let path = s("path");
            if name == "edit_file" {
                if let Some(n) = args
                    .get("edits")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                {
                    return format!("{path} · {n} edit{}", if n == 1 { "" } else { "s" });
                }
            }
            path.to_string()
        }
        "read_files" => first_plus(
            arr("paths")
                .iter()
                .filter_map(|p| p.get("path").and_then(|v| v.as_str()).map(str::to_string))
                .collect(),
        ),
        "read_ranges" => first_plus(
            arr("ranges")
                .iter()
                .filter_map(|r| {
                    let path = r.get("path").and_then(|v| v.as_str())?;
                    let start = r.get("start_line").and_then(|v| v.as_u64()).unwrap_or(0);
                    let end = r.get("end_line").and_then(|v| v.as_u64()).unwrap_or(0);
                    Some(format!("{path}:{start}-{end}"))
                })
                .collect(),
        ),
        "query_json" => {
            let path = s("path");
            let query = s("query");
            let pointer = s("pointer");
            if !query.is_empty() {
                format!("{path} · \"{query}\"")
            } else if !pointer.is_empty() {
                format!("{path} · {pointer}")
            } else {
                path.to_string()
            }
        }
        "read_symbols" => {
            let path = s("path");
            let symbols: Vec<String> = arr("symbols")
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::to_string)
                .collect();
            if symbols.is_empty() {
                path.to_string()
            } else {
                format!("{path} · {}", symbols.join(", "))
            }
        }
        "read_reference" => {
            let id = s("id");
            let path = s("path");
            if path.is_empty() {
                id.to_string()
            } else {
                format!("{id} · {path}")
            }
        }
        "search_code" => {
            let q = s("query");
            let p = s("path");
            if p.is_empty() {
                format!("\"{q}\"")
            } else {
                format!("\"{q}\" {p}")
            }
        }
        "list_files" => {
            let p = s("path");
            if p.is_empty() { ".".into() } else { p.into() }
        }
        "run_command" => {
            let prog = s("program");
            let rest = arr("args")
                .iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if rest.is_empty() {
                prog.into()
            } else {
                format!("{prog} {rest}")
            }
        }
        "codegraph_context" | "codegraph_impact" => s("symbol").to_string(),
        "replace_symbol_body" => format!("{} · {}", s("path"), s("symbol")),
        "engineering_context" => {
            let symbols: Vec<String> = arr("symbols")
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::to_string)
                .collect();
            let files: Vec<String> = arr("files")
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::to_string)
                .collect();
            if !symbols.is_empty() {
                symbols.join(", ")
            } else if !files.is_empty() {
                first_plus(files)
            } else {
                s("objective").to_string()
            }
        }
        "ctx_execute" => {
            let lang = s("language");
            let intent = s("intent");
            if !intent.is_empty() {
                format!("{lang} · {intent}")
            } else {
                let code = s("code");
                let first = code
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("");
                format!("{lang} · {}", truncate_chars(first.trim(), 60))
            }
        }
        "ctx_batch" => {
            let n = arr("commands").len();
            let queries = arr("queries");
            let q = queries
                .iter()
                .filter_map(|v| v.as_str())
                .next()
                .unwrap_or("");
            if q.is_empty() {
                format!("{n} commands")
            } else {
                format!("{n} commands · \"{q}\"")
            }
        }
        "ctx_index" => {
            let path = s("path");
            if path.is_empty() {
                s("label").to_string()
            } else {
                path.to_string()
            }
        }
        "ctx_search" => {
            let q = s("query");
            let label = s("label");
            if label.is_empty() {
                format!("\"{q}\"")
            } else {
                format!("\"{q}\" {label}")
            }
        }
        "ctx_stats" => "index summary".to_string(),
        "ctx_purge" => {
            if args.get("all").and_then(|v| v.as_bool()).unwrap_or(false) {
                "all sources".to_string()
            } else {
                s("source").to_string()
            }
        }
        "submit_result" => s("summary").to_string(),
        "submit_plan" => s("objective").to_string(),
        _ => {
            let raw = serde_json::to_string(args).unwrap_or_default();
            truncate_chars(&raw, 80)
        }
    }
}

fn read_u64(v: &Value, key: &str) -> u64 {
    v.get(key)
        .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0) as u64)))
        .unwrap_or(0)
}

fn has_session_files(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|mut it| it.next().is_some())
        .unwrap_or(false)
}

/// Parse the optional `{ provider, id }` model envelope shared by lab/graph/memory routes.
pub(crate) fn parse_model_param(params: &Value) -> Option<(String, String)> {
    params.get("model").and_then(|m| {
        let provider = m.get("provider")?.as_str()?.to_string();
        let id = m.get("id")?.as_str()?.to_string();
        Some((provider, id))
    })
}

pub(crate) fn event_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

// ---------------------------------------------------------------------------
// Native module routes
// ---------------------------------------------------------------------------

/// Forge backend API. Every route takes and returns JSON via `request`.
#[module]
pub struct ForgeApi;

#[module]
impl ForgeApi {
    /// Dispatch a Forge route (`/bootstrap`, `/run`, `/events`, `/verify`, ...).
    pub async fn request(route: String, body: String) -> Result<String, String> {
        if route == "/sync/wait" {
            return ui_sync::wait_for_changes(&body).await;
        }
        if route == "/pick_project" {
            let path = file_dialog().open_folder().await?;
            return Ok(json!({"path": path}).to_string());
        }
        blocking(move || handle(&route, &body))
            .await
            .map_err(|e| e.to_string())?
    }
}

fn handle(route: &str, body: &str) -> Result<String, String> {
    let params: Value = if body.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(body).map_err(|e| format!("invalid json: {e}"))?
    };
    dispatch(route, params, default_data_dir())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "agent_team_m1_tests.rs"]
mod agent_team_m1_tests;
#[cfg(test)]
#[path = "codegraph_plugin_acceptance_tests.rs"]
mod codegraph_plugin_acceptance_tests;
#[cfg(test)]
#[path = "org_team_m2_tests.rs"]
mod org_team_m2_tests;
#[cfg(test)]
#[path = "org_team_m3_tests.rs"]
mod org_team_m3_tests;
#[cfg(test)]
#[path = "plugins_acceptance_tests.rs"]
mod plugins_acceptance_tests;
#[cfg(test)]
#[path = "plugins_v2_acceptance_tests.rs"]
mod plugins_v2_acceptance_tests;
#[cfg(test)]
#[path = "scope_acceptance_tests.rs"]
mod scope_acceptance_tests;

#[cfg(test)]
#[path = "files_tests.rs"]
mod files_tests;
