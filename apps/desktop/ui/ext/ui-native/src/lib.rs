//! Forge native bridge: exposes a single JSON request interface to the TSX UI,
//! keeping all agent execution, tools and persistence in Rust.

use async_trait::async_trait;
use forge_application::{default_data_dir, Forge};
use forge_context::{assemble_context, ContextItem, SkillRegistry};
use forge_domain::{ExecutionStrategy, RiskLevel, RunStatus, VerificationLevel};
use forge_observability::build_run_report;
use forge_protocol::runtime::{PromptImage, SessionCreateParams, SessionPersistence};
use forge_runtime::{PiRuntime, RuntimeOptions};
use forge_store::NewEvent;
use forge_tools::{ApprovalGate, ApprovalRequest, SessionToolRouter, ToolGateway, WritePolicy, TOOL_NAMES};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod attachments;
mod engineering;
mod team;

#[native_module("ui-native")]
fn native(registry: &mut Registry) {
    registry.module::<ForgeApi>();
    registry.register::<Icon>();
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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
        "chevron-right" => r#"<path d="m9 18 6-6-6-6"/>"#,
        "message-square" => r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#,
        "play" => r#"<polygon points="6 4 20 12 6 20 6 4"/>"#,
        "git-branch" => r#"<circle cx="6" cy="6" r="3"/><circle cx="18" cy="18" r="3"/><path d="M6 9v6a3 3 0 0 0 3 3h6"/>"#,
        "circle-check" => r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#,
        "book-open" => r#"<path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20"/><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"/>"#,
        "plus" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "settings" => r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1-1.6 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.6-1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/>"#,
        "moon" => r#"<path d="M12 3a9 9 0 1 0 9 9c0-.5-.4-.9-.9-.9H18a2 2 0 0 1-2-2V7.9c0-.5-.4-.9-.9-.9z"/>"#,
        "sun" => r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/>"#,
        "panel-left" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>"#,
        "search" => r#"<circle cx="11" cy="11" r="7"/><path d="m21 21-4.3-4.3"/>"#,
        "square-pen" => r#"<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"/>"#,
        "file" => r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>"#,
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
    static CACHE: OnceLock<Mutex<Option<(PathBuf, Arc<Forge>)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().map_err(|e| e.to_string())?;
    if let Some((dir, forge)) = guard.as_ref() {
        if dir == data_dir {
            return Ok(forge.clone());
        }
    }
    let forge = Arc::new(Forge::open(data_dir).map_err(|e| e.to_string())?);
    *guard = Some((data_dir.to_path_buf(), forge.clone()));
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

// ---------------------------------------------------------------------------
// UI settings (remembered model, project, approval policy, theme)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct UiSettings {
    model: Option<String>,
    project_id: Option<String>,
    approval_policy: Option<String>,
    theme: Option<String>,
    team_max_agents: Option<u8>,
    team_verify_level: Option<String>,
}

fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ui-settings.json")
}

fn valid_verify_level(v: &str) -> bool {
    matches!(v, "none" | "L1" | "L2" | "L3" | "L4" | "L5")
}

fn load_ui_settings(data_dir: &Path) -> UiSettings {
    let Ok(text) = std::fs::read_to_string(settings_path(data_dir)) else {
        return UiSettings::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return UiSettings::default();
    };
    let s = |key: &str| v.get(key).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(str::to_string);
    let team_max_agents = v
        .get("teamMaxAgents")
        .and_then(|x| x.as_u64())
        .filter(|n| (1..=8).contains(n))
        .map(|n| n as u8);
    let team_verify_level = s("teamVerifyLevel").filter(|v| valid_verify_level(v));
    UiSettings {
        model: s("model"),
        project_id: s("projectId"),
        approval_policy: s("approvalPolicy"),
        theme: s("theme"),
        team_max_agents,
        team_verify_level,
    }
}

fn save_ui_settings(data_dir: &Path, settings: &UiSettings) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let mut obj = serde_json::Map::new();
    if let Some(model) = &settings.model {
        obj.insert("model".into(), Value::String(model.clone()));
    }
    if let Some(pid) = &settings.project_id {
        obj.insert("projectId".into(), Value::String(pid.clone()));
    }
    if let Some(policy) = &settings.approval_policy {
        obj.insert("approvalPolicy".into(), Value::String(policy.clone()));
    }
    if let Some(theme) = &settings.theme {
        obj.insert("theme".into(), Value::String(theme.clone()));
    }
    if let Some(agents) = settings.team_max_agents {
        obj.insert("teamMaxAgents".into(), json!(agents));
    }
    if let Some(level) = &settings.team_verify_level {
        obj.insert("teamVerifyLevel".into(), Value::String(level.clone()));
    }
    std::fs::write(settings_path(data_dir), Value::Object(obj).to_string()).map_err(|e| e.to_string())
}

fn settings_json(settings: &UiSettings) -> Value {
    json!({
        "model": settings.model.clone().unwrap_or_else(|| "auto".into()),
        "projectId": settings.project_id,
        "approvalPolicy": settings.approval_policy.clone().unwrap_or_else(|| "allow".into()),
        "theme": settings.theme,
        "teamMaxAgents": settings.team_max_agents.unwrap_or(2),
        "teamVerifyLevel": settings.team_verify_level.clone().filter(|v| valid_verify_level(v)).unwrap_or_else(|| "none".into()),
    })
}

// ---------------------------------------------------------------------------
// Model catalogue (cached on ~/.pi/agent/models.json mtime)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ModelInfo {
    provider: String,
    id: String,
    name: String,
}

#[derive(Clone)]
struct ProviderInfo {
    id: String,
    name: String,
    base_url: String,
    configured: bool,
    model_count: usize,
}

