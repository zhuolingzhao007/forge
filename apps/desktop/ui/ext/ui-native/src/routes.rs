//! JSON route dispatch. Domain modules own decisions and durable writes.
use crate::{
    agent_lanes, agents, agents_admin, approvals,
    compact::compact_thread_route,
    delegation, engineering, export, file_icons, files, git,
    handlers::{events_json, start_run, tool_call_json, verify},
    history,
    host_runtime::{forge_for, tokio_rt},
    memory, mentions, mission, observability, org_teams, plugins_admin, project, review,
    settings_admin, skills,
    tasks::{self, delete_mission_route, delete_task_route, list_runs_json, undo_run_route},
    tool_retry, truncate_chars,
    ui_live::{
        answer_pending_question, cancel_set, decide_pending_approval, decide_pending_plan,
        live_json, live_snapshot, release_approvals_for_run, release_plans_for_run,
        release_questions_for_run,
    },
    ui_settings::{
        delete_provider, forge_pi_dir, import_legacy_providers, legacy_pi_agent_dir, load_models,
        load_ui_settings, model_config_error, models_json, providers_json, save_provider,
        save_thread_policy, save_ui_settings, settings_json, ui_settings_guard,
        valid_approval_policy, valid_code_theme, valid_language, valid_sandbox_tier,
        valid_thinking_level,
    },
    ui_settings_scope::valid_scope,
};
use forge_protocol::desktop::{
    AnswerRequest, ApproveRequest, PlanDecisionRequest, RunIdRequest, decode,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// `/open_path` may reveal the data dir or anything inside an opened project root
/// (the root itself or a changed file within it). `target` must already be canonical.
pub(super) fn open_path_allowed(
    target: &Path,
    data_root: &Path,
    project_roots: &[PathBuf],
) -> bool {
    target == data_root
        || project_roots
            .iter()
            .any(|root| target == root || target.starts_with(root))
}

pub(super) fn dispatch(route: &str, params: Value, data_dir: PathBuf) -> Result<String, String> {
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
                if settings
                    .model
                    .as_deref()
                    .map(|model| model.starts_with(&format!("{id}::")))
                    .unwrap_or(false)
                {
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
            if let Some(v) = params.get("contextMode").and_then(|x| x.as_bool()) {
                forge_plugins::set_plugin_enabled(&data_dir, "context-mode", v)?;
            }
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
            if let Some(v) = params.get("scope").and_then(|x| x.as_str()) {
                if !valid_scope(v) {
                    return Err(format!("无效的工作范围: {v}"));
                }
                settings.scope = Some(v.to_string());
            }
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
        "/plugins" => plugins_admin::list_json(&data_dir),
        "/plugins/set" => plugins_admin::set_route(&data_dir, &params),
        "/plugins/config" => plugins_admin::config_route(&data_dir, &params),
        "/plugins/install" => plugins_admin::install_route(&data_dir, &params),
        "/plugins/remove" => plugins_admin::remove_route(&data_dir, &params),
        "/providers/import" => {
            let merge = params
                .get("merge")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let (imported, skipped) = import_legacy_providers(&data_dir, merge)?;
            let (models, providers) = load_models(&data_dir);
            Ok(json!({
                "imported": imported,
                "skipped": skipped,
                "models": models_json(&models),
                "providers": providers_json(&providers),
                "piDir": forge_pi_dir(&data_dir).to_string_lossy(),
                "modelConfigError": model_config_error(&data_dir),
            })
            .to_string())
        }
        "/open_path" => {
            let path = params
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or("missing path")?;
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
            let path = params
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or("missing path")?;
            let forge = forge_for(&data_dir)?;
            let project = forge
                .projects
                .open_project(path)
                .map_err(|e| e.to_string())?;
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
        "/run" => start_run(
            &data_dir,
            serde_json::from_value(params).map_err(|e| e.to_string())?,
        ),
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
        "/teams/list" => org_teams::list_route(&data_dir, &params),
        "/teams/detail" => org_teams::detail_route(&data_dir, &params),
        "/teams/save" => org_teams::save_route(&data_dir, &params),
        "/teams/duplicate" => org_teams::duplicate_route(&data_dir, &params),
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
            let thread_id = params
                .get("threadId")
                .and_then(|v| v.as_str())
                .ok_or("missing threadId")?;
            let policy = params
                .get("policy")
                .and_then(|v| v.as_str())
                .ok_or("missing policy")?;
            save_thread_policy(&data_dir, thread_id, policy)?;
            Ok(json!({"ok": true, "policy": policy}).to_string())
        }
        "/live" => Ok(live_snapshot(params)?.to_string()),
        "/cancel" => {
            let RunIdRequest { run_id } = decode(&params)?;
            cancel_set()
                .lock()
                .map_err(|e| e.to_string())?
                .insert(run_id.clone());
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
            let PlanDecisionRequest {
                id,
                approved,
                feedback,
            } = decode(&params)?;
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
            let ApproveRequest {
                id,
                allow,
                remember,
            } = decode(&params)?;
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
            Ok(
                json!({ "tools": calls.iter().map(tool_call_json).collect::<Vec<_>>() })
                    .to_string(),
            )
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
                        if let (Some(id), Some(inbox_id)) =
                            (mission_id, params.get("inboxId").and_then(|v| v.as_str()))
                        {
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
        other if other.starts_with("/fabric/") => {
            engineering::fabric::handle(other, &params, &data_dir)
        }
        other if other.starts_with("/graph/") => {
            engineering::graph::handle(other, &params, &data_dir)
        }
        other if other.starts_with("/evolution/") => {
            engineering::evolution::handle(other, &params, &data_dir)
        }
        other if other.starts_with("/lab/") => engineering::lab::handle(other, &params, &data_dir),
        other if other.starts_with("/git/") => git::handle(other, &params, &data_dir),
        other => Err(format!("unknown route: {other}")),
    }
}
