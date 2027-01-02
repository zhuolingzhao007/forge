//! Forge native bridge: exposes a single JSON request interface to the TSX UI,
//! keeping all agent execution, tools and persistence in Rust.
use async_trait::async_trait;
use forge_application::{default_data_dir, Forge};
use forge_context::{assemble_context, ContextItem};
#[cfg(test)]
use forge_domain::{ExecutionStrategy, RiskLevel};
use forge_domain::{RunStatus, VerificationLevel};
use forge_observability::build_run_report;
use forge_protocol::desktop::{decode, AnswerRequest, ApproveRequest, PlanDecisionRequest, RunIdRequest};
use forge_protocol::runtime::{PromptImage, SessionPersistence};
use forge_runtime::{PiRuntime, RuntimeOptions};
use forge_store::NewEvent;
use forge_tools::{
    session_tool_names, ApprovalGate, ApprovalRequest, PlanApprovalGate, PlanDecision,
    PluginTools, SessionToolRouter, ToolGateway, UserQuestionGate, UserQuestionRequest, WritePolicy,
};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod agents;
mod agents_admin;
mod agent_lanes;
mod approvals;
mod attachments;
mod delegation;
mod compact;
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
mod mentions;
mod memory;
mod memory_curator;
mod mission;
mod services;
mod model_once;
mod project; mod org_teams; mod plugins_admin; mod ui_settings_scope;
mod observability;
mod review;
mod settings_admin;
mod skills;
mod tasks;
mod tool_retry;

#[native_module("ui-native")]
fn native(registry: &mut Registry) {
    registry.module::<ForgeApi>();
    registry.register::<Icon>();
    registry.register::<SvgIcon>();
}

/// `/open_path` may reveal the data dir or anything inside an opened project root
/// (the root itself or a changed file within it). `target` must already be canonical.
fn open_path_allowed(target: &Path, data_root: &Path, project_roots: &[PathBuf]) -> bool {
    target == data_root || project_roots.iter().any(|root| target == root || target.starts_with(root))
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Persists one `model_inference` span from an `agent.usage` event's timing payload.
pub(crate) fn record_usage_span(storage: &forge_store::Storage, run_id: &str, task_id: Option<&str>, params: &Value) {
    let Some(timing) = params.get("timing").filter(|v| v.is_object()) else {
        return;
    };
    let started = timing
        .get("startedAt")
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| now_ms().max(0) as u64);
    let duration = timing.get("totalMs").and_then(|v| v.as_u64()).unwrap_or(0);
    forge_observability::record_model_span(storage, run_id, task_id, started, duration, timing.clone());
}

// ---------------------------------------------------------------------------
// Icon: Lucide SVGs drawn through nsh's inline svg element (currentColor).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Props)]
pub struct IconProps {
    /// Lucide icon name: folder, chevron-down, settings, ...
    pub name: Prop<SharedString>,
    /// Size in points (default 16).
    #[prop(default = 16.0)]
    pub size: Prop<f32>,
}

/// A Lucide icon drawn in the surrounding text color.
#[component]
pub fn Icon(props: IconProps) -> impl IntoElement {
    let markup = icon_markup(&props.name.get());
    svg(ImageSrc::svg_markup(&markup))
        .size(px(props.size.get()))
        .flex_shrink_0()
        .accessibility_elements_hidden(true)
}

#[derive(Debug, Clone, PartialEq, Props)]
pub struct SvgIconProps {
    /// Full SVG markup from a resource pack (e.g. `resources/file-icons/*.svg`).
    pub markup: Prop<SharedString>,
    /// Size in points (default 16).
    #[prop(default = 16.0)]
    pub size: Prop<f32>,
}

/// An inline SVG icon rendered from resource-pack markup in the surrounding text color.
#[component]
pub fn SvgIcon(props: SvgIconProps) -> impl IntoElement {
    let markup = props.markup.get();
    svg(ImageSrc::svg_markup(&markup))
        .size(px(props.size.get()))
        .flex_shrink_0()
        .accessibility_elements_hidden(true)
}

