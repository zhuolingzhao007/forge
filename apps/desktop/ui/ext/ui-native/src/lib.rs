//! Forge native bridge: exposes a single JSON request interface to the TSX UI,
//! keeping all agent execution, tools and persistence in Rust.

use async_trait::async_trait;
use forge_application::{default_data_dir, Forge};
use forge_context::{assemble_context, ContextItem, SkillRegistry};
use forge_domain::{ExecutionStrategy, RiskLevel, RunStatus};
use forge_observability::build_run_report;
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult};
use forge_runtime::{PiRuntime, RuntimeOptions, ToolHandler};
use forge_tools::{ToolGateway, WritePolicy, TOOL_NAMES};
use nsh_core::prelude::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[native_module("ui-native")]
fn native(registry: &mut Registry) {
    registry.module::<ForgeApi>();
}

#[derive(Clone)]
struct LiveRun {
    running: bool,
    status: String,
    transcript: String,
}

fn cancel_set() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn is_cancelled(run_id: &str) -> bool {
    cancel_set().lock().map(|set| set.contains(run_id)).unwrap_or(false)
}

fn live_map() -> &'static Mutex<HashMap<String, LiveRun>> {
    static MAP: OnceLock<Mutex<HashMap<String, LiveRun>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn crate_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("FORGE_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate_root().join("runtime/pi"))
}

fn resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate_root().join("resources"))
}

fn update_live(run_id: &str, f: impl FnOnce(&mut LiveRun)) {
    if let Ok(mut map) = live_map().lock() {
        if let Some(live) = map.get_mut(run_id) {
            f(live);
        }
    }
}

struct SharedGateway(Arc<ToolGateway>);

#[async_trait]
impl ToolHandler for SharedGateway {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        self.0.execute(params).await
    }
}

fn event_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

/// Forge backend API. Every route takes and returns JSON via `request`.
#[module]
pub struct ForgeApi;

#[module]
impl ForgeApi {
    /// Dispatch a Forge route (`/bootstrap`, `/pick_project`, `/open_project`, `/run`, `/live`, `/events`).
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
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let projects: Vec<Value> = forge
                .projects
                .list()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|p| json!({"id": p.id, "name": p.name, "root": p.root, "updatedAt": p.updated_at}))
                .collect();
            let runs = list_runs_json(&forge)?;
            let models = load_models();
            Ok(json!({
                "dataDir": data_dir,
                "projects": projects,
                "runs": runs,
                "models": models,
                "live": live_json(),
            })
            .to_string())
        }
        "/open_project" => {
            let path = params.get("path").and_then(|v| v.as_str()).ok_or("missing path")?;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let project = forge.projects.open_project(path).map_err(|e| e.to_string())?;
            Ok(json!({"id": project.id, "name": project.name, "root": project.root}).to_string())
        }
        "/run" => {
            let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
            let prompt = params.get("prompt").and_then(|v| v.as_str()).ok_or("missing prompt")?.to_string();
            let model = params.get("model").and_then(|m| {
                let provider = m.get("provider")?.as_str()?.to_string();
                let id = m.get("id")?.as_str()?.to_string();
                Some((provider, id))
            });
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let project = forge.projects.open_project(&workspace).map_err(|e| e.to_string())?;
            let mut run = forge
                .runs
                .create_run(&project.id, &prompt, ExecutionStrategy::Focused, RiskLevel::Low, None)
                .map_err(|e| e.to_string())?;
            forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
            let run_id = run.id.to_string();
            live_map().lock().unwrap().insert(
                run_id.clone(),
                LiveRun { running: true, status: "正在启动 Agent…".into(), transcript: String::new() },
            );
            let data_dir_c = data_dir.clone();
            let workspace_c = workspace.clone();
            let prompt_c = prompt.clone();
            let run_id_c = run_id.clone();
            let project_id_c = project.id.to_string();
            std::thread::spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(err) => {
                        update_live(&run_id_c, |l| { l.running = false; l.status = format!("runtime init failed: {err}"); });
                        return;
                    }
                };
                rt.block_on(run_agent_background(data_dir_c, project_id_c, run_id_c, PathBuf::from(workspace_c), prompt_c, model));
            });
            Ok(json!({"runId": run_id}).to_string())
        }
        "/live" => Ok(json!({"runs": live_json()}).to_string()),
        "/cancel" => {
            let run_id = params.get("run_id").and_then(|v| v.as_str()).ok_or("missing run_id")?;
            cancel_set().lock().map_err(|e| e.to_string())?.insert(run_id.to_string());
            Ok(json!({"ok": true}).to_string())
        }
        "/events" => {
            let run_id = params.get("run_id").and_then(|v| v.as_str()).ok_or("missing run_id")?;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let events = forge.runs.events(run_id, 0, 200).map_err(|e| e.to_string())?;
            let event_list: Vec<Value> = events
                .into_iter()
                .map(|e| json!({"seq": e.seq, "type": e.event_type, "createdAt": e.created_at}))
                .collect();
            let report = build_run_report(&forge.storage, run_id).ok();
            let calls = forge.storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
            let mut files: Vec<Value> = Vec::new();
            for call in calls {
                if matches!(call.name.as_str(), "write_file" | "edit_file") && call.success {
                    if let Ok(v) = serde_json::from_str::<Value>(&call.arguments_json) {
                        if let Some(path) = v.get("path").and_then(|p| p.as_str()) {
                            files.push(json!({"path": path, "tool": call.name}));
                        }
                    }
                }
            }
            let run = forge.storage.get_run(run_id).map_err(|e| e.to_string())?;
            Ok(json!({"events": event_list, "report": report, "files": files, "run": run.map(|r| json!({"status": r.status.as_str(), "strategy": r.strategy.as_str()}))}).to_string())
        }
        other => Err(format!("unknown route: {other}")),
    }
}