fn pi_agent_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join(".pi/agent")
}

fn models_cache() -> &'static Mutex<Option<(u128, Vec<ModelInfo>, Vec<ProviderInfo>)>> {
    static CACHE: OnceLock<Mutex<Option<(u128, Vec<ModelInfo>, Vec<ProviderInfo>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn file_stamp(path: &Path) -> u128 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn load_models() -> (Vec<ModelInfo>, Vec<ProviderInfo>) {
    let dir = pi_agent_dir();
    let models_path = dir.join("models.json");
    let auth_path = dir.join("auth.json");
    let stamp = file_stamp(&models_path) ^ file_stamp(&auth_path).rotate_left(17);
    if let Ok(guard) = models_cache().lock() {
        if let Some((cached_stamp, models, providers)) = guard.as_ref() {
            if *cached_stamp == stamp {
                return (models.clone(), providers.clone());
            }
        }
    }
    let mut models = Vec::new();
    let mut providers = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&models_path) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let auth = std::fs::read_to_string(&auth_path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            if let Some(map) = value.get("providers").and_then(|p| p.as_object()) {
                for (provider, cfg) in map {
                    let provider_name = cfg.get("name").and_then(|v| v.as_str()).unwrap_or(provider).to_string();
                    let base_url = cfg.get("baseUrl").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let key_ok = match cfg.get("apiKey") {
                        Some(Value::String(s)) if !s.is_empty() => match s.strip_prefix('$') {
                            Some(var) => std::env::var(var).is_ok(),
                            None => true,
                        },
                        Some(Value::Object(m)) => m.values().any(|v| v.as_str().map(|s| !s.is_empty()).unwrap_or(false)),
                        _ => false,
                    };
                    let configured = key_ok || auth.contains_key(provider);
                    let mut count = 0usize;
                    if let Some(list) = cfg.get("models").and_then(|m| m.as_array()) {
                        for model in list {
                            let Some(id) = model.get("id").and_then(|v| v.as_str()) else { continue };
                            let name = model.get("name").and_then(|v| v.as_str()).unwrap_or(id).to_string();
                            models.push(ModelInfo { provider: provider.clone(), id: id.to_string(), name });
                            count += 1;
                        }
                    }
                    providers.push(ProviderInfo { id: provider.clone(), name: provider_name, base_url, configured, model_count: count });
                }
            }
        }
    }
    providers.sort_by(|a, b| b.model_count.cmp(&a.model_count).then_with(|| a.id.cmp(&b.id)));
    if let Ok(mut guard) = models_cache().lock() {
        *guard = Some((stamp, models.clone(), providers.clone()));
    }
    (models, providers)
}

fn models_json(models: &[ModelInfo]) -> Vec<Value> {
    models
        .iter()
        .map(|m| json!({"provider": m.provider, "id": m.id, "name": m.name}))
        .collect()
}

fn providers_json(providers: &[ProviderInfo]) -> Vec<Value> {
    providers
        .iter()
        .map(|p| json!({
            "id": p.id, "name": p.name, "baseUrl": p.base_url,
            "configured": p.configured, "modelCount": p.model_count,
        }))
        .collect()
}

// ---------------------------------------------------------------------------
// Live run state
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct LiveTool {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) arg: String,
    pub(crate) state: String,
    pub(crate) duration_ms: u64,
    pub(crate) started_at_ms: i64,
}

impl LiveTool {
    pub(crate) fn json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "arg": self.arg,
            "state": self.state, "durationMs": self.duration_ms,
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct TokenUsage {
    pub(crate) input: u64,
    pub(crate) output: u64,
    pub(crate) cache_read: u64,
    pub(crate) cache_write: u64,
    pub(crate) total: u64,
    pub(crate) cost_usd: f64,
}

impl TokenUsage {
    pub(crate) fn total_tokens(&self) -> u64 {
        if self.total > 0 {
            self.total
        } else {
            self.input + self.output + self.cache_read + self.cache_write
        }
    }
    pub(crate) fn json(&self) -> Value {
        json!({
            "input": self.input, "output": self.output,
            "cacheRead": self.cache_read, "cacheWrite": self.cache_write,
            "total": self.total_tokens(), "costUsd": self.cost_usd,
        })
    }
}

pub(crate) fn usage_from_value(v: &Value) -> TokenUsage {
    TokenUsage {
        input: read_u64(v, "input"),
        output: read_u64(v, "output"),
        cache_read: read_u64(v, "cacheRead"),
        cache_write: read_u64(v, "cacheWrite"),
        total: read_u64(v, "total"),
        cost_usd: v.get("costUsd").and_then(|x| x.as_f64()).unwrap_or(0.0),
    }
}

/// Folds one `agent.usage` event payload into a running total.
pub(crate) fn accumulate_usage(usage: &mut TokenUsage, params: &Value) {
    let Some(u) = params.get("usage") else { return };
    let input = read_u64(u, "input");
    let output = read_u64(u, "output");
    let cache_read = read_u64(u, "cacheRead");
    let cache_write = read_u64(u, "cacheWrite");
    let total = read_u64(u, "totalTokens");
    let cost = u
        .get("cost")
        .map(|c| c.get("total").map(|t| t.as_f64().unwrap_or(0.0)).unwrap_or_else(|| c.as_f64().unwrap_or(0.0)))
        .unwrap_or(0.0);
    usage.input += input;
    usage.output += output;
    usage.cache_read += cache_read;
    usage.cache_write += cache_write;
    usage.total += if total > 0 { total } else { input + output + cache_read + cache_write };
    usage.cost_usd += cost;
}

#[derive(Clone)]
pub(crate) struct PendingApproval {
    pub(crate) id: String,
    pub(crate) tool: String,
    pub(crate) path: String,
    pub(crate) summary: String,
}

impl PendingApproval {
    pub(crate) fn json(&self) -> Value {
        json!({"id": self.id, "tool": self.tool, "path": self.path, "summary": self.summary})
    }
}

#[derive(Clone)]
pub(crate) struct LiveRun {
    pub(crate) running: bool,
    pub(crate) status: String,
    pub(crate) text: String,
    pub(crate) tools: Vec<LiveTool>,
    pub(crate) error: Option<String>,
    pub(crate) usage: TokenUsage,
    pub(crate) model: String,
    pub(crate) session_id: String,
    pub(crate) thread_id: String,
    pub(crate) started_at: i64,
    pub(crate) finished_at: Option<i64>,
    pub(crate) pending_approval: Option<PendingApproval>,
}

impl LiveRun {
    pub(crate) fn new(session_id: String, thread_id: String) -> Self {
        Self {
            running: true,
            status: "正在启动 Agent…".into(),
            text: String::new(),
            tools: Vec::new(),
            error: None,
            usage: TokenUsage::default(),
            model: String::new(),
            session_id,
            thread_id,
            started_at: now_ms(),
            finished_at: None,
            pending_approval: None,
        }
    }

