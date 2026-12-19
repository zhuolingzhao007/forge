use async_trait::async_trait;
use forge_application::{default_data_dir, Forge};
use forge_context::{assemble_context, ContextItem, SkillRegistry};
use forge_domain::{ExecutionStrategy, RiskLevel, RunStatus};
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult};
use forge_runtime::{PiRuntime, RuntimeOptions, ToolHandler};
use forge_tools::{ToolGateway, WritePolicy, TOOL_NAMES};
use nsh_base::{input, theme};
use nsh_core::file_dialog::OpenDialog;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[native_module("ui/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[derive(Clone, PartialEq)]
struct RunRow {
    id: String,
    status: String,
    strategy: String,
    request: String,
    created_at: i64,
    project: String,
}

fn load_runs(dir: &Path) -> Result<Vec<RunRow>, String> {
    let forge = Forge::open(dir).map_err(|e| e.to_string())?;
    let projects = forge.projects.list().map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for project in projects {
        let runs = forge.runs.list_runs(Some(project.id.as_str()), 50).map_err(|e| e.to_string())?;
        for run in runs {
            rows.push(RunRow {
                id: run.id.to_string(),
                status: run.status.as_str().to_string(),
                strategy: run.strategy.as_str().to_string(),
                request: run.request,
                created_at: run.created_at,
                project: project.name.clone(),
            });
        }
    }
    rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    rows.truncate(50);
    Ok(rows)
}

fn load_events(dir: &Path, run_id: &str) -> Result<Vec<String>, String> {
    let forge = Forge::open(dir).map_err(|e| e.to_string())?;
    let events = forge.runs.events(run_id, 0, 100).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Ok(report) = forge_observability::build_run_report(&forge.storage, run_id) {
        out.push(format!(
            "耗时 {}ms · 工具调用 {} · 修改 {} · 冲突 {} · 验证 {:?}",
            report.wall_time_ms, report.tool_calls, report.files_changed, report.edit_conflicts,
            report.verification_outcomes
        ));
    }
    out.extend(events.into_iter().map(|e| format!("#{} {}", e.seq, e.event_type)));
    Ok(out)
}

fn load_models() -> Vec<(String, String)> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let path = home.join(".pi/agent/models.json");
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new(); };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new(); };
    let mut out = Vec::new();
    if let Some(providers) = value.get("providers").and_then(|p| p.as_object()) {
        for (provider, cfg) in providers {
            if let Some(models) = cfg.get("models").and_then(|m| m.as_array()) {
                for model in models {
                    if let Some(id) = model.get("id").and_then(|v| v.as_str()) {
                        out.push((provider.clone(), id.to_string()));
                    }
                }
            }
        }
    }
    out.truncate(60);
    out
}

fn default_runtime_dir() -> PathBuf {
    std::env::var_os("FORGE_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../runtime/pi")
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from("runtime/pi"))
        })
}

struct SharedGateway(Arc<ToolGateway>);

#[async_trait]
impl ToolHandler for SharedGateway {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        self.0.execute(params).await
    }
}

fn event_field<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