fn live_json() -> Value {
    let map = live_map().lock().unwrap();
    let obj: serde_json::Map<String, Value> = map
        .iter()
        .map(|(id, l)| (id.clone(), json!({"running": l.running, "status": l.status, "transcript": l.transcript})))
        .collect();
    Value::Object(obj)
}

fn list_runs_json(forge: &Forge) -> Result<Vec<Value>, String> {
    let projects = forge.projects.list().map_err(|e| e.to_string())?;
    let mut runs = Vec::new();
    for project in projects {
        for run in forge.runs.list_runs(Some(project.id.as_str()), 50).map_err(|e| e.to_string())? {
            runs.push(json!({
                "id": run.id, "project": project.name, "status": run.status.as_str(),
                "strategy": run.strategy.as_str(), "request": run.request,
                "createdAt": run.created_at,
            }));
        }
    }
    runs.sort_by(|a, b| b["createdAt"].as_i64().unwrap_or(0).cmp(&a["createdAt"].as_i64().unwrap_or(0)));
    runs.truncate(50);
    Ok(runs)
}

fn load_models() -> Vec<Value> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let Ok(text) = std::fs::read_to_string(home.join(".pi/agent/models.json")) else { return Vec::new(); };
    let Ok(value) = serde_json::from_str::<Value>(&text) else { return Vec::new(); };
    let mut out = Vec::new();
    if let Some(providers) = value.get("providers").and_then(|p| p.as_object()) {
        for (provider, cfg) in providers {
            if let Some(models) = cfg.get("models").and_then(|m| m.as_array()) {
                for model in models {
                    if let Some(id) = model.get("id").and_then(|v| v.as_str()) {
                        out.push(json!({"provider": provider, "id": id}));
                    }
                }
            }
        }
    }
    out.truncate(80);
    out
}

async fn run_agent_background(
    data_dir: PathBuf,
    project_id: String,
    run_id: String,
    workspace: PathBuf,
    prompt: String,
    model: Option<(String, String)>,
) {
    let result: Result<RunStatus, String> = async {
        let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
        let gateway = Arc::new(
            ToolGateway::new(&workspace, WritePolicy::Allow)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(forge_domain::RunId::from(run_id.as_str()))),
        );
        let runtime = Arc::new(
            PiRuntime::new(RuntimeOptions {
                runtime_dir: runtime_dir(),
                tool_handler: Arc::new(SharedGateway(gateway)),
                stderr_prefix: "pi".into(),
            })
            .map_err(|e| e.to_string())?,
        );
        runtime.initialize(env!("CARGO_PKG_VERSION")).await.map_err(|e| e.to_string())?;
        let session_id = format!("session-{}", run_id);
        let invocation_id = format!("invocation-{}", run_id);
        let registry = SkillRegistry::load_dir(&resources_dir().join("skills")).unwrap_or_default();
        let mut items = vec![
            ContextItem::new(
                "base-instructions",
                "instruction",
                "You are Forge's coding agent. Read files before editing; pass the sha256 from read_file as expected_hash. Stay inside the workspace. Keep answers concise.",
                100, 1.0, true,
            ),
            ContextItem::new("objective", "objective", prompt.clone(), 90, 1.0, true),
        ];
        for skill in registry.select_for_phase("implement").into_iter().take(2) {
            items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 70, 0.9, false));
        }
        if let Ok(fragment) = forge.knowledge().context_fragment(Some(project_id.as_str()), 6) {
            if !fragment.trim().is_empty() {
                items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 55, 0.75, false));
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
                    restore: false,
                }),
            })
            .await
            .map_err(|e| e.to_string())?;
        let model_label = created.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_default();
        update_live(&run_id, |l| l.status = format!("正在调用模型 {model_label}"));

        let mut rx = runtime.subscribe();
        let accepted = runtime.prompt(&session_id, &invocation_id, &prompt).await.map_err(|e| e.to_string())?;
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
                    update_live(&run_id, |l| l.transcript.push_str(&text));
                }
                "agent.toolStarted" => {
                    let name = event_field(params, "name").to_string();
                    update_live(&run_id, |l| {
                        l.transcript.push_str(&format!("\n\x1b[2m· 调用 {name}\x1b[0m\n"));
                        l.status = format!("正在执行工具 {name}");
                    });
                }
                "agent.toolFinished" => {
                    let name = event_field(params, "name").to_string();
                    let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                    update_live(&run_id, |l| l.transcript.push_str(&format!("· {name} {}\n", if ok { "完成" } else { "失败" })));
                }
                "agent.completed" => break,
                "agent.aborted" => { outcome = RunStatus::Cancelled; break; }
                "agent.failed" => {
                    error_msg = Some(event_field(params, "error").to_string());
                    outcome = RunStatus::Failed;
                    break;
                }
                _ => {}
            }
        }
        let _ = runtime.close_session(&session_id).await;
        runtime.stop().await;
        let _ = error_msg;
        Ok(outcome)
    }
    .await;

    let status_label = match &result {
        Ok(RunStatus::Completed) => "已完成".to_string(),
        Ok(RunStatus::Cancelled) => "已取消".to_string(),
        Ok(other) => other.as_str().to_string(),
        Err(err) => format!("失败: {err}"),
    };
    update_live(&run_id, |l| {
        l.running = false;
        l.status = status_label.clone();
        if let Err(err) = &result {
            l.transcript.push_str(&format!("\n错误: {err}\n"));
        }
    });
    if let Ok(forge) = Forge::open(&data_dir) {
        if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
            let final_status = match result {
                Ok(status) => status,
                Err(_) => RunStatus::Failed,
            };
            let _ = forge.runs.transition(&mut run, final_status);
        }
    }
}