    fn json(&self) -> Value {
        let elapsed = self.finished_at.unwrap_or_else(now_ms) - self.started_at;
        json!({
            "running": self.running,
            "status": self.status,
            "text": self.text,
            "tools": self.tools.iter().map(|t| t.json()).collect::<Vec<_>>(),
            "error": self.error,
            "usage": self.usage.json(),
            "model": self.model,
            "sessionId": self.session_id,
            "threadId": self.thread_id,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "elapsedMs": elapsed.max(0),
            "pendingApproval": self.pending_approval.as_ref().map(|p| p.json()),
        })
    }
}

pub(crate) fn live_map() -> &'static Mutex<HashMap<String, LiveRun>> {
    static MAP: OnceLock<Mutex<HashMap<String, LiveRun>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn update_live(run_id: &str, f: impl FnOnce(&mut LiveRun)) {
    if let Ok(mut map) = live_map().lock() {
        if let Some(live) = map.get_mut(run_id) {
            f(live);
        }
    }
}

pub(crate) fn insert_live_run(run_id: &str, session_id: String, thread_id: String, status: &str) {
    if let Ok(mut map) = live_map().lock() {
        let mut live = LiveRun::new(session_id, thread_id);
        live.status = status.to_string();
        map.insert(run_id.to_string(), live);
    }
}

pub(crate) fn approval_policy_mode(data_dir: &Path) -> String {
    match load_ui_settings(data_dir).approval_policy.as_deref() {
        Some("readonly") => "readonly".into(),
        Some("ask") => "ask".into(),
        _ => "allow".into(),
    }
}

fn live_json() -> Value {
    let map = live_map().lock().unwrap();
    let obj: serde_json::Map<String, Value> = map.iter().map(|(id, l)| (id.clone(), l.json())).collect();
    Value::Object(obj)
}

pub(crate) fn cancel_set() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(crate) fn is_cancelled(run_id: &str) -> bool {
    cancel_set().lock().map(|set| set.contains(run_id)).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// UI approval gate (Ask policy): blocks the tool until the user decides.
// ---------------------------------------------------------------------------

struct PendingEntry {
    run_id: String,
    sender: tokio::sync::oneshot::Sender<bool>,
}

fn pending_approvals() -> &'static Mutex<HashMap<String, PendingEntry>> {
    static MAP: OnceLock<Mutex<HashMap<String, PendingEntry>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) struct UiApprovalGate {
    pub(crate) run_id: String,
    /// Set for team workers: the approval shows on that task instead of the single-run slot.
    pub(crate) task_id: Option<String>,
}

#[async_trait]
impl ApprovalGate for UiApprovalGate {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = format!("ap-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = tokio::sync::oneshot::channel();
        if let Ok(mut map) = pending_approvals().lock() {
            map.insert(id.clone(), PendingEntry { run_id: self.run_id.clone(), sender: tx });
        }
        let pending = PendingApproval {
            id: id.clone(),
            tool: request.tool.clone(),
            path: request.path.clone().unwrap_or_default(),
            summary: request.summary.clone(),
        };
        if let Some(task_id) = &self.task_id {
            team::task_add_pending_approval(&self.run_id, task_id, pending);
        } else {
            update_live(&self.run_id, |l| l.pending_approval = Some(pending));
        }
        let decision = match tokio::time::timeout(Duration::from_secs(600), rx).await {
            Ok(Ok(v)) => v,
            _ => false,
        };
        if let Ok(mut map) = pending_approvals().lock() {
            map.remove(&id);
        }
        if let Some(task_id) = &self.task_id {
            team::task_clear_pending_approval(&self.run_id, task_id, &id);
        } else {
            update_live(&self.run_id, |l| l.pending_approval = None);
        }
        decision
    }
}

pub(crate) fn release_approvals_for_run(run_id: &str) {
    if let Ok(mut map) = pending_approvals().lock() {
        let ids: Vec<String> = map.iter().filter(|(_, e)| e.run_id == run_id).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some(entry) = map.remove(&id) {
                let _ = entry.sender.send(false);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared Pi runtime across runs: each session gets its own ToolGateway.
// ---------------------------------------------------------------------------

pub(crate) fn tool_router() -> &'static Arc<SessionToolRouter> {
    static ROUTER: OnceLock<Arc<SessionToolRouter>> = OnceLock::new();
    ROUTER.get_or_init(|| Arc::new(SessionToolRouter::new()))
}

pub(crate) async fn shared_runtime() -> Result<Arc<PiRuntime>, String> {
    static RT: OnceLock<tokio::sync::Mutex<Option<Arc<PiRuntime>>>> = OnceLock::new();
    let lock = RT.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = lock.lock().await;
    if let Some(rt) = guard.as_ref() {
        if rt.health().await.is_ok() {
            return Ok(rt.clone());
        }
    }
    *guard = None;
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir: runtime_dir(),
            tool_handler: tool_router().clone(),
            stderr_prefix: "pi".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    runtime.initialize(env!("CARGO_PKG_VERSION")).await.map_err(|e| e.to_string())?;
    *guard = Some(runtime.clone());
    Ok(runtime)
}

pub(crate) fn crate_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn runtime_dir() -> PathBuf {
    std::env::var_os("FORGE_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate_root().join("runtime/pi"))
}

pub(crate) fn resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate_root().join("resources"))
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
    match name {
        "read_file" | "write_file" | "edit_file" => {
            let path = s("path");
            if name == "edit_file" {
                if let Some(n) = args.get("edits").and_then(|v| v.as_array()).map(|a| a.len()) {
                    return format!("{path} · {n} edit{}", if n == 1 { "" } else { "s" });
                }
            }
            path.to_string()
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
            let rest = args
                .get("args")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            if rest.is_empty() { prog.into() } else { format!("{prog} {rest}") }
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
        if route == "/pick_project" {
            let dialog = nsh_core::file_dialog::OpenDialog::folders();
            let answer = nsh_core::element::pick_paths(dialog).await.map_err(|e| e.to_string())?;
            return match answer {
                Some(paths) if !paths.is_empty() => Ok(json!({"path": paths[0]}).to_string()),
                _ => Ok(json!({"path": null}).to_string()),
            };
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
    let data_dir = default_data_dir();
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
            let (models, providers) = load_models();
            let settings = load_ui_settings(&data_dir);
            Ok(json!({
                "appVersion": env!("CARGO_PKG_VERSION"),
                "piDir": pi_agent_dir().to_string_lossy(),
                "dataDir": data_dir,
                "projects": projects,
                "runs": runs,
                "models": models_json(&models),
                "providers": providers_json(&providers),
                "settings": settings_json(&settings),
                "live": live_json(),
            })
            .to_string())
        }
        "/settings" => {
            let mut settings = load_ui_settings(&data_dir);
            if let Some(v) = params.get("model") {
                settings.model = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            }
            if let Some(v) = params.get("approvalPolicy").and_then(|x| x.as_str()) {
                if matches!(v, "allow" | "ask" | "readonly") {
                    settings.approval_policy = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("projectId") {
                settings.project_id = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            }
            if let Some(v) = params.get("theme").and_then(|x| x.as_str()) {
                if matches!(v, "light" | "dark") {
                    settings.theme = Some(v.to_string());
                }
            }
            if let Some(v) = params.get("teamMaxAgents") {
                let n = v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
                if let Some(n) = n.filter(|n| (1..=8).contains(n)) {
                    settings.team_max_agents = Some(n as u8);
                }
            }
            if let Some(v) = params.get("teamVerifyLevel").and_then(|x| x.as_str()) {
                if valid_verify_level(v) {
                    settings.team_verify_level = Some(v.to_string());
                }
            }
            save_ui_settings(&data_dir, &settings)?;
            Ok(json!({"settings": settings_json(&settings)}).to_string())
        }
        "/open_path" => {
            let path = params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?;
            let target = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
            let data_root = std::fs::canonicalize(&data_dir).unwrap_or_else(|_| data_dir.clone());
            let allowed = target == data_root || {
                let forge = forge_for(&data_dir)?;
                forge
                    .projects
                    .list()
                    .map_err(|e| e.to_string())?
                    .iter()
                    .any(|p| std::fs::canonicalize(&p.root).map(|r| r == target).unwrap_or(false))
            };
            if !allowed {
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
            let mut settings = load_ui_settings(&data_dir);
            settings.project_id = Some(project.id.to_string());
            let _ = save_ui_settings(&data_dir, &settings);
            Ok(json!({"id": project.id, "name": project.name, "root": project.root}).to_string())
        }
        "/run" => start_run(&data_dir, &params),
        "/team/plan" => team::plan_team_route(&data_dir, &params),
        "/team/start" => team::start_team_route(&data_dir, &params),
        "/live" => Ok(json!({"runs": live_json(), "teams": team::teams_json()}).to_string()),
        "/cancel" => {
            let run_id = params.get("run_id").and_then(|v| v.as_str()).ok_or("missing run_id")?;
            cancel_set().lock().map_err(|e| e.to_string())?.insert(run_id.to_string());
            release_approvals_for_run(run_id);
            Ok(json!({"ok": true}).to_string())
        }
        "/approve" => {
            let id = params.get("id").and_then(|v| v.as_str()).ok_or("missing id")?;
            let allow = params.get("allow").and_then(|v| v.as_bool()).unwrap_or(false);
            let entry = pending_approvals().lock().map_err(|e| e.to_string())?.remove(id);
            let ok = match entry {
                Some(entry) => {
                    let _ = entry.sender.send(allow);
                    true
                }
                None => false,
            };
            Ok(json!({"ok": ok}).to_string())
        }
        "/events" => {
            let run_id = params.get("run_id").and_then(|v| v.as_str()).ok_or("missing run_id")?;
            let forge = forge_for(&data_dir)?;
            events_json(&forge, run_id)
        }
        "/verify" => verify(&data_dir, &params),
        "/knowledge" => {
            let forge = forge_for(&data_dir)?;
            let project_id = params.get("project_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            let service = forge.knowledge();
            let items: Vec<Value> = service
                .list_knowledge(project_id, 100)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|k| json!({
                    "id": k.id, "projectId": k.project_id, "kind": k.kind,
                    "title": k.title, "content": k.content, "source": k.source,
                    "createdAt": k.created_at, "updatedAt": k.updated_at,
                }))
                .collect();
            let experiences: Vec<Value> = service
                .list_experiences(None, 50)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|e| json!({
                    "id": e.id, "title": e.title, "rule": e.rule, "status": e.status.as_str(),
                    "occurrences": e.occurrences, "confidence": e.confidence, "createdAt": e.created_at,
                }))
                .collect();
            Ok(json!({"items": items, "experiences": experiences}).to_string())
        }
        "/knowledge_add" => {
            let title = params.get("title").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
            let content = params.get("content").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
            if title.is_empty() || content.is_empty() {
                return Err("标题和内容不能为空".into());
            }
            let kind = params.get("kind").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("fact");
            let project_id = params.get("project_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            let forge = forge_for(&data_dir)?;
            let item = forge
                .knowledge()
                .add_knowledge(project_id, kind, title, content, Some("ui"))
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "item": {
                    "id": item.id, "projectId": item.project_id, "kind": item.kind,
                    "title": item.title, "content": item.content, "source": item.source,
                    "createdAt": item.created_at, "updatedAt": item.updated_at,
                }
            })
            .to_string())
        }
        other if other.starts_with("/fabric/") || other.starts_with("/graph/") || other.starts_with("/evolution/") || other.starts_with("/lab/") => {
            engineering::handle(other, &params, &data_dir)
        }
        other => Err(format!("unknown route: {other}")),
    }
}

fn start_run(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
    let raw_prompt = params.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let incoming = attachments::parse_attachments(params.get("attachments"))?;
    if raw_prompt.is_empty() && incoming.is_empty() {
        return Err("prompt is empty".into());
    }
    let prompt = if raw_prompt.is_empty() { "请查看并处理我上传的附件。".to_string() } else { raw_prompt };
    let model = params.get("model").and_then(|m| {
        let provider = m.get("provider")?.as_str()?.to_string();
        let id = m.get("id")?.as_str()?.to_string();
        Some((provider, id))
    });
    let forge = forge_for(data_dir)?;
    let project = forge.projects.open_project(&workspace).map_err(|e| e.to_string())?;
    let mut run = forge
        .runs
        .create_run(&project.id, &prompt, ExecutionStrategy::Focused, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    let staged = match attachments::stage_attachments(data_dir, &run_id, &incoming) {
        Ok(staged) => staged,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
    };
    let model_prompt = format!("{prompt}{}", staged.suffix);
    let thread_id = params
        .get("threadId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| run_id.clone());
    let session_id = format!("session-{thread_id}");
    let session_dir = data_dir.join("sessions").join(&session_id);
    let restore = has_session_files(&session_dir);
    {
        let mut map = live_map().lock().map_err(|e| e.to_string())?;
        if map.len() > 120 {
            let mut finished: Vec<(String, i64)> = map
                .iter()
                .filter(|(_, l)| !l.running)
                .map(|(id, l)| (id.clone(), l.started_at))
                .collect();
            finished.sort_by_key(|(_, started)| *started);
            for (id, _) in finished.into_iter().take(map.len().saturating_sub(100)) {
                map.remove(&id);
            }
        }
        map.insert(run_id.clone(), LiveRun::new(session_id.clone(), thread_id.clone()));
    }
    let data_dir_c = data_dir.to_path_buf();
    let workspace_c = PathBuf::from(workspace);
    let prompt_c = prompt;
    let model_prompt_c = model_prompt;
    let images_c = staged.images;
    let attachment_meta_c = staged.meta;
    let run_id_c = run_id.clone();
    let project_id_c = project.id.to_string();
    let thread_id_c = thread_id.clone();
    let session_id_c = session_id.clone();
    tokio_rt().spawn(async move {
        run_agent_background(
            data_dir_c,
            project_id_c,
            run_id_c,
            thread_id_c,
            session_id_c,
            workspace_c,
            prompt_c,
            model_prompt_c,
            model,
            restore,
            images_c,
            attachment_meta_c,
        )
        .await;
    });
    Ok(json!({"runId": run_id, "threadId": thread_id, "sessionId": session_id}).to_string())
}

async fn run_agent_background(
    data_dir: PathBuf,
    project_id: String,
    run_id: String,
    thread_id: String,
    session_id: String,
    workspace: PathBuf,
    prompt: String,
    model_prompt: String,
    model: Option<(String, String)>,
    restore: bool,
    images: Vec<PromptImage>,
    attachment_meta: Vec<Value>,
) {
    let result: Result<RunStatus, String> = async {
        let forge = forge_for(&data_dir)?;
        let policy = match load_ui_settings(&data_dir).approval_policy.as_deref() {
            Some("readonly") => WritePolicy::Deny,
            Some("ask") => WritePolicy::Ask(Arc::new(UiApprovalGate { run_id: run_id.clone(), task_id: None })),
            _ => WritePolicy::Allow,
        };
        let gateway = Arc::new(
            ToolGateway::new(&workspace, policy)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(forge_domain::RunId::from(run_id.as_str()))),
        );
        tool_router().register(&session_id, gateway);
        let runtime = shared_runtime().await?;
        let invocation_id = format!("invocation-{run_id}");
        let registry = SkillRegistry::load_dir(&resources_dir().join("skills")).unwrap_or_default();
        let mut items = vec![
            ContextItem::new(
                "base-instructions",
                "instruction",
                "You are Forge's coding agent. Read files before editing; read_file returns a `[metadata]` JSON line whose `sha256` field (BLAKE3, whole file) must be passed verbatim as expected_hash to edit_file/write_file. Never compute hashes externally. Never modify source files through run_command (no python/sed heredocs, redirection or tee): always use edit_file/write_file so write scope, conflict checks and the edit journal apply. Stay inside the workspace. Be efficient: search first and read only relevant line ranges with read_file offset/limit; implement the change and run tests instead of reading unrelated files. Do not stop until the requested task is complete. Keep answers concise.",
                100, 1.0, true,
            ),
            ContextItem::new("objective", "objective", prompt.clone(), 90, 1.0, true),
        ];
        for skill in registry.select_for_phase("implement").into_iter().take(2) {
            items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 70, 0.9, false));
        }
        let knowledge = forge.knowledge();
        if let Ok((fragment, ids)) = knowledge.context_fragment_with_ids(Some(project_id.as_str()), 6) {
            if !fragment.trim().is_empty() {
                items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 55, 0.75, false));
            }
            if let Err(err) = knowledge.record_applied_experiences(&run_id, Some(&project_id), &ids) {
                eprintln!("[evolve] failed to record applied experiences: {err}");
            }
        }
        let system_prompt = assemble_context(items, 6000).map(|a| a.text).unwrap_or_else(|_| "You are Forge's coding agent.".into());
        let session_dir = data_dir.join("sessions").join(&session_id);
        let created = runtime
            .create_session(SessionCreateParams {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt,
                model: model.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
                skills: vec![],
                tools: TOOL_NAMES.iter().map(|s| s.to_string()).collect(),
                persistence: Some(SessionPersistence {
                    mode: "persistent".into(),
                    directory: Some(session_dir.to_string_lossy().into_owned()),
                    restore,
                }),
            })
            .await
            .map_err(|e| e.to_string())?;
        let model_label = created.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_default();
        update_live(&run_id, |l| {
            l.model = model_label.clone();
            l.status = if model_label.is_empty() { "正在调用模型".into() } else { format!("正在调用模型 {model_label}") };
        });

        let mut rx = runtime.subscribe();
        let accepted = runtime
            .prompt_with_images(&session_id, &invocation_id, &model_prompt, images)
            .await
            .map_err(|e| e.to_string())?;
        if !accepted.accepted {
            return Err("runtime rejected prompt".into());
        }
        let mut outcome = RunStatus::Completed;
        let mut error_msg: Option<String> = None;
        loop {
            if is_cancelled(&run_id) {
                let _ = runtime.abort(&session_id).await;
                outcome = RunStatus::Cancelled;
                break;
            }
            let event = match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
                Err(_) => continue,
                Ok(Ok(e)) => e,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                    error_msg = Some("runtime event stream closed".into());
                    outcome = RunStatus::Failed;
                    break;
                }
            };
            let params = &event.params;
            if event_field(params, "sessionId") != session_id || event_field(params, "invocationId") != invocation_id {
                continue;
            }
            match event.method.as_str() {
                "agent.textDelta" => {
                    let text = event_field(params, "text").to_string();
                    update_live(&run_id, |l| l.text.push_str(&text));
                }
                "agent.toolStarted" => {
                    let id = event_field(params, "toolCallId").to_string();
                    let name = event_field(params, "name").to_string();
                    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                    let arg = summarize_args(&name, &args);
                    update_live(&run_id, |l| {
                        l.tools.push(LiveTool {
                            id,
                            name: name.clone(),
                            arg,
                            state: "running".into(),
                            duration_ms: 0,
                            started_at_ms: now_ms(),
                        });
                        l.status = format!("正在执行工具 {name}");
                    });
                }
                "agent.toolFinished" => {
                    let id = event_field(params, "toolCallId").to_string();
                    let name = event_field(params, "name").to_string();
                    let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                    let now = now_ms();
                    update_live(&run_id, |l| {
                        let idx = l
                            .tools
                            .iter()
                            .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                            .or_else(|| l.tools.iter().rposition(|t| t.state == "running"));
                        if let Some(idx) = idx {
                            let started = l.tools[idx].started_at_ms;
                            l.tools[idx].state = if ok { "done" } else { "failed" }.into();
                            l.tools[idx].duration_ms = (now - started).max(0) as u64;
                        }
                        l.status = "模型正在处理…".into();
                    });
                }
                "agent.usage" => {
                    update_live(&run_id, |l| accumulate_usage(&mut l.usage, params));
                }
                "agent.completed" => break,
                "agent.aborted" => {
                    outcome = RunStatus::Cancelled;
                    break;
                }
                "agent.failed" => {
                    error_msg = Some(event_field(params, "error").to_string());
                    outcome = RunStatus::Failed;
                    break;
                }
                _ => {}
            }
        }
        let _ = runtime.close_session(&session_id).await;
        if let Some(err) = &error_msg {
            update_live(&run_id, |l| l.error = Some(err.clone()));
        }
        Ok(outcome)
    }
    .await;

    tool_router().unregister(&session_id);
    release_approvals_for_run(&run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(&run_id);
    }

    let status_label = match &result {
        Ok(RunStatus::Completed) => "已完成".to_string(),
        Ok(RunStatus::Cancelled) => "已取消".to_string(),
        Ok(other) => other.as_str().to_string(),
        Err(err) => format!("失败: {err}"),
    };
    let (snapshot_text, snapshot_usage, snapshot_model, snapshot_error) = live_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&run_id).cloned())
        .map(|l| (l.text, l.usage, l.model, l.error.or_else(|| result.as_ref().err().cloned())))
        .unwrap_or_else(|| (String::new(), TokenUsage::default(), String::new(), result.as_ref().err().cloned()));
    let duration_ms = live_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&run_id).map(|l| (now_ms() - l.started_at).max(0)))
        .unwrap_or(0);

    update_live(&run_id, |l| {
        l.running = false;
        l.status = status_label.clone();
        l.finished_at = Some(now_ms());
        l.pending_approval = None;
        if let Err(err) = &result {
            l.error = Some(err.clone());
            l.text.push_str(&format!("\n错误: {err}"));
        }
    });

    if let Ok(forge) = forge_for(&data_dir) {
        let payload = json!({
            "text": snapshot_text,
            "sessionId": session_id,
            "threadId": thread_id,
            "model": snapshot_model,
            "usage": snapshot_usage.json(),
            "durationMs": duration_ms,
            "error": snapshot_error,
            "attachments": attachment_meta,
        });
        let _ = forge.storage.append_event(NewEvent {
            project_id: Some(project_id.clone()),
            run_id: Some(run_id.clone()),
            task_id: None,
            attempt_id: None,
            event_type: "agent.transcript".into(),
            payload_json: payload.to_string(),
        });
        if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
            let final_status = match &result {
                Ok(status) => *status,
                Err(_) => RunStatus::Failed,
            };
            let _ = forge.runs.transition(&mut run, final_status);
        }
        let _ = forge.knowledge().complete_evolution(&run_id);
    }
}