fn icon_body(name: &str) -> &'static str {
    match name {
        "folder" => r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
        "folder-open" => r#"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>"#,
        "paperclip" => r#"<path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/>"#,
        "image" => r#"<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>"#,
        "clipboard" => r#"<rect width="8" height="4" x="8" y="2" rx="1" ry="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/>"#,
        "sliders-horizontal" => r#"<line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/>"#,
        "cpu" => r#"<rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><path d="M15 2v2M15 20v2M2 15h2M2 9h2M20 15h2M20 9h2M9 2v2M9 20v2"/>"#,
        "database" => r#"<ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M3 5v14a9 3 0 0 0 18 0V5"/><path d="M3 12a9 3 0 0 0 18 0"/>"#,
        "chevron-down" => r#"<path d="m6 9 6 6 6-6"/>"#,
        "chevron-up" => r#"<path d="m18 15-6-6-6 6"/>"#,
        "chevron-right" => r#"<path d="m9 18 6-6-6-6"/>"#,
        "message-square" => r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#,
        "play" => r#"<polygon points="6 4 20 12 6 20 6 4"/>"#,
        "git-branch" => r#"<circle cx="6" cy="6" r="3"/><circle cx="18" cy="18" r="3"/><path d="M6 9v6a3 3 0 0 0 3 3h6"/>"#,
        "git-commit-horizontal" => r#"<circle cx="12" cy="12" r="3"/><line x1="3" x2="9" y1="12" y2="12"/><line x1="15" x2="21" y1="12" y2="12"/>"#,
        "download" => r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>"#,
        "upload" => r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" x2="12" y1="3" y2="15"/>"#,
        "undo-2" => r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#,
        "circle-check" => r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#,
        "book-open" => r#"<path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20"/><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"/>"#,
        "plus" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "settings" => r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1-1.6 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.6-1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/>"#,
        "moon" => r#"<path d="M12 3a9 9 0 1 0 9 9c0-.5-.4-.9-.9-.9H18a2 2 0 0 1-2-2V7.9c0-.5-.4-.9-.9-.9z"/>"#,
        "sun" => r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/>"#,
        "panel-left" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>"#,
        "panel-right" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M15 3v18"/>"#,
        "search" => r#"<circle cx="11" cy="11" r="7"/><path d="m21 21-4.3-4.3"/>"#,
        "square-pen" => r#"<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"/>"#,
        "file" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>"#,
        "file-code" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 12.5 8 15l2 2.5"/><path d="m14 12.5 2 2.5-2 2.5"/>"#,
        "file-text" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>"#,
        "file-json" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 12a1 1 0 0 0-1 1v1a1 1 0 0 1-1 1 1 1 0 0 1 1 1v1a1 1 0 0 0 1 1"/><path d="M14 18a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1 1 1 0 0 1-1-1v-1a1 1 0 0 0-1-1"/>"#,
        "file-terminal" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="m8 16 2-2-2-2"/><path d="M12 18h4"/>"#,
        "file-image" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><circle cx="10" cy="12" r="2"/><path d="m20 17-1.296-1.296a2.41 2.41 0 0 0-3.408 0L9 22"/>"#,
        "send" => r#"<path d="m5 12 14-7-7 14-2-5z"/>"#,
        "check" => r#"<path d="M20 6 9 17l-5-5"/>"#,
        "circle" => r#"<circle cx="12" cy="12" r="10"/>"#,
        "loader-circle" => r#"<path d="M21 12a9 9 0 1 1-6.219-8.56"/>"#,
        "x" => r#"<path d="M18 6 6 18M6 6l12 12"/>"#,
        "refresh-cw" => r#"<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>"#,
        "circle-alert" => r#"<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>"#,
        "terminal" => r#"<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>"#,
        "clock" => r#"<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>"#,
        "copy" => r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#,
        "square" => r#"<rect width="14" height="14" x="5" y="5" rx="2"/>"#,
        "shield-check" => r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="m9 12 2 2 4-4"/>"#,
        "list" => r#"<path d="M3 12h.01M3 18h.01M3 6h.01M8 12h13M8 18h13M8 6h13"/>"#,
        "sparkles" => r#"<path d="m12 3-1.912 5.813a2 2 0 0 1-1.275 1.275L3 12l5.813 1.912a2 2 0 0 1 1.275 1.275L12 21l1.912-5.813a2 2 0 0 1 1.275-1.275L21 12l-5.813-1.912a2 2 0 0 1-1.275-1.275L12 3Z"/><path d="M5 3v4"/><path d="M19 17v4"/><path d="M3 5h4"/><path d="M17 19h4"/>"#,
        "trash-2" => r#"<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>"#,
        "layers" => r#"<path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z"/><path d="m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65"/><path d="m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65"/>"#,
        "users" => r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>"#,
        "hard-drive" => r#"<line x1="22" x2="2" y1="12" y2="12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><line x1="6" x2="6.01" y1="16" y2="16"/><line x1="10" x2="10.01" y1="16" y2="16"/>"#,
        _ => r#"<circle cx="12" cy="12" r="10"/>"#,
    }
}