async fn execute_agent(
    data_dir: PathBuf,
    workspace: PathBuf,
    prompt: String,
    model_choice: Option<(String, String)>,
    status: Signal<String>,
    transcript: Signal<String>,
    busy: Signal<bool>,
    runs: Signal<Vec<RunRow>>,
    selected: Signal<usize>,
    events: Signal<Vec<String>>,
) {
    let result: Result<String, String> = async {
        let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
        let project = forge.projects.open_project(&workspace).map_err(|e| e.to_string())?;
        let mut run = forge
            .runs
            .create_run(&project.id, &prompt, ExecutionStrategy::Focused, RiskLevel::Low, None)
            .map_err(|e| e.to_string())?;
        forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;

        let gateway = Arc::new(
            ToolGateway::new(&workspace, WritePolicy::Allow)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(run.id.clone())),
        );
        let runtime = Arc::new(
            PiRuntime::new(RuntimeOptions {
                runtime_dir: default_runtime_dir(),
                tool_handler: Arc::new(SharedGateway(gateway)),
                stderr_prefix: "pi".into(),
            })
            .map_err(|e| e.to_string())?,
        );
        runtime.initialize(env!("CARGO_PKG_VERSION")).await.map_err(|e| e.to_string())?;

        let session_id = format!("session-{}", run.id);
        let invocation_id = format!("invocation-{}", run.id);
        let registry = SkillRegistry::load_dir(&default_resources_dir().join("skills")).unwrap_or_default();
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
        if let Ok(fragment) = forge.knowledge().context_fragment(Some(project.id.as_str()), 6) {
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
                model: model_choice.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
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
        status.set(format!("正在执行 · {}", model_label));

        let mut rx = runtime.subscribe();
        let accepted = runtime.prompt(&session_id, &invocation_id, &prompt).await.map_err(|e| e.to_string())?;
        if !accepted.accepted {
            return Err("runtime rejected prompt".into());
        }
        let mut outcome = RunStatus::Completed;
        let mut error_msg: Option<String> = None;
        loop {
            let event = match rx.recv().await {
                Ok(e) => e,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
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
                    transcript.update(move |t| t.push_str(&text));
                }
                "agent.toolStarted" => {
                    let name = event_field(params, "name").to_string();
                    transcript.update(move |t| t.push_str(&format!("\n· 调用 {name}\n")));
                }
                "agent.toolFinished" => {
                    let name = event_field(params, "name").to_string();
                    let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                    let line = format!("\n· {name} {}\n", if ok { "完成" } else { "失败" });
                    transcript.update(move |t| t.push_str(&line));
                }
                "agent.completed" => break,
                "agent.aborted" => {
                    outcome = RunStatus::Cancelled;
                    break;
                }
                "agent.failed" => {
                    let err = event_field(params, "error").to_string();
                    error_msg = Some(err);
                    outcome = RunStatus::Failed;
                    break;
                }
                _ => {}
            }
        }
        let _ = runtime.close_session(&session_id).await;
        runtime.stop().await;
        // run object status is local; persist transition
        let mut latest = run.clone();
        let _ = forge.runs.transition(&mut latest, outcome);
        run.status = latest.status;
        let _ = error_msg;
        Ok(run.id.to_string())
    }
    .await;

    match result {
        Ok(run_id) => {
            status.set(format!("运行 {} 完成", run_id.chars().take(8).collect::<String>()));
            if let Ok(rows) = load_runs(&data_dir) {
                runs.set(rows);
                selected.set(0);
                if let Some(first) = runs.get().first() {
                    if let Ok(ev) = load_events(&data_dir, &first.id) {
                        events.set(ev);
                    }
                }
            }
        }
        Err(err) => status.set(format!("失败: {err}")),
    }
    busy.set(false);
}

fn default_resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../resources")
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from("resources"))
        })
}