fn list_runs_json(forge: &Forge) -> Result<Vec<Value>, String> {
    let projects = forge.projects.list().map_err(|e| e.to_string())?;
    let mut runs = Vec::new();
    for project in projects {
        for run in forge.runs.list_runs(Some(project.id.as_str()), 100).map_err(|e| e.to_string())? {
            runs.push(json!({
                "id": run.id, "projectId": project.id, "project": project.name, "status": run.status.as_str(),
                "strategy": run.strategy.as_str(), "request": run.request,
                "createdAt": run.created_at,
            }));
        }
    }
    runs.sort_by(|a, b| b["createdAt"].as_i64().unwrap_or(0).cmp(&a["createdAt"].as_i64().unwrap_or(0)));
    runs.truncate(100);
    Ok(runs)
}

fn events_json(forge: &Forge, run_id: &str) -> Result<String, String> {
    let events = forge.runs.events(run_id, 0, 500).map_err(|e| e.to_string())?;
    let report = build_run_report(&forge.storage, run_id).ok();
    let calls = forge.storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let run = forge.storage.get_run(run_id).map_err(|e| e.to_string())?;
    let verification_raw = forge.storage.list_verification_results(run_id).map_err(|e| e.to_string())?;
    let plan_raw = forge.storage.latest_plan_revision(run_id).ok().flatten();

    let mut transcript = String::new();
    let mut transcript_error: Option<String> = None;
    let mut usage: Option<Value> = None;
    let mut model = String::new();
    let mut thread_id: Option<String> = None;
    let mut attachments: Vec<Value> = Vec::new();
    for event in &events {
        if event.event_type == "agent.transcript" {
            if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                if let Some(t) = v.get("text").and_then(|x| x.as_str()) {
                    transcript = t.to_string();
                }
                if let Some(s) = v.get("sessionId").and_then(|x| x.as_str()) {
                    if let Some(rest) = s.strip_prefix("session-") {
                        thread_id = Some(rest.to_string());
                    }
                }
                if let Some(u) = v.get("usage") {
                    usage = Some(u.clone());
                }
                if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
                    model = m.to_string();
                }
                if let Some(arr) = v.get("attachments").and_then(|x| x.as_array()) {
                    attachments = arr.clone();
                }
                transcript_error = v.get("error").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
            }
        }
    }

    let mut files: Vec<Value> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    for call in &calls {
        let args: Value = serde_json::from_str(&call.arguments_json).unwrap_or(Value::Null);
        let result: Value = serde_json::from_str(&call.result_json).unwrap_or(Value::Null);
        let output = result
            .get("content")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        let diff = result
            .get("metadata")
            .and_then(|m| m.get("diff"))
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string();
        let meta_path = result
            .get("metadata")
            .and_then(|m| m.get("path"))
            .and_then(|p| p.as_str())
            .map(str::to_string);
        let arg_path = args.get("path").and_then(|p| p.as_str()).map(str::to_string);
        let path = meta_path.clone().or(arg_path);
        let error = result
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        if call.success && matches!(call.name.as_str(), "write_file" | "edit_file") {
            if let Some(path) = &path {
                if seen_files.insert(path.clone()) {
                    files.push(json!({"path": path, "tool": call.name}));
                }
            }
        }
        tool_calls.push(json!({
            "id": call.id,
            "name": call.name,
            "argSummary": summarize_args(&call.name, &args),
            "args": args,
            "success": call.success,
            "durationMs": call.duration_ms,
            "createdAt": call.created_at,
            "output": truncate_chars(&output, 1500),
            "diff": truncate_chars(&diff, 4000),
            "path": path,
            "error": error,
        }));
    }

    let verification: Vec<Value> = verification_raw
        .iter()
        .map(|(outcome, level, result_json)| {
            let parsed: Value = serde_json::from_str(result_json).unwrap_or(Value::Null);
            json!({"outcome": outcome, "level": level, "result": parsed})
        })
        .collect();

    let plan = plan_raw.map(|(rev, json_text)| {
        let parsed: Value = serde_json::from_str(&json_text).unwrap_or(Value::Null);
        json!({"revision": rev, "plan": parsed})
    });

    let run_json = match run {
        Some(r) => json!({
            "id": r.id, "projectId": r.project_id, "request": r.request,
            "status": r.status.as_str(), "strategy": r.strategy.as_str(),
            "createdAt": r.created_at, "updatedAt": r.updated_at,
            "transcript": transcript,
            "transcriptError": transcript_error,
            "usage": usage,
            "model": model,
            "threadId": thread_id.clone(),
        }),
        None => Value::Null,
    };
    let team_value = team::team_detail_json(forge, run_id, &events, &verification);
    let event_list: Vec<Value> = events
        .iter()
        .map(|e| json!({"seq": e.seq, "type": e.event_type, "createdAt": e.created_at}))
        .collect();
    Ok(json!({
        "run": run_json,
        "events": event_list,
        "report": report,
        "toolCalls": tool_calls,
        "files": files,
        "verification": verification,
        "plan": plan,
        "team": team_value,
        "attachments": attachments,
        "transcript": transcript,
        "threadId": thread_id,
        "usage": usage,
        "model": model,
    })
    .to_string())
}