fn icon_markup(name: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        icon_body(name)
    )
}

// ---------------------------------------------------------------------------
// Shared Forge storage / tokio runtime
// ---------------------------------------------------------------------------

pub(crate) fn forge_for(data_dir: &Path) -> Result<Arc<Forge>, String> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Forge>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Mutex::default).lock().map_err(|e| e.to_string())?;
    if let Some(forge) = cache.get(data_dir) {
        return Ok(forge.clone());
    }
    // Keep an in-flight request on its original workspace registry when data dirs change.
    cache.retain(|_, forge| Arc::strong_count(forge) > 1);
    let forge = Arc::new(Forge::open(data_dir).map_err(|e| e.to_string())?);
    forge.storage.set_mission_notifier(ui_sync::mission_changed);
    forge.workspaces.set_notifier(ui_sync::project_changed);
    cache.insert(data_dir.to_path_buf(), forge.clone());
    Ok(forge)
}

pub(crate) fn tokio_rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("forge tokio runtime")
    })
}


mod handlers;
mod chat_run;
mod instructions;
mod ui_live;
mod ui_settings;
mod ui_sync;

pub(crate) use compact::*;
pub(crate) use handlers::*;
pub(crate) use tasks::*;
pub(crate) use ui_live::*;
pub(crate) use ui_settings::*; pub(crate) use ui_settings_scope::*;

// ---------------------------------------------------------------------------
// Shared Pi runtime across runs: each session gets its own ToolGateway.
// ---------------------------------------------------------------------------

pub(crate) fn tool_router() -> &'static Arc<SessionToolRouter> {
    static ROUTER: OnceLock<Arc<SessionToolRouter>> = OnceLock::new();
    ROUTER.get_or_init(|| Arc::new(SessionToolRouter::new()))
}

pub(crate) async fn shared_runtime(data_dir: &Path) -> Result<Arc<PiRuntime>, String> {
    #[cfg(test)]
    if let Some(rt) = test_runtimes().lock().unwrap().get(data_dir).cloned() {
        return Ok(rt);
    }
    static RT: OnceLock<tokio::sync::Mutex<Option<(PathBuf, PathBuf, Arc<PiRuntime>)>>> = OnceLock::new();
    static RETIRED_RTS: OnceLock<std::sync::Mutex<Vec<Arc<PiRuntime>>>> = OnceLock::new();
    let lock = RT.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = lock.lock().await;
    let effective_runtime_dir = active_pi_runtime_dir(data_dir);
    if let Some((dir, rdir, rt)) = guard.as_ref() {
        if dir == data_dir && rdir == &effective_runtime_dir && rt.health().await.is_ok() {
            return Ok(rt.clone());
        }
    }
    if let Some((_, _, old_rt)) = guard.take() {
        RETIRED_RTS
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
            .unwrap()
            .push(old_rt);
    }
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir: effective_runtime_dir.clone(),
            agent_dir: forge_pi_dir(data_dir),
            tool_handler: tool_router().clone(),
            stderr_prefix: "pi".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    runtime.initialize(env!("CARGO_PKG_VERSION")).await.map_err(|e| e.to_string())?;
    *guard = Some((data_dir.to_path_buf(), effective_runtime_dir, runtime.clone()));
    Ok(runtime)
}

/// Pi runtime directory from the promoted Forge bundle (`pi_runtime_dist.path`), falling back
/// to the built-in runtime directory. New Pi sessions pick up bundle switches without killing old ones.
fn active_pi_runtime_dir(data_dir: &Path) -> PathBuf {
    if let Ok(forge) = Forge::open(data_dir) {
        if let Ok(Some(bundle)) = forge.evolution().active_forge_bundle() {
            if let Some(pi_root) = forge_application::bundle_pi_runtime_dir(&bundle.manifest) {
                return pi_root;
            }
        }
    }
    runtime_dir()
}

#[cfg(test)]
static TEST_RUNTIMES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<PiRuntime>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(test)]
fn test_runtimes() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<PiRuntime>>> {
    &TEST_RUNTIMES
}