#[component]
pub fn App() -> impl IntoElement {
    let data_dir = default_data_dir();
    let initial_runs = load_runs(&data_dir).unwrap_or_default();
    let initial_events = initial_runs
        .first()
        .and_then(|r| load_events(&data_dir, &r.id).ok())
        .unwrap_or_default();
    let initial_project = Forge::open(&data_dir)
        .ok()
        .and_then(|f| f.projects.list().ok())
        .and_then(|p| p.into_iter().next());

    let runs = signal(initial_runs);
    let selected = signal(0_usize);
    let events = signal(initial_events);
    let draft = signal(String::new());
    let transcript = signal(String::new());
    let status = signal(String::from("选择项目，输入任务，点击发送即可开始"));
    let busy = signal(false);
    let project_name = signal(initial_project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "未选择项目".into()));
    let project_path = signal(initial_project.as_ref().map(|p| p.root.clone()).unwrap_or_default());
    let models = load_models();
    let selected_model = signal(None::<(String, String)>);
    let model_label = signal(String::from("Auto"));
    let show_models = signal(false);
    let input_h = signal(px(22.0));

    let dir_for_select = data_dir.clone();
    let models_for_ui = models.clone();
    let dir_for_open = data_dir.clone();
    let dir_for_send = data_dir.clone();

    app_window().id("main").content(move || {
        let dir_open = dir_for_open.clone();
        let models_panel = models_for_ui.clone();
        let dir_refresh = dir_for_select.clone();
        let dir_send = dir_for_send.clone();
        let dir_rows = dir_for_select.clone();
        view()
            .flex_1()
            .flex_col()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .gap(px(0.0))
            .child(
                // Header
                view()
                    .h(px(48.0))
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .bg(move || theme().card)
                    .border_b_1()
                    .border_color(move || theme().border)
                    .child(text("Forge").text_size(px(18.0)).text_color(move || theme().foreground))
                    .child(
                        view()
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .child(text(move || format!("项目: {}", project_name.get())).text_size(px(12.0)))
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(
                        button_like_ghost("模型: ", model_label, move || show_models.update(|v| *v = !*v)),
                    )
                    .child(view().flex_1())
                    .child(
                        button_like("打开项目", move || {
                            let dir = dir_open.clone();
                            spawn(async move {
                                match pick_paths(OpenDialog::folders()).await {
                                    Ok(Some(paths)) if !paths.is_empty() => {
                                        let path = paths[0].clone();
                                        let dir2 = dir.clone();
                                        let res = tokio::task::spawn_blocking(move || {
                                            let forge = Forge::open(&dir2).map_err(|e| e.to_string())?;
                                            forge.projects.open_project(&path).map_err(|e| e.to_string())
                                        })
                                        .await;
                                        match res {
                                            Ok(Ok(project)) => {
                                                project_name.set(project.name.clone());
                                                project_path.set(project.root.clone());
                                                status.set(format!("已打开项目 {}", project.name));
                                                if let Ok(rows) = load_runs(&dir) {
                                                    runs.set(rows);
                                                }
                                            }
                                            Ok(Err(err)) => status.set(format!("打开失败: {err}")),
                                            Err(err) => status.set(format!("打开失败: {err}")),
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(err) => status.set(format!("无法打开选择框: {err}")),
                                }
                            });
                        }),
                    )
                    .child(button_like("Refresh", move || {
                        if let Ok(rows) = load_runs(&dir_refresh) {
                            runs.set(rows);
                            selected.set(0);
                            if let Some(first) = runs.get().first() {
                                if let Ok(ev) = load_events(&dir_refresh, &first.id) {
                                    events.set(ev);
                                }
                            }
                        }
                    })),
            )
            .child(when(move || show_models.get(), move || {
                let models = models_panel.clone();
                view()
                    .mx(px(10.0))
                    .my(px(8.0))
                    .rounded(move || theme().radius)
                    .bg(move || theme().card)
                    .border_1()
                    .border_color(move || theme().border)
                    .p(px(8.0))
                    .child(
                        list({
                            let count_models = models.clone();
                            move || count_models.len()
                        }, {
                            let row_models = models.clone();
                            move |at| {
                                let press_models = row_models.clone();
                                let text_models = row_models.clone();
                                view()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(move || theme().background)
                                    .on_press(move || {
                                        if let Some((provider, id)) = press_models.get(at.index()).cloned() {
                                            let label = format!("{}/{}", provider, id);
                                            model_label.set(label.clone());
                                            selected_model.set(Some((provider, id)));
                                        }
                                        show_models.set(false);
                                    })
                                    .child(text(move || {
                                        text_models
                                            .get(at.index())
                                            .map(|(p, id)| format!("{p} / {id}"))
                                            .unwrap_or_default()
                                    }).text_size(px(12.0)))
                            }
                        })
                        .estimated_item_size(px(30.0))
                        .h(px(180.0)),
                    )
            }))
            .child(
                // Body
                view()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex_row()
                    .gap(px(10.0))
                    .p(px(10.0))
                    .child(
                        // Sidebar runs
                        view()
                            .w(px(240.0))
                            .h_full()
                            .flex_none()
                            .flex_col()
                            .gap(px(8.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .border_1()
                            .border_color(move || theme().border)
                            .p(px(10.0))
                            .child(text("运行记录").text_size(px(14.0)).text_color(move || theme().card_foreground))
                            .child(
                                list(move || runs.get().len(), {
                                    let dir = dir_rows;
                                    move |at| {
                                        view()
                                            .p(px(10.0))
                                            .rounded(px(8.0))
                                            .gap(px(4.0))
                                            .flex_col()
                                            .bg(move || if selected.get() == at.index() { theme().primary } else { theme().background })
                                            .border_1()
                                            .border_color(move || if selected.get() == at.index() { theme().primary } else { theme().border })
                                            .on_press({
                                                let dir = dir.clone();
                                                move || {
                                                    let idx = at.index();
                                                    selected.set(idx);
                                                    if let Some(run) = runs.get().get(idx) {
                                                        let id = run.id.clone();
                                                        match load_events(&dir, &id) {
                                                            Ok(items) => events.set(items),
                                                            Err(err) => status.set(format!("读取事件失败: {err}")),
                                                        }
                                                    }
                                                }
                                            })
                                            .child(text(move || {
                                                let r = &runs.get()[at.index()];
                                                format!("{} · {}", r.status, r.strategy)
                                            }).text_size(px(12.0)).text_color(move || if selected.get() == at.index() { theme().primary_foreground } else { theme().foreground }))
                                            .child(text(move || {
                                                let r = &runs.get()[at.index()];
                                                r.request.chars().take(80).collect::<String>()
                                            }).text_size(px(11.0)).text_color(move || if selected.get() == at.index() { theme().primary_foreground } else { theme().muted_foreground }))
                                    }
                                })
                                .estimated_item_size(px(58.0))
                                .flex_1(),
                            ),
                    )
                    .child(
                        // Center conversation / composer
                        view()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex_col()
                            .gap(px(10.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .border_1()
                            .border_color(move || theme().border)
                            .p(px(14.0))
                            .child(text("任务对话").text_size(px(15.0)).text_color(move || theme().card_foreground))
                            .child(
                                scroll()
                                    .flex_1()
                                    .w_full()
                                    .child(
                                        view()
                                            .w_full()
                                            .p(px(2.0))
                                            .child(
                                                text(move || {
                                                    let t = transcript.get();
                                                    if t.is_empty() { "任务输出会实时显示在这里…".to_string() } else { t }
                                                })
                                                .w_full()
                                                .text_size(px(13.0))
                                                .text_color(move || theme().card_foreground),
                                            ),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        input()
                                            .multiline(true)
                                            .value(move || draft.get())
                                            .on_change(move |text: &str| draft.set(text.to_owned()))
                                            .on_content_size_change(move |e: &Size<Points>| input_h.set(e.height.min(px(140.0))))
                                            .placeholder("描述你要完成的任务…")
                                            .h(move || input_h.get().max(px(22.0)) + px(22.0))
                                            .flex_1()
                                            .px(px(12.0))
                                            .py(px(10.0))
                                            .rounded(px(8.0))
                                            .border_1()
                                            .border_color(move || theme().border)
                                            .bg(move || theme().background)
                                            .text_color(move || theme().foreground)
                                            .text_size(px(14.0)),
                                    )
                                    .child(button_like("发送", {
                                        move || {
                                            if busy.get() {
                                                return;
                                            }
                                            let prompt = draft.get();
                                            if prompt.trim().is_empty() {
                                                status.set("请输入任务内容".into());
                                                return;
                                            }
                                            let root = project_path.get();
                                            if root.is_empty() {
                                                status.set("请先点击『打开项目』选择工作目录".into());
                                                return;
                                            }
                                            draft.set(String::new());
                                            busy.set(true);
                                            transcript.set(String::new());
                                            status.set("正在启动 Agent…".into());
                                            spawn(execute_agent(
                                                dir_send.clone(),
                                                PathBuf::from(root),
                                                prompt,
                                                selected_model.get(),
                                                status,
                                                transcript,
                                                busy,
                                                runs,
                                                selected,
                                                events,
                                            ));
                                        }
                                    })),
                            ),
                    )
                    .child(
                        // Right status / events
                        view()
                            .w(px(320.0))
                            .h_full()
                            .flex_none()
                            .flex_col()
                            .gap(px(10.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .border_1()
                            .border_color(move || theme().border)
                            .p(px(14.0))
                            .child(text("运行状态").text_size(px(15.0)).text_color(move || theme().card_foreground))
                            .child(text(move || status.get()).text_size(px(12.0)).text_color(move || theme().muted_foreground))
                            .child(text("事件与指标").text_size(px(13.0)).text_color(move || theme().card_foreground))
                            .child(
                                list(move || events.get().len(), move |at| {
                                    view().py(px(2.0)).child(
                                        text(move || events.get().get(at.index()).cloned().unwrap_or_default())
                                            .text_size(px(11.0))
                                            .text_color(move || theme().muted_foreground),
                                    )
                                })
                                .estimated_item_size(px(22.0))
                                .flex_1(),
                            ),
                    ),
            )
    })
}

fn button_like(label: &'static str, on_press: impl Fn() + 'static) -> impl IntoElement {
    view()
        .px(px(12.0))
        .py(px(7.0))
        .rounded(move || theme().radius)
        .bg(move || theme().primary)
        .active(|s| s.opacity(0.7))
        .on_press(on_press)
        .child(text(label).text_size(px(12.0)).text_color(move || theme().primary_foreground))
}


fn button_like_ghost(
    prefix: &'static str,
    label: Signal<String>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(move || theme().radius)
        .bg(move || theme().background)
        .active(|s| s.opacity(0.7))
        .on_press(on_press)
        .child(
            text(move || format!("{prefix}{}", label.get()))
                .text_size(px(12.0))
                .text_color(move || theme().foreground),
        )
}