fn verify(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
    let level_raw = params.get("level").and_then(|v| v.as_str()).unwrap_or("L2");
    let level = VerificationLevel::parse(level_raw).ok_or(format!("invalid level: {level_raw}"))?;
    let run_id = params.get("run_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let forge = forge_for(data_dir)?;
    let root = PathBuf::from(&workspace);
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let mut changed: Vec<String> = Vec::new();
    if !run_id.is_empty() {
        if let Ok(calls) = forge.storage.list_tool_calls(&run_id) {
            for call in calls {
                if call.success && matches!(call.name.as_str(), "write_file" | "edit_file") {
                    if let Ok(v) = serde_json::from_str::<Value>(&call.arguments_json) {
                        if let Some(p) = v.get("path").and_then(|p| p.as_str()) {
                            if !changed.iter().any(|c| c == p) {
                                changed.push(p.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    let plan = forge.verification.plan(&root, level, &changed).map_err(|e| e.to_string())?;
    let forge_c = forge.clone();
    let root_c = root.clone();
    let pid = project.id.to_string();
    let rid = run_id.clone();
    let level_label = plan.level.as_str().to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    tokio_rt().spawn(async move {
        let outcome = forge_c.verification.execute(&root_c, &plan, Some(&pid), Some(&rid)).await;
        let msg = match outcome {
            Ok(result) => serde_json::to_value(&result).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.send(msg);
    });
    let result = rx.recv().map_err(|e| e.to_string())??;
    Ok(json!({"ok": true, "level": level_label, "result": result}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_tool_arguments_for_rows() {
        assert_eq!(summarize_args("read_file", &json!({"path": "src/lib.rs"})), "src/lib.rs");
        assert_eq!(
            summarize_args("edit_file", &json!({"path": "src/lib.rs", "edits": [{"old_text":"a","new_text":"b"}]})),
            "src/lib.rs · 1 edit"
        );
        assert_eq!(summarize_args("edit_file", &json!({"path": "a.rs", "edits": [{}, {}]})), "a.rs · 2 edits");
        assert_eq!(summarize_args("search_code", &json!({"query": "fn main", "path": "src"})), "\"fn main\" src");
        assert_eq!(summarize_args("list_files", &json!({})), ".");
        assert_eq!(summarize_args("run_command", &json!({"program": "cargo", "args": ["test"]})), "cargo test");
    }

    #[test]
    fn icon_markup_draws_with_current_color() {
        let folder = icon_markup("folder");
        assert!(folder.starts_with("<svg"));
        assert!(folder.contains("stroke=\"currentColor\""));
        assert!(folder.contains("<path"));
        assert!(icon_markup("does-not-exist").contains("<circle"));
    }

    #[test]
    fn ui_settings_round_trip() {
        let dir = std::env::temp_dir().join(format!("forge-ui-settings-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = UiSettings {
            model: Some("magpie::anyrouter/claude-opus-5-5[1M]".into()),
            project_id: Some("project-1".into()),
            approval_policy: Some("ask".into()),
            theme: Some("dark".into()),
            team_max_agents: Some(4),
            team_verify_level: Some("L2".into()),
        };
        save_ui_settings(&dir, &settings).unwrap();
        let loaded = load_ui_settings(&dir);
        assert_eq!(loaded.model.as_deref(), Some("magpie::anyrouter/claude-opus-5-5[1M]"));
        assert_eq!(loaded.project_id.as_deref(), Some("project-1"));
        assert_eq!(loaded.approval_policy.as_deref(), Some("ask"));
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.team_max_agents, Some(4));
        assert_eq!(loaded.team_verify_level.as_deref(), Some("L2"));
        let json = settings_json(&loaded);
        assert_eq!(json["model"], "magpie::anyrouter/claude-opus-5-5[1M]");
        assert_eq!(json["approvalPolicy"], "ask");
        assert_eq!(json["teamMaxAgents"], 4);
        assert_eq!(json["teamVerifyLevel"], "L2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn approval_gate_waits_for_user_decision() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let run_id = format!("approval-test-{}", now_ms());
            let gate = UiApprovalGate { run_id: run_id.clone(), task_id: None };
            let req = ApprovalRequest {
                tool: "write_file".into(),
                path: Some("src/main.rs".into()),
                summary: "write src/main.rs".into(),
                run_id: Some(run_id.clone()),
            };
            let handle = tokio::spawn(async move { gate.approve(&req).await });
            let mut id = None;
            for _ in 0..100 {
                if let Ok(map) = pending_approvals().lock() {
                    if let Some((key, _)) = map.iter().find(|(_, entry)| entry.run_id == run_id) {
                        id = Some(key.clone());
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let id = id.expect("pending approval registered");
            let entry = pending_approvals().lock().unwrap().remove(&id).unwrap();
            entry.sender.send(true).unwrap();
            assert!(handle.await.unwrap());
        });
    }
}