/// Test-only per-data_dir runtime override. Never touches FORGE_RUNTIME_DIR env or the
/// production shared runtime slot, so concurrent tests stay isolated.
#[cfg(test)]
pub(crate) struct TestRuntimeCleanup {
    data_dir: PathBuf,
}

#[cfg(test)]
impl Drop for TestRuntimeCleanup {
    fn drop(&mut self) {
        test_runtimes().lock().unwrap().remove(&self.data_dir);
    }
}

#[cfg(test)]
pub(crate) async fn install_test_runtime(data_dir: &Path, rt_dir: &Path) -> Result<TestRuntimeCleanup, String> {
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir: rt_dir.to_path_buf(),
            agent_dir: forge_pi_dir(data_dir),
            tool_handler: tool_router().clone(),
            stderr_prefix: "pi-test".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    runtime.initialize(env!("CARGO_PKG_VERSION")).await.map_err(|e| e.to_string())?;
    test_runtimes().lock().unwrap().insert(data_dir.to_path_buf(), runtime);
    Ok(TestRuntimeCleanup { data_dir: data_dir.to_path_buf() })
}

/// The repository root, from this crate's source folder (see `build.rs`).
pub(crate) fn crate_root() -> PathBuf {
    Path::new(env!("FORGE_UI_CRATE_DIR"))
        .join("../../../../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn runtime_dir() -> PathBuf {
    std::env::var_os("FORGE_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| exe_ancestor_dir("Resources/runtime/pi"))
        .or_else(|| exe_ancestor_dir("runtime/pi"))
        .unwrap_or_else(|| crate_root().join("runtime/pi"))
}

pub(crate) fn resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .or_else(|| exe_ancestor_dir("Resources/resources"))
        .or_else(|| exe_ancestor_dir("resources"))
        .unwrap_or_else(|| crate_root().join("resources"))
}

/// Locate a directory shipped beside a packaged `.app` bundle (`runtime/pi`,
/// `resources`) or inside its `Contents/Resources` directory.
fn exe_ancestor_dir(rel: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    find_ancestor_dir(exe.parent()?, rel, 5)
}

fn find_ancestor_dir(start: &Path, rel: &str, max_depth: usize) -> Option<PathBuf> {
    let mut current = start.to_path_buf();
    for _ in 0..max_depth {
        let candidate = current.join(rel);
        if candidate.is_dir() {
            return Some(candidate);
        }
        current = current.parent()?.to_path_buf();
    }
    None
}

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
    let arr = |key: &str| args.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let first_plus = |items: Vec<String>| match items.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    };
    match name {
        "read_file" | "write_file" | "edit_file" | "get_file_outline" | "get_public_api" | "inspect_file" => {
            let path = s("path");
            if name == "edit_file" {
                if let Some(n) = args.get("edits").and_then(|v| v.as_array()).map(|a| a.len()) {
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
            if path.is_empty() { id.to_string() } else { format!("{id} · {path}") }
        }
        "search_code" => {
            let q = s("query");
            let p = s("path");
            if p.is_empty() { format!("\"{q}\"") } else { format!("\"{q}\" {p}") }
        }
        "list_files" => {
            let p = s("path");
            if p.is_empty() { ".".into() } else { p.into() }
        }
        "run_command" => {
            let prog = s("program");
            let rest = arr("args").iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ");
            if rest.is_empty() { prog.into() } else { format!("{prog} {rest}") }
        }
        "codegraph_context" | "codegraph_impact" => s("symbol").to_string(),
        "replace_symbol_body" => format!("{} · {}", s("path"), s("symbol")),
        "engineering_context" => {
            let symbols: Vec<String> = arr("symbols").iter().filter_map(|v| v.as_str()).map(str::to_string).collect();
            let files: Vec<String> = arr("files").iter().filter_map(|v| v.as_str()).map(str::to_string).collect();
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
                let first = code.lines().find(|line| !line.trim().is_empty()).unwrap_or("");
                format!("{lang} · {}", truncate_chars(first.trim(), 60))
            }
        }
        "ctx_batch" => {
            let n = arr("commands").len();
            let queries = arr("queries");
            let q = queries.iter().filter_map(|v| v.as_str()).next().unwrap_or("");
            if q.is_empty() { format!("{n} commands") } else { format!("{n} commands · \"{q}\"") }
        }
        "ctx_index" => {
            let path = s("path");
            if path.is_empty() { s("label").to_string() } else { path.to_string() }
        }
        "ctx_search" => {
            let q = s("query");
            let label = s("label");
            if label.is_empty() { format!("\"{q}\"") } else { format!("\"{q}\" {label}") }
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
    v.get(key).and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0) as u64))).unwrap_or(0)
}

