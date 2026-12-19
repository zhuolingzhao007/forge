//! Forge desktop client (NSH). Read-only viewer over the Rust Core SQLite store:
//! projects/runs list + run event log. Mutating actions stay in the CLI until the
//! NSH <-> Core command bridge is added.

use forge_application::{default_data_dir, Forge};
use nsh_base::theme;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use std::path::Path;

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
        let runs = forge.runs.list_runs(Some(project.id.as_str()), 30).map_err(|e| e.to_string())?;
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
            "metrics: wall={}ms spans={} tools={} changed={} conflicts={} verify={:?}",
            report.wall_time_ms, report.span_count, report.tool_calls, report.files_changed,
            report.edit_conflicts, report.verification_outcomes
        ));
    }
    out.extend(events.into_iter().map(|e| format!("#{} {} {}", e.seq, e.event_type, e.payload_json)));
    Ok(out)
}

#[component]
pub fn App() -> impl IntoElement {
    let data_dir = default_data_dir();
    let dir_for_runs = data_dir.clone();
    let initial = match load_runs(&data_dir) {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("[forge-ui] failed to open {}: {err}", data_dir.display());
            Vec::new()
        }
    };
    let runs = signal(initial);
    let selected = signal(0_usize);
    let events = signal(Vec::<String>::new());
    let status = signal(String::from("Loaded from Forge Core SQLite"));

    let refresh = {
        let dir = data_dir.clone();
        move || {
            match load_runs(&dir) {
                Ok(rows) => {
                    let first_id = rows.first().map(|r| r.id.clone());
                    runs.set(rows);
                    selected.set(0);
                    events.set(first_id.and_then(|id| load_events(&dir, &id).ok()).unwrap_or_default());
                    status.set("Refreshed".into());
                }
                Err(err) => status.set(format!("Error: {err}")),
            }
        }
    };

    // load events for the latest run once at mount
    if let Some(first) = runs.get().first() {
        if let Ok(loaded) = load_events(&data_dir, &first.id) {
            events.set(loaded);
        }
    }

    let dir_for_select = data_dir.clone();
    let refresh = std::rc::Rc::new(refresh);

    app_window().id("main").content(move || {
        let refresh = refresh.clone();
        view()
            .flex_1()
            .flex_col()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .p_6()
            .gap_4()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(text("Forge").text_size(px(24.0)).flex_1())
                    .child(
                        view()
                            .px_4()
                            .py_2()
                            .rounded(move || theme().radius)
                            .bg(move || theme().primary)
                            .active(|s| s.opacity(0.7))
                            .on_press(move || refresh())
                            .child(text("Refresh").text_color(move || theme().primary_foreground)),
                    ),
            )
            .child(text(move || status.get()).text_size(px(12.0)))
            .child(
                view()
                    .flex_1()
                    .flex_row()
                    .gap_4()
                    .child(
                        view()
                            .w(px(380.0))
                            .flex_col()
                            .gap_2()
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .p_4()
                            .child(text("Runs").text_size(px(16.0)).text_color(move || theme().card_foreground))
                            .child(
                                list(move || runs.get().len(), {
                                    let dir = dir_for_select.clone();
                                    move |at| {
                                        view()
                                            .p_3()
                                            .rounded(px(8.0))
                                            .gap_1()
                                            .flex_col()
                                            .bg(move || {
                                                if selected.get() == at.index() {
                                                    theme().primary
                                                } else {
                                                    theme().background
                                                }
                                            })
                                            .on_press({
                                                let dir = dir.clone();
                                                move || {
                                                    let idx = at.index();
                                                    selected.set(idx);
                                                    if let Some(run) = runs.get().get(idx) {
                                                        let id = run.id.clone();
                                                        match load_events(&dir, &id) {
                                                            Ok(items) => events.set(items),
                                                            Err(err) => status.set(format!("events error: {err}")),
                                                        }
                                                    }
                                                }
                                            })
                                            .child(text(move || {
                                                let r = &runs.get()[at.index()];
                                                format!("{} · {} · {}", r.project, r.status, r.strategy)
                                            }).text_size(px(13.0)))
                                            .child(text(move || {
                                                let r = &runs.get()[at.index()];
                                                let req: String = r.request.chars().take(70).collect();
                                                req
                                            }).text_size(px(11.0)).text_color(move || theme().muted_foreground))
                                    }
                                })
                                .estimated_item_size(px(64.0))
                                .flex_1(),
                            ),
                    )
                    .child(
                        view()
                            .flex_1()
                            .flex_col()
                            .gap_2()
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .p_4()
                            .child(text("Run detail").text_size(px(16.0)).text_color(move || theme().card_foreground))
                            .child(
                                text(move || match runs.get().get(selected.get()) {
                                    Some(r) => format!("{}\n{}\nStrategy: {}   Status: {}\nCreated: {}", r.id, r.request, r.strategy, r.status, r.created_at),
                                    None => "No runs recorded yet. Run `forge run` in a project first.".to_string(),
                                })
                                .text_size(px(13.0))
                                .text_color(move || theme().card_foreground),
                            )
                            .child(text("Events").text_size(px(14.0)).text_color(move || theme().muted_foreground))
                            .child(
                                list(move || events.get().len(), move |at| {
                                    view().py_1().child(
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