fn has_session_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut it| it.next().is_some()).unwrap_or(false)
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
        blocking(move || handle(&route, &body)).await.map_err(|e| e.to_string())?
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

fn dispatch(route: &str, params: Value, data_dir: PathBuf) -> Result<String, String> {
    match route {
        "/bootstrap" => {
            let forge = forge_for(&data_dir)?;
            let projects: Vec<Value> = forge
                .projects
                .list()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|p| json!({"id": p.id, "name": p.name, "root": p.root, "updatedAt": p.updated_at}))
                .collect();
            let runs = list_runs_json(&forge)?;
            if params["listsOnly"] == true {
                return Ok(json!({"projects": projects, "runs": runs}).to_string());
            }
            mission::runner::enable();
            if let Err(err) = mission::runner::ensure_recovered(&forge) {
                eprintln!("[forge] mission startup recovery failed: {err}");
            }
            let missions = mission::api::list_json(&forge, None, 100)?;
            let (models, providers) = load_models(&data_dir);
            let settings = {
                let _guard = ui_settings_guard();
                load_ui_settings(&data_dir)
            };
            Ok(json!({
                "appVersion": env!("CARGO_PKG_VERSION"),
                "piDir": forge_pi_dir(&data_dir).to_string_lossy(),
                "legacyPiDir": legacy_pi_agent_dir().to_string_lossy(),
                "modelConfigError": model_config_error(&data_dir),
                "dataDir": data_dir,
                "projects": projects,
                "runs": runs,
                "missions": missions,
                "models": models_json(&models),
                "providers": providers_json(&providers),
                "settings": settings_json(&settings, forge_plugins::PluginRegistry::load(&data_dir).is_enabled("context-mode")),
                "live": live_json(),
            })
            .to_string())
        }
        "/settings" => {
            let _guard = ui_settings_guard();
            let mut settings = load_ui_settings(&data_dir);
            if let Some(provider) = params.get("provider") {
                save_provider(&data_dir, provider)?;
            }
            if let Some(id) = params.get("deleteProvider").and_then(|v| v.as_str()) {
                delete_provider(&data_dir, id)?;
                if settings.model.as_deref().map(|model| model.starts_with(&format!("{id}::"))).unwrap_or(false) {
                    settings.model = None;
                }
            }
            if let Some(v) = params.get("model") {
                settings.model = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            }
            if let Some(v) = params.get("projectId") {
                settings.project_id = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            }
            if let Some(v) = params.get("theme").and_then(|x| x.as_str()) {
                if matches!(v, "light" | "dark" | "system") {
                    settings.theme = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("codeTheme").and_then(|x| x.as_str()) {
                if valid_code_theme(v) {
                    settings.code_theme = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("language").and_then(|x| x.as_str()) {
                if valid_language(v) {
                    settings.language = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("defaultApprovalPolicy").and_then(|x| x.as_str()) {
                if valid_approval_policy(v) {
                    settings.default_approval_policy = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("defaultMaxAgents").and_then(|x| x.as_u64()) {
                if (1..=16).contains(&v) {
                    settings.default_max_agents = Some(v);
                }
            }
            if let Some(v) = params.get("contextMode").and_then(|x| x.as_bool()) { forge_plugins::set_plugin_enabled(&data_dir, "context-mode", v)?; }
            if let Some(v) = params.get("showShortcutHints").and_then(|x| x.as_bool()) {
                settings.show_shortcut_hints = Some(v);
            }
            if let Some(v) = params.get("thinkingLevel").and_then(|x| x.as_str()) {
                if valid_thinking_level(v) {
                    settings.thinking_level = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("sandboxTier").and_then(|x| x.as_str()) {
                if valid_sandbox_tier(v) {
                    settings.sandbox_tier = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("onboardingDone").and_then(|x| x.as_bool()) {
                settings.onboarding_done = Some(v);
            }
            if let Some(v) = params.get("scope").and_then(|x| x.as_str()) { if !valid_scope(v) { return Err(format!("无效的工作范围: {v}")); } settings.scope = Some(v.to_string()); }
            if let Some(v) = params.get("autoEvolve").and_then(|x| x.as_bool()) {
                settings.auto_evolve = Some(v);
            }
            if let Some(v) = params.get("missionConfirmMode").and_then(|x| x.as_str()) {
                if matches!(v, "auto" | "key" | "strict") {
                    settings.mission_confirm_mode = Some(v.to_string());
                }
            }
            save_ui_settings(&data_dir, &settings)?;
            let (models, providers) = load_models(&data_dir);
            Ok(json!({
                "settings": settings_json(&settings, forge_plugins::PluginRegistry::load(&data_dir).is_enabled("context-mode")),
                "models": models_json(&models),
                "providers": providers_json(&providers),
                "piDir": forge_pi_dir(&data_dir).to_string_lossy(),
                "modelConfigError": model_config_error(&data_dir),
            }).to_string())
        }
        "/plugins" => plugins_admin::list_json(&data_dir), "/plugins/set" => plugins_admin::set_route(&data_dir, &params), "/plugins/config" => plugins_admin::config_route(&data_dir, &params), "/plugins/install" => plugins_admin::install_route(&data_dir, &params), "/plugins/remove" => plugins_admin::remove_route(&data_dir, &params),
        "/providers/import" => {
            let merge = params.get("merge").and_then(|v| v.as_bool()).unwrap_or(false);
            let (imported, skipped) = import_legacy_providers(&data_dir, merge)?;
            let (models, providers) = load_models(&data_dir);
            Ok(json!({
                "imported": imported,
                "skipped": skipped,
                "models": models_json(&models),
                "providers": providers_json(&providers),
                "piDir": forge_pi_dir(&data_dir).to_string_lossy(),
                "modelConfigError": model_config_error(&data_dir),
            }).to_string())
        }
        "/open_path" => {
            let path = params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?;
            let target = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
            let data_root = std::fs::canonicalize(&data_dir).unwrap_or_else(|_| data_dir.clone());
            let project_roots: Vec<PathBuf> = {
                let forge = forge_for(&data_dir)?;
                forge
                    .projects
                    .list()
                    .map_err(|e| e.to_string())?
                    .iter()
                    .filter_map(|p| forge.projects.project_for_workspace(p.id.as_str()).ok())
                    .map(|p| PathBuf::from(p.root))
                    .collect()
            };
            if !open_path_allowed(&target, &data_root, &project_roots) {
                return Err("path not allowed".into());
            }
            std::process::Command::new("open")
                .arg(&target)
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(json!({"ok": true}).to_string())
        }
        "/open_project" => {
            let path = params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?;
            let forge = forge_for(&data_dir)?;
            let project = forge.projects.open_project(path).map_err(|e| e.to_string())?;
            let _guard = ui_settings_guard();
            let mut settings = load_ui_settings(&data_dir);
            settings.project_id = Some(project.id.to_string());
            let _ = save_ui_settings(&data_dir, &settings);
            Ok(json!({"id": project.id, "name": project.name, "root": project.root}).to_string())
        }
        "/project/tree" => files::tree_route(&data_dir, &params),
        other if other.starts_with("/project/") => project::handle(other, &params, &data_dir),
        "/file/content" => files::content_route(&data_dir, &params),
        "/mentions" => mentions::mentions_route(&data_dir, &params),
        "/mcp/servers" => settings_admin::mcp_servers_route(&data_dir, &params),
        "/mcp/save" => settings_admin::mcp_save_route(&data_dir, &params),
        "/mcp/import" => settings_admin::mcp_import_route(&data_dir, &params),
        "/mcp/delete" => settings_admin::mcp_delete_route(&data_dir, &params),
        "/mcp/toggle" => settings_admin::mcp_toggle_route(&data_dir, &params),
        "/mcp/test" => settings_admin::mcp_test_route(&data_dir, &params),
        "/context/index-stats" => settings_admin::context_index_stats_route(&data_dir, &params),
        "/settings/system-info" => settings_admin::system_info_route(&data_dir, &params),
        "/approvals/overview" => {
            let forge = forge_for(&data_dir)?;
            approvals::overview_route(&data_dir, &forge, &params)
        }
        "/run" => start_run(&data_dir, serde_json::from_value(params).map_err(|e| e.to_string())?),
        "/tool/retry" => {
            let data_dir = data_dir.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            tokio_rt().spawn(async move {
                let res = tool_retry::retry_tool_route(&data_dir, &params).await;
                let _ = tx.send(res);
            });
            rx.recv().map_err(|e| e.to_string())?
        }
        "/task/delete" => delete_task_route(&data_dir, &params),
        "/task/export" => export::export_route(&data_dir, &params),
        "/run/undo" => undo_run_route(&data_dir, &params),
        "/run/hunks" => review::hunks_route(&data_dir, &params),
        "/run/revert-hunk" => review::revert_hunk_route(&data_dir, &params),
        "/run/steps" => history::steps_route(&data_dir, &params),
        "/run/rollback-step" => history::rollback_step_route(&data_dir, &params),
        "/skills" => skills::list_route(&data_dir),
        "/file-icons" => file_icons::route(&data_dir),
        "/skills/save" => skills::save_route(&data_dir, &params),
        "/skills/delete" => skills::delete_route(&data_dir, &params),
        "/agents" => agents::list_route(&data_dir),
        "/agents/detail" => agents_admin::detail_route(&data_dir, &params),
        "/agents/save" => agents_admin::save_route(&data_dir, &params),
        "/agents/duplicate" => agents_admin::duplicate_route(&data_dir, &params),
        "/agents/archive" => agents_admin::archive_route(&data_dir, &params),
        "/agent-lanes/open" => agent_lanes::open_route(&data_dir, &params),
        "/agent-lanes/list" => agent_lanes::list_route(&data_dir, &params),
        "/teams/list" => org_teams::list_route(&data_dir, &params), "/teams/detail" => org_teams::detail_route(&data_dir, &params),
        "/teams/save" => org_teams::save_route(&data_dir, &params), "/teams/duplicate" => org_teams::duplicate_route(&data_dir, &params),
        "/teams/archive" => org_teams::archive_route(&data_dir, &params),
        "/observability" => observability::route(&data_dir, &params),
        "/thread/approvals" => approvals::route(&data_dir, &params),
        "/thread/compact" => {
            let data_dir = data_dir.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            tokio_rt().spawn(async move {
                let res = compact_thread_route(&data_dir, &params).await;
                let _ = tx.send(res);
            });
            rx.recv().map_err(|e| e.to_string())?
        }
        "/thread/policy" => {
            let thread_id = params.get("threadId").and_then(|v| v.as_str()).ok_or("missing threadId")?;
            let policy = params.get("policy").and_then(|v| v.as_str()).ok_or("missing policy")?;
            save_thread_policy(&data_dir, thread_id, policy)?;
            Ok(json!({"ok": true, "policy": policy}).to_string())
        }
        "/live" => Ok(live_snapshot(params)?.to_string()),
        "/cancel" => {
            let RunIdRequest { run_id } = decode(&params)?;
            cancel_set().lock().map_err(|e| e.to_string())?.insert(run_id.clone());
            release_approvals_for_run(&run_id);
            release_questions_for_run(&run_id);
            release_plans_for_run(&run_id);
            let forge = forge_for(&data_dir)?;
            if let Some(id) = forge
                .storage
                .mission_for_run(&run_id)
                .map_err(|e| e.to_string())?
            {
                delegation::stop(&mission::service::MissionService::new(&forge), &id)?;
            }
            Ok(json!({"ok": true}).to_string())
        }
        "/plan/decide" => {
            let PlanDecisionRequest { id, approved, feedback } = decode(&params)?;
            let feedback = feedback.as_deref().unwrap_or_default().trim();
            let ok = decide_pending_plan(&id, approved, truncate_chars(feedback, 2000));
            Ok(json!({"ok": ok, "approved": approved}).to_string())
        }
        "/answer" => {
            let AnswerRequest { id, answer } = decode(&params)?;
            let answer = answer.trim();
            if answer.is_empty() {
                return Err("answer is empty".into());
            }
            let ok = answer_pending_question(&id, truncate_chars(answer, 4000));
            Ok(json!({"ok": ok}).to_string())
        }
        "/approve" => {
            let ApproveRequest { id, allow, remember } = decode(&params)?;
            let remember = remember.unwrap_or(false);
            let ok = decide_pending_approval(&id, allow, remember);
            Ok(json!({"ok": ok, "allow": allow, "remember": remember}).to_string())
        }
        "/events" => {
            let RunIdRequest { run_id } = decode(&params)?;
            let forge = forge_for(&data_dir)?;
            events_json(&forge, &run_id)
        }
        "/verify" => verify(&data_dir, &params),
        "/knowledge" => memory::knowledge_list(&data_dir, &params),
        "/knowledge_add" => memory::knowledge_add(&data_dir, &params),
        "/knowledge_update" => memory::knowledge_update(&data_dir, &params),
        "/knowledge_delete" => memory::knowledge_delete(&data_dir, &params),
        "/knowledge_toggle" => memory::knowledge_toggle(&data_dir, &params),
        "/experience_status" => memory::experience_status(&data_dir, &params),
        "/knowledge/from_experience" => memory::knowledge_from_experience(&data_dir, &params),
        "/experience_policy" => memory::experience_policy(&data_dir, &params),
        "/memory/curate" => memory::curate(&data_dir, &params),
        "/tasks/list" => {
            let forge = forge_for(&data_dir)?;
            let project_id = params.get("projectId").and_then(|v| v.as_str());
            let tasks = tasks::unified_tasks_json(&forge, project_id)?;
            Ok(json!({"tasks": tasks}).to_string())
        }
        "/mission/delete" => delete_mission_route(&data_dir, &params),
        "/mission/attempt/tools" => {
            let forge = forge_for(&data_dir)?;
            let id = params
                .get("attemptId")
                .or_else(|| params.get("taskId"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "attemptId is required".to_string())?;
            let mission_id = params
                .get("missionId")
                .or_else(|| params.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let session_id = if id.starts_with("mission-") {
                id.to_string()
            } else {
                format!("mission-{mission_id}-{id}")
            };
            let calls = forge
                .storage
                .tool_calls_for_session(&session_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "tools": calls.iter().map(tool_call_json).collect::<Vec<_>>() }).to_string())
        }
        route if route.starts_with("/mission/") => {
            let forge = forge_for(&data_dir)?;
            let mut params = params;
            if route == "/mission/create" {
                delegation::configure(&forge, &load_ui_settings(&data_dir), &mut params)?;
            }
            let result = mission::api::dispatch(&forge, route, &params);
            if result.is_ok() {
                let mission_id = params
                    .get("id")
                    .or_else(|| params.get("missionId"))
                    .and_then(|v| v.as_str());
                match route {
                    "/mission/pause" | "/mission/cancel" | "/mission/rollback" => {
                        if let Some(id) = mission_id {
                            mission::approval::release_for_mission(id);
                        }
                    }
                    "/mission/inbox/answer" => {
                        if let (Some(id), Some(inbox_id)) = (
                            mission_id,
                            params.get("inboxId").and_then(|v| v.as_str()),
                        ) {
                            if let Ok(allow) =
                                mission::approval::parse_tool_decision(params.get("decision"))
                            {
                                mission::approval::notify_answered(id, inbox_id, allow);
                            }
                        }
                    }
                    _ => {}
                }
            }
            result.map(|value| value.to_string())
        }
        other if other.starts_with("/fabric/") => engineering::fabric::handle(other, &params, &data_dir),
        other if other.starts_with("/graph/") => engineering::graph::handle(other, &params, &data_dir),
        other if other.starts_with("/evolution/") => engineering::evolution::handle(other, &params, &data_dir),
        other if other.starts_with("/lab/") => engineering::lab::handle(other, &params, &data_dir),
        other if other.starts_with("/git/") => git::handle(other, &params, &data_dir),
        other => Err(format!("unknown route: {other}")),
    }
}



#[cfg(test)] #[path = "lib_tests.rs"] mod tests;

#[cfg(test)] #[path = "agent_team_m1_tests.rs"] mod agent_team_m1_tests;
#[cfg(test)] #[path = "org_team_m2_tests.rs"] mod org_team_m2_tests; #[cfg(test)] #[path = "org_team_m3_tests.rs"] mod org_team_m3_tests; #[cfg(test)] #[path = "plugins_acceptance_tests.rs"] mod plugins_acceptance_tests; #[cfg(test)] #[path = "plugins_v2_acceptance_tests.rs"] mod plugins_v2_acceptance_tests; #[cfg(test)] #[path = "codegraph_plugin_acceptance_tests.rs"] mod codegraph_plugin_acceptance_tests; #[cfg(test)] #[path = "scope_acceptance_tests.rs"] mod scope_acceptance_tests;

#[cfg(test)]
#[path = "files_tests.rs"]
mod files_tests;
