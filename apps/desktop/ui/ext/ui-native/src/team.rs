//! Multi-agent team mode: planner agent, parallel task scheduler over the shared
//! Pi runtime, live per-task streaming, approvals and history reconstruction.

use super::*;

use forge_context::{assemble_context, format_dependency_handoffs, ContextItem, SkillRegistry};
use forge_domain::{
    ExecutionStrategy, FileScope, ResourceAccess, ResourceRequirement, RiskLevel, RunId, RunStatus,
    Task, TaskGraph, TaskId, TaskKind, TaskStatus, VerificationLevel,
};
use forge_execution::{AsyncFnExecutor, SchedulerConfig, SchedulerHandle, TaskExecutor};
use forge_protocol::runtime::{SessionCreateParams, SessionPersistence};
use forge_store::NewEvent;
use forge_tools::{ToolGateway, WritePolicy, TOOL_NAMES};
use forge_workspace::WorkspaceManager;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

// ---------------------------------------------------------------------------
// Plan model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct PlanTaskSpec {
    local_id: String,
    objective: String,
    depends_on: Vec<String>,
    skills: Vec<String>,
    kind: String,
    write_scope: Vec<String>,
    resources: Vec<String>,
    isolation: String,
    acceptance_ids: Vec<String>,
}

#[derive(Debug, Clone)]
struct PlanSpec {
    objective: String,
    acceptance_criteria: Vec<(String, String)>,
    tasks: Vec<PlanTaskSpec>,
}

fn string_list(item: &Value, keys: &[&str]) -> Vec<String> {
    for key in keys {
        if let Some(arr) = item.get(*key).and_then(|v| v.as_array()) {
            return arr
                .iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    Vec::new()
}

fn parse_plan(value: &Value) -> Result<PlanSpec, String> {
    if !value.is_object() {
        return Err("计划必须是 JSON 对象".into());
    }
    let objective = value.get("objective").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut acceptance_criteria = Vec::new();
    if let Some(arr) = value
        .get("acceptanceCriteria")
        .or_else(|| value.get("acceptance_criteria"))
        .and_then(|v| v.as_array())
    {
        for item in arr {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let desc = item.get("description").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if !id.is_empty() && !desc.is_empty() {
                acceptance_criteria.push((id, desc));
            }
        }
    }
    let tasks_raw = value
        .get("tasks")
        .and_then(|v| v.as_array())
        .ok_or("计划缺少 tasks 数组")?;
    if tasks_raw.is_empty() {
        return Err("计划至少需要一个任务".into());
    }
    let mut tasks: Vec<PlanTaskSpec> = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    for (idx, item) in tasks_raw.iter().enumerate() {
        let local_id = item
            .get("id")
            .or_else(|| item.get("localId"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if local_id.is_empty() {
            return Err(format!("第 {} 个任务缺少 id", idx + 1));
        }
        if !ids.insert(local_id.clone()) {
            return Err(format!("任务 id 重复: {local_id}"));
        }
        let objective = item.get("objective").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if objective.is_empty() {
            return Err(format!("任务 {local_id} 缺少 objective"));
        }
        let depends_on = string_list(item, &["dependsOn", "depends_on"]);
        let skills = string_list(item, &["skills"]);
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "implement".into());
        let write_scope = string_list(item, &["writeScope", "write_scope"]);
        for scope in &write_scope {
            if scope.starts_with('/') || scope.split('/').any(|s| s == "..") {
                return Err(format!("任务 {local_id} 的写入范围不安全: {scope}"));
            }
        }
        let resources = string_list(item, &["resources"]);
        let isolation = item
            .get("isolation")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "shared".into());
        if isolation != "shared" && isolation != "worktree" {
            return Err(format!("任务 {local_id} 的 isolation 不支持: {isolation}"));
        }
        let acceptance_ids = string_list(item, &["acceptanceIds", "acceptance_ids"]);
        tasks.push(PlanTaskSpec {
            local_id,
            objective,
            depends_on,
            skills,
            kind,
            write_scope,
            resources,
            isolation,
            acceptance_ids,
        });
    }
    for task in &tasks {
        for dep in &task.depends_on {
            if dep == &task.local_id {
                return Err(format!("任务 {} 不能依赖自己", task.local_id));
            }
            if !ids.contains(dep) {
                return Err(format!("任务 {} 依赖了不存在的任务 {dep}", task.local_id));
            }
        }
    }
    // Kahn's algorithm over local ids.
    let mut indegree: HashMap<&str, usize> =
        tasks.iter().map(|t| (t.local_id.as_str(), t.depends_on.len())).collect();
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for task in &tasks {
        for dep in &task.depends_on {
            children.entry(dep.as_str()).or_default().push(task.local_id.as_str());
        }
    }
    let mut queue: Vec<&str> = indegree.iter().filter(|(_, d)| **d == 0).map(|(k, _)| *k).collect();
    let mut visited = 0usize;
    while let Some(id) = queue.pop() {
        visited += 1;
        if let Some(kids) = children.get(id) {
            for kid in kids {
                if let Some(deg) = indegree.get_mut(kid) {
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push(kid);
                    }
                }
            }
        }
    }
    if visited != tasks.len() {
        return Err("任务依赖存在循环".into());
    }
    Ok(PlanSpec { objective, acceptance_criteria, tasks })
}

fn plan_to_value(spec: &PlanSpec) -> Value {
    json!({
        "objective": spec.objective,
        "acceptanceCriteria": spec.acceptance_criteria.iter().map(|(id, d)| json!({"id": id, "description": d})).collect::<Vec<_>>(),
        "tasks": spec.tasks.iter().map(|t| json!({
            "id": t.local_id,
            "objective": t.objective,
            "dependsOn": t.depends_on,
            "skills": t.skills,
            "kind": t.kind,
            "writeScope": t.write_scope,
            "resources": t.resources,
            "isolation": t.isolation,
            "acceptanceIds": t.acceptance_ids,
        })).collect::<Vec<_>>(),
    })
}

fn parse_task_kind(raw: &str) -> TaskKind {
    match raw.to_ascii_lowercase().as_str() {
        "explore" => TaskKind::Explore,
        "analyze" => TaskKind::Analyze,
        "specify" => TaskKind::Specify,
        "design" => TaskKind::Design,
        "implement" => TaskKind::Implement,
        "test" => TaskKind::Test,
        "verify" => TaskKind::Verify,
        "review" => TaskKind::Review,
        "integrate" => TaskKind::Integrate,
        "audit" => TaskKind::Audit,
        _ => TaskKind::Custom,
    }
}

fn sanitize_local_id(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn internal_task_id(run_id: &str, local_id: &str, index: usize, used: &mut HashSet<String>) -> String {
    let prefix: String = run_id.chars().take(8).collect();
    let base = sanitize_local_id(local_id);
    let base = if base.is_empty() { format!("task{index}") } else { base };
    let mut candidate = format!("team-{prefix}-{base}");
    let mut n = 1usize;
    while !used.insert(candidate.clone()) {
        candidate = format!("team-{prefix}-{base}-{n}");
        n += 1;
    }
    candidate
}

fn parse_model_param(params: &Value) -> Option<(String, String)> {
    params.get("model").and_then(|m| {
        let provider = m.get("provider")?.as_str()?.to_string();
        let id = m.get("id")?.as_str()?.to_string();
        Some((provider, id))
    })
}

// ---------------------------------------------------------------------------
// Live team state
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct TeamLiveTask {
    pub(crate) task_id: String,
    pub(crate) local_id: String,
    pub(crate) objective: String,
    pub(crate) kind: String,
    pub(crate) depends_on: Vec<String>,
    pub(crate) write_scope: Vec<String>,
    pub(crate) resources: Vec<String>,
    pub(crate) acceptance_ids: Vec<String>,
    pub(crate) status: String,
    pub(crate) text: String,
    pub(crate) summary: String,
    pub(crate) error: Option<String>,
    pub(crate) started_at: Option<i64>,
    pub(crate) finished_at: Option<i64>,
    pub(crate) duration_ms: u64,
    pub(crate) usage: TokenUsage,
    pub(crate) tools: Vec<LiveTool>,
    pub(crate) pending_approvals: Vec<PendingApproval>,
}

impl TeamLiveTask {
    fn json(&self, now: i64) -> Value {
        let duration = if self.duration_ms > 0 {
            self.duration_ms
        } else if let Some(start) = self.started_at {
            (self.finished_at.unwrap_or(now) - start).max(0) as u64
        } else {
            0
        };
        json!({
            "taskId": self.task_id,
            "localId": self.local_id,
            "objective": self.objective,
            "kind": self.kind,
            "dependsOn": self.depends_on,
            "writeScope": self.write_scope,
            "resources": self.resources,
            "acceptanceIds": self.acceptance_ids,
            "status": self.status,
            "text": self.text,
            "summary": self.summary,
            "error": self.error,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "durationMs": duration,
            "usage": self.usage.json(),
            "tools": self.tools.iter().map(|t| t.json()).collect::<Vec<_>>(),
            "pendingApprovals": self.pending_approvals.iter().map(|p| p.json()).collect::<Vec<_>>(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct TeamLive {
    pub(crate) run_id: String,
    pub(crate) running: bool,
    pub(crate) status: String,
    pub(crate) objective: String,
    pub(crate) plan: Value,
    pub(crate) max_agents: usize,
    pub(crate) verify_level: Option<String>,
    pub(crate) model: String,
    pub(crate) started_at: i64,
    pub(crate) finished_at: Option<i64>,
    pub(crate) duration_ms: u64,
    pub(crate) tasks: Vec<TeamLiveTask>,
    pub(crate) verification: Option<Value>,
    pub(crate) failures: Vec<Value>,
    pub(crate) error: Option<String>,
}

impl TeamLive {
    pub(crate) fn json(&self) -> Value {
        let now = now_ms();
        let elapsed = if self.duration_ms > 0 {
            self.duration_ms as i64
        } else {
            (self.finished_at.unwrap_or(now) - self.started_at).max(0)
        };
        json!({
            "runId": self.run_id,
            "running": self.running,
            "status": self.status,
            "objective": self.objective,
            "plan": self.plan,
            "maxAgents": self.max_agents,
            "verifyLevel": self.verify_level,
            "model": self.model,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "elapsedMs": elapsed,
            "tasks": self.tasks.iter().map(|t| t.json(now)).collect::<Vec<_>>(),
            "verification": self.verification,
            "failures": self.failures,
            "error": self.error,
        })
    }
}

fn active_teams() -> &'static Mutex<HashMap<String, String>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remove_active_team(root: &Path) {
    if let Ok(mut map) = active_teams().lock() {
        map.remove(&root.to_string_lossy().to_string());
    }
}

fn team_map() -> &'static Mutex<HashMap<String, TeamLive>> {
    static MAP: OnceLock<Mutex<HashMap<String, TeamLive>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn update_team(run_id: &str, f: impl FnOnce(&mut TeamLive)) {
    if let Ok(mut map) = team_map().lock() {
        if let Some(team) = map.get_mut(run_id) {
            f(team);
        }
    }
}

fn update_team_task(run_id: &str, task_id: &str, f: impl FnOnce(&mut TeamLiveTask)) {
    update_team(run_id, |team| {
        if let Some(task) = team.tasks.iter_mut().find(|t| t.task_id == task_id) {
            f(task);
        }
    });
}

fn read_team_task(run_id: &str, task_id: &str) -> Option<TeamLiveTask> {
    team_map()
        .lock()
        .ok()
        .and_then(|map| map.get(run_id).and_then(|team| team.tasks.iter().find(|t| t.task_id == task_id).cloned()))
}

pub(crate) fn teams_json() -> Value {
    let map = team_map().lock().unwrap();
    let obj: serde_json::Map<String, Value> = map.iter().map(|(id, team)| (id.clone(), team.json())).collect();
    Value::Object(obj)
}

pub(crate) fn task_add_pending_approval(run_id: &str, task_id: &str, pending: PendingApproval) {
    update_team(run_id, |team| {
        if let Some(task) = team.tasks.iter_mut().find(|t| t.task_id == task_id || t.local_id == task_id) {
            if !task.pending_approvals.iter().any(|p| p.id == pending.id) {
                task.pending_approvals.push(pending);
            }
            if task.status == "running" {
                task.status = "waiting_approval".into();
            }
        }
    });
}

pub(crate) fn task_clear_pending_approval(run_id: &str, task_id: &str, approval_id: &str) {
    update_team(run_id, |team| {
        if let Some(task) = team.tasks.iter_mut().find(|t| t.task_id == task_id || t.local_id == task_id) {
            task.pending_approvals.retain(|p| p.id != approval_id);
            if task.pending_approvals.is_empty() && task.status == "waiting_approval" {
                task.status = "running".into();
            }
        }
    });
}

fn append_task_event(forge: &Forge, project_id: &str, run_id: &str, task_id: &str, payload: Value) {
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: Some(task_id.to_string()),
        attempt_id: None,
        event_type: "team.task".into(),
        payload_json: payload.to_string(),
    });
}

fn changed_paths_for_run(forge: &Forge, run_id: &str) -> Vec<String> {
    let mut changed: Vec<String> = Vec::new();
    if let Ok(calls) = forge.storage.list_tool_calls(run_id) {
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
    changed
}

async fn run_team_verification(
    forge: &Forge,
    root: &Path,
    level: VerificationLevel,
    project_id: &str,
    run_id: &str,
) -> Result<(bool, Value), String> {
    let changed = changed_paths_for_run(forge, run_id);
    let plan = forge.verification.plan(root, level, &changed).map_err(|e| e.to_string())?;
    let engine = (*forge.verification).clone();
    let result = engine
        .execute(root, &plan, Some(project_id), Some(run_id))
        .await
        .map_err(|e| e.to_string())?;
    let passed = result.outcome.as_str() == "passed";
    let level_label = result.executed_level.as_str().to_string();
    let outcome = result.outcome.as_str().to_string();
    let result_value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
    let item = json!({"outcome": outcome, "level": level_label, "result": result_value});
    Ok((passed, item))
}

// ---------------------------------------------------------------------------
// Route: /team/plan (planner agent)
// ---------------------------------------------------------------------------

pub(crate) fn plan_team_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let prompt = params.get("prompt").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    if prompt.is_empty() {
        return Err("请先描述要用团队完成的目标".into());
    }
    let model = parse_model_param(params);
    let forge = forge_for(data_dir)?;
    let root = PathBuf::from(workspace);
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let request = format!("团队规划：{}", truncate_chars(prompt, 120));
    let mut run = forge
        .runs
        .create_run(&project.id, &request, ExecutionStrategy::Focused, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    let session_id = format!("session-{run_id}");
    insert_live_run(&run_id, session_id, run_id.clone(), "正在生成团队计划…");
    let data_dir_c = data_dir.to_path_buf();
    let project_id = project.id.to_string();
    let prompt_c = prompt.to_string();
    let run_id_c = run_id.clone();
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    tokio_rt().spawn(async move {
        let result = plan_team_worker(&data_dir_c, &project_id, &run_id_c, root, prompt_c, model).await;
        let msg = match result {
            Ok(plan) => Ok(json!({"runId": run_id_c, "plan": plan})),
            Err(err) => Err(err),
        };
        let _ = tx.send(msg);
    });
    let value = rx.recv().map_err(|e| e.to_string())??;
    Ok(value.to_string())
}

async fn plan_team_worker(
    data_dir: &Path,
    project_id: &str,
    run_id: &str,
    root: PathBuf,
    prompt: String,
    model: Option<(String, String)>,
) -> Result<Value, String> {
    let forge = forge_for(data_dir)?;
    let root = root.canonicalize().unwrap_or(root);
    let session_id = format!("session-{run_id}");
    let invocation_prefix = format!("plan-inv-{run_id}");
    let started = now_ms();

    let outcome: Result<Value, String> = async {
        let gateway = Arc::new(
            ToolGateway::new(&root, WritePolicy::Deny)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(RunId::from(run_id))),
        );
        tool_router().register(&session_id, gateway);
        let runtime = shared_runtime().await?;
        let registry = SkillRegistry::load_dir(&resources_dir().join("skills")).unwrap_or_default();
        let mut items = vec![
            ContextItem::new(
                "base-instructions",
                "instruction",
                "You are Forge's planning lead. Break the user's goal into 2-5 concrete tasks that can run in parallel where possible, with disjoint write scopes. You MUST call the submit_plan tool exactly once. submit_plan takes camelCase fields: objective (string), acceptanceCriteria ([{id, description}], keep 1-3 and make sure every criterion id appears in some task's acceptanceIds, or omit criteria), tasks ([{localId (short slug like contract/backend/tests), objective, dependsOn (localIds), skills: [] (skill ids when a task needs a specific one), kind: explore|analyze|specify|design|implement|test|verify|review|integrate|audit (optional, default implement), resources: [exclusive resource keys when needed, e.g. heavy_build, light_tests, llm_sessions, worktrees, integration_tests], isolation: shared|worktree (optional; use worktree for independent build-heavy tasks that should run in parallel; omit for shared), writeScope (workspace-relative globs the task may edit), acceptanceIds: []}]). Do not modify files; use only read tools (list_files, read_file, search_code, get_project_info) if needed. After submit_plan succeeds, reply with a one-line summary.",
                100, 1.0, true,
            ),
            ContextItem::new("goal", "objective", prompt.clone(), 95, 1.0, true),
        ];
        for skill in registry.select_for_phase("plan").into_iter().take(1) {
            items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 60, 0.85, false));
        }
        let knowledge = forge.knowledge();
        if let Ok((fragment, ids)) = knowledge.context_fragment_with_ids(Some(project_id), 4) {
            if !fragment.trim().is_empty() {
                items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 50, 0.7, false));
            }
            if let Err(err) = knowledge.record_applied_experiences(run_id, Some(project_id), &ids) {
                eprintln!("[evolve] failed to record applied experiences: {err}");
            }
        }
        let system_prompt = assemble_context(items, 5000)
            .map(|a| a.text)
            .unwrap_or_else(|_| "You are Forge's planning lead. Call submit_plan once.".into());
        let session_dir = data_dir.join("sessions").join(&session_id);
        let created = runtime
            .create_session(SessionCreateParams {
                session_id: session_id.clone(),
                workspace_id: "workspace-local".into(),
                cwd: root.to_string_lossy().into_owned(),
                system_prompt,
                model: model.map(|(provider, id)| forge_protocol::runtime::ModelRef { provider, id }),
                skills: vec![],
                tools: vec![
                    "get_project_info".into(),
                    "list_files".into(),
                    "read_file".into(),
                    "search_code".into(),
                    "submit_plan".into(),
                    "submit_result".into(),
                ],
                persistence: Some(SessionPersistence {
                    mode: "persistent".into(),
                    directory: Some(session_dir.to_string_lossy().into_owned()),
                    restore: false,
                }),
            })
            .await
            .map_err(|e| e.to_string())?;
        let model_label = created.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_default();
        update_live(run_id, |l| {
            l.model = model_label.clone();
            l.status = if model_label.is_empty() { "正在生成团队计划…".into() } else { format!("正在调用模型 {model_label}") };
        });
        let mut events = runtime.subscribe();
        let mut last_error: Option<String> = None;
        let mut normalized: Option<Value> = None;
        for attempt in 0..2 {
            let invocation_id = format!("{invocation_prefix}-{attempt}");
            let message = if attempt == 0 {
                prompt.clone()
            } else {
                format!("You did not call submit_plan yet. Call the submit_plan tool now with the structured plan for this goal: {prompt}")
            };
            if attempt > 0 {
                update_live(run_id, |l| l.status = "正在重新请求结构化计划…".into());
            }
            if let Err(err) = runtime.prompt(&session_id, &invocation_id, &message).await {
                last_error = Some(format!("规划 Agent 启动失败: {err}"));
                break;
            }
            let mut failed = false;
            loop {
                let event = match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
                    Err(_) => continue,
                    Ok(Ok(e)) => e,
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                        last_error = Some("runtime event stream closed".into());
                        failed = true;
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
                        update_live(run_id, |l| l.text.push_str(&text));
                    }
                    "agent.toolStarted" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                        let arg = summarize_args(&name, &args);
                        update_live(run_id, |l| {
                            l.tools.push(LiveTool {
                                id,
                                name: name.clone(),
                                arg,
                                state: "running".into(),
                                duration_ms: 0,
                                started_at_ms: now_ms(),
                            });
                            l.status = format!("正在调用工具 {name}");
                        });
                    }
                    "agent.toolFinished" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                        let now = now_ms();
                        update_live(run_id, |l| {
                            let idx = l
                                .tools
                                .iter()
                                .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                                .or_else(|| l.tools.iter().rposition(|t| t.state == "running"));
                            if let Some(idx) = idx {
                                let start = l.tools[idx].started_at_ms;
                                l.tools[idx].state = if ok { "done" } else { "failed" }.into();
                                l.tools[idx].duration_ms = (now - start).max(0) as u64;
                            }
                            l.status = "正在整理团队计划…".into();
                        });
                    }
                    "agent.usage" => update_live(run_id, |l| accumulate_usage(&mut l.usage, params)),
                    "agent.completed" => break,
                    "agent.aborted" => {
                        last_error = Some("计划生成已取消".into());
                        failed = true;
                        break;
                    }
                    "agent.failed" => {
                        let err = event_field(params, "error").to_string();
                        last_error = Some(format!("规划 Agent 失败: {}", if err.is_empty() { "模型返回错误" } else { &err }));
                        failed = true;
                        break;
                    }
                    _ => {}
                }
            }
            if failed {
                break;
            }
            if let Ok(Some((_rev, proposal_json))) = forge.storage.latest_plan_revision(run_id) {
                if let Ok(value) = serde_json::from_str::<Value>(&proposal_json) {
                    match parse_plan(&value) {
                        Ok(spec) => {
                            normalized = Some(plan_to_value(&spec));
                            break;
                        }
                        Err(err) => {
                            last_error = Some(format!("模型提交的计划无效: {err}"));
                            break;
                        }
                    }
                }
            }
            last_error = Some("模型没有提交结构化计划".into());
        }
        let _ = runtime.close_session(&session_id).await;
        match normalized {
            Some(plan) => Ok(plan),
            None => Err(last_error.unwrap_or_else(|| "模型没有提交结构化计划".into())),
        }
    }
    .await;

    tool_router().unregister(&session_id);
    release_approvals_for_run(run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(run_id);
    }

    let duration_ms = (now_ms() - started).max(0);
    let (text, usage, model_label, live_err) = live_map()
        .lock()
        .ok()
        .and_then(|map| map.get(run_id).cloned())
        .map(|l| (l.text, l.usage, l.model, l.error))
        .unwrap_or((String::new(), TokenUsage::default(), String::new(), None));
    let error_message = outcome.as_ref().err().cloned().or(live_err);
    update_live(run_id, |l| {
        l.running = false;
        l.status = match &outcome {
            Ok(_) => "团队计划已生成".into(),
            Err(err) => format!("失败: {err}"),
        };
        l.finished_at = Some(now_ms());
        if let Some(err) = &outcome.as_ref().err() {
            l.error = Some(err.to_string());
        }
    });
    let payload = json!({
        "text": text, "sessionId": session_id, "threadId": run_id, "model": model_label,
        "usage": usage.json(), "durationMs": duration_ms, "error": error_message,
    });
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "agent.transcript".into(),
        payload_json: payload.to_string(),
    });
    if let Ok(Some(mut run)) = forge.storage.get_run(run_id) {
        let final_status = if outcome.is_ok() { RunStatus::Completed } else { RunStatus::Failed };
        let _ = forge.runs.transition(&mut run, final_status);
    }
    outcome
}

// ---------------------------------------------------------------------------
// Route: /team/start (parallel worker team)
// ---------------------------------------------------------------------------

pub(crate) fn start_team_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let plan_value = params.get("plan").ok_or("missing plan")?;
    let spec = parse_plan(plan_value)?;
    let max_agents = params.get("maxAgents").and_then(|v| v.as_u64()).unwrap_or(2).clamp(1, 8) as usize;
    let verify_level = params
        .get("verifyLevel")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "none")
        .map(|s| VerificationLevel::parse(s).ok_or(format!("无效的验证级别: {s}")))
        .transpose()?;
    let model = parse_model_param(params);
    let forge = forge_for(data_dir)?;
    let root = PathBuf::from(workspace);
    let root = root.canonicalize().map_err(|e| format!("无法打开工作区: {e}"))?;
    let root_key = root.to_string_lossy().to_string();
    if active_teams().lock().map_err(|e| e.to_string())?.contains_key(&root_key) {
        return Err("该工作区已有团队任务正在执行，请等待完成或先停止".into());
    }
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let canonical_plan = plan_to_value(&spec);
    let title = if spec.objective.trim().is_empty() {
        spec.tasks.first().map(|t| t.objective.clone()).unwrap_or_else(|| "团队任务".into())
    } else {
        spec.objective.clone()
    };
    let request = format!("团队任务：{}", truncate_chars(&title, 120));
    let strategy = if spec.tasks.len() > 1 { ExecutionStrategy::Parallel } else { ExecutionStrategy::Planned };
    let mut run = forge
        .runs
        .create_run(&project.id, &request, strategy, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    let project_id = project.id.to_string();
    let model_label = model.as_ref().map(|(p, id)| format!("{p}/{id}")).unwrap_or_default();

    let mut used_ids: HashSet<String> = HashSet::new();
    let mut local_to_internal: HashMap<String, String> = HashMap::new();
    for (index, task) in spec.tasks.iter().enumerate() {
        let internal = internal_task_id(&run_id, &task.local_id, index, &mut used_ids);
        local_to_internal.insert(task.local_id.clone(), internal);
    }

    // Topologically insert tasks (TaskGraph requires dependencies to exist first).
    let mut ordered: Vec<&PlanTaskSpec> = Vec::new();
    let mut remaining: Vec<&PlanTaskSpec> = spec.tasks.iter().collect();
    while !remaining.is_empty() {
        let before = remaining.len();
        let mut next = Vec::new();
        for task in remaining {
            if task.depends_on.iter().all(|dep| ordered.iter().any(|o| &o.local_id == dep)) {
                ordered.push(task);
            } else {
                next.push(task);
            }
        }
        if next.len() == before {
            return Err("计划中的任务依赖无法满足".into());
        }
        remaining = next;
    }
    let mut graph = TaskGraph::new();
    let mut resources_caps: HashMap<String, usize> = HashMap::from([
        ("heavy_build".into(), 1),
        ("light_tests".into(), 4),
        ("llm_sessions".into(), 4),
        ("worktrees".into(), 3),
        ("integration_tests".into(), 1),
    ]);
    for task_spec in &ordered {
        let internal = local_to_internal.get(&task_spec.local_id).cloned().ok_or("task id map missing")?;
        let resources: Vec<ResourceRequirement> = task_spec
            .resources
            .iter()
            .map(|key| {
                resources_caps.entry(key.clone()).or_insert(1);
                ResourceRequirement { key: key.clone(), units: 1, access: ResourceAccess::Exclusive }
            })
            .collect();
        let task = Task {
            id: TaskId::from(internal.as_str()),
            run_id: RunId::from(run_id.as_str()),
            objective: task_spec.objective.clone(),
            kind: parse_task_kind(&task_spec.kind),
            status: TaskStatus::Pending,
            dependencies: task_spec
                .depends_on
                .iter()
                .filter_map(|d| local_to_internal.get(d).map(|id| TaskId::from(id.as_str())))
                .collect(),
            profile: "worker".into(),
            skills: task_spec.skills.clone(),
            scope: FileScope {
                read: vec!["**".into()],
                write: task_spec.write_scope.clone(),
                exclude: vec![],
                protected: vec![".agent/**".into()],
            },
            isolation: task_spec.isolation.clone(),
            risk: RiskLevel::Low,
            acceptance: vec![],
            resources,
            revision: 0,
        };
        graph
            .add_task(task.clone())
            .map_err(|e| format!("计划校验失败: {e}"))?;
        forge.storage.save_task(&task).map_err(|e| e.to_string())?;
    }
    let lint = graph.lint();
    if !lint.errors.is_empty() {
        return Err(format!("计划校验失败: {}", lint.errors.join("; ")));
    }

    let plan_event_payload = json!({
        "objective": spec.objective,
        "acceptanceCriteria": spec.acceptance_criteria.iter().map(|(id, d)| json!({"id": id, "description": d})).collect::<Vec<_>>(),
        "tasks": spec.tasks.iter().map(|t| json!({
            "localId": t.local_id,
            "taskId": local_to_internal.get(&t.local_id),
            "objective": t.objective,
            "kind": t.kind,
            "dependsOn": t.depends_on,
            "writeScope": t.write_scope,
            "resources": t.resources,
            "isolation": t.isolation,
            "acceptanceIds": t.acceptance_ids,
        })).collect::<Vec<_>>(),
        "maxAgents": max_agents,
        "verifyLevel": verify_level.map(|l| l.as_str()),
        "model": model_label,
        "request": request,
    });
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.clone()),
        run_id: Some(run_id.clone()),
        task_id: None,
        attempt_id: None,
        event_type: "team.plan".into(),
        payload_json: plan_event_payload.to_string(),
    });

    let started_at = now_ms();
    let live_tasks: Vec<TeamLiveTask> = spec
        .tasks
        .iter()
        .map(|t| TeamLiveTask {
            task_id: local_to_internal.get(&t.local_id).cloned().unwrap_or_default(),
            local_id: t.local_id.clone(),
            objective: t.objective.clone(),
            kind: t.kind.clone(),
            depends_on: t.depends_on.clone(),
            write_scope: t.write_scope.clone(),
            resources: t.resources.clone(),
            acceptance_ids: t.acceptance_ids.clone(),
            status: "pending".into(),
            text: String::new(),
            summary: String::new(),
            error: None,
            started_at: None,
            finished_at: None,
            duration_ms: 0,
            usage: TokenUsage::default(),
            tools: Vec::new(),
            pending_approvals: Vec::new(),
        })
        .collect();
    let team = TeamLive {
        run_id: run_id.clone(),
        running: true,
        status: "executing".into(),
        objective: spec.objective.clone(),
        plan: canonical_plan.clone(),
        max_agents,
        verify_level: verify_level.map(|l| l.as_str().to_string()),
        model: model_label,
        started_at,
        finished_at: None,
        duration_ms: 0,
        tasks: live_tasks,
        verification: None,
        failures: Vec::new(),
        error: None,
    };
    let initial_team_json = team.json();
    {
        let mut map = team_map().lock().map_err(|e| e.to_string())?;
        if map.len() > 120 {
            let mut finished: Vec<(String, i64)> = map
                .iter()
                .filter(|(_, t)| !t.running)
                .map(|(id, t)| (id.clone(), t.started_at))
                .collect();
            finished.sort_by_key(|(_, start)| *start);
            for (id, _) in finished.into_iter().take(map.len().saturating_sub(100)) {
                map.remove(&id);
            }
        }
        map.insert(run_id.clone(), team);
    }
    if let Ok(mut active) = active_teams().lock() {
        active.insert(root_key, run_id.clone());
    }

    let data_dir_c = data_dir.to_path_buf();
    let forge_c = forge.clone();
    let run_id_c = run_id.clone();
    let root_c = root.clone();
    let project_id_c = project_id.clone();
    let spec_c = spec;
    tokio_rt().spawn(async move {
        run_team_background(
            forge_c,
            data_dir_c,
            project_id_c,
            run_id_c,
            root_c,
            spec_c,
            graph,
            local_to_internal,
            max_agents,
            resources_caps,
            verify_level,
            model,
            started_at,
        )
        .await;
    });

    Ok(json!({
        "runId": run_id,
        "request": request,
        "strategy": strategy.as_str(),
        "team": initial_team_json,
    })
    .to_string())
}

async fn run_team_background(
    forge: Arc<Forge>,
    data_dir: PathBuf,
    project_id: String,
    run_id: String,
    root: PathBuf,
    spec: PlanSpec,
    graph: TaskGraph,
    local_to_internal: HashMap<String, String>,
    max_agents: usize,
    resources_caps: HashMap<String, usize>,
    verify_level: Option<VerificationLevel>,
    model: Option<(String, String)>,
    started_at: i64,
) {
    let runtime = match shared_runtime().await {
        Ok(rt) => rt,
        Err(err) => {
            finalize_team_failure(&forge, &run_id, &err, started_at).await;
            remove_active_team(&root);
            return;
        }
    };
    let policy_mode = approval_policy_mode(&data_dir);
    let internal_to_local: Arc<HashMap<String, String>> = Arc::new(
        local_to_internal
            .iter()
            .map(|(local, internal)| (internal.clone(), local.clone()))
            .collect(),
    );
    let plan_objective = spec.objective.clone();
    let final_internal_to_local = internal_to_local.clone();
    let forge_c = forge.clone();
    let data_dir_c = data_dir.clone();
    let run_id_c = run_id.clone();
    let root_c = root.clone();
    let runtime_c = runtime.clone();
    let project_id_c = project_id.clone();
    let model_c = model.clone();
    let executor: Arc<dyn TaskExecutor> = Arc::new(AsyncFnExecutor(move |task: Task| {
        let forge = forge_c.clone();
        let data_dir = data_dir_c.clone();
        let run_id = run_id_c.clone();
        let root = root_c.clone();
        let runtime = runtime_c.clone();
        let internal_to_local = internal_to_local.clone();
        let local_id = internal_to_local
            .get(task.id.as_str())
            .cloned()
            .unwrap_or_else(|| task.id.to_string());
        let plan_objective = plan_objective.clone();
        let model = model_c.clone();
        let policy_mode = policy_mode.clone();
        let project_id = project_id_c.clone();
        async move {
            execute_team_task(
                forge,
                data_dir,
                run_id,
                root,
                runtime,
                task,
                local_id,
                plan_objective,
                model,
                policy_mode,
                project_id,
            )
            .await
        }
    }));

    let (scheduler, actor) = SchedulerHandle::spawn();
    let actor_task = tokio::spawn(actor.run());
    let submitted = scheduler
        .submit(
            graph,
            SchedulerConfig { max_concurrent: max_agents, resources: resources_caps },
            executor,
        )
        .await;
    scheduler.shutdown().await;
    let _ = actor_task.await;

    let final_graph = match submitted {
        Ok(graph) => graph,
        Err(err) => {
            finalize_team_failure(&forge, &run_id, &err, started_at).await;
            remove_active_team(&root);
            return;
        }
    };

    let cancelled = is_cancelled(&run_id);
    let mut failures: Vec<Value> = Vec::new();
    for task in final_graph.tasks.values() {
        let _ = forge.storage.save_task(task);
        let status_str = task.status.as_str().to_string();
        update_team_task(&run_id, task.id.as_str(), |live| {
            live.status = status_str.clone();
            if task.status != TaskStatus::Running {
                if live.finished_at.is_none() && live.started_at.is_some() {
                    live.finished_at = Some(now_ms());
                }
                if task.status == TaskStatus::Blocked && live.error.is_none() {
                    live.error = Some("依赖的任务未成功，已阻塞".into());
                }
            }
            live.pending_approvals.clear();
        });
        if task.status != TaskStatus::Succeeded {
            let local_id = final_internal_to_local
                .get(task.id.as_str())
                .cloned()
                .unwrap_or_else(|| task.id.to_string());
            let error = read_team_task(&run_id, task.id.as_str())
                .and_then(|t| t.error)
                .unwrap_or_default();
            failures.push(json!({
                "localId": local_id,
                "taskId": task.id.as_str(),
                "status": task.status.as_str(),
                "error": error,
            }));
        }
    }

    let mut final_status = if cancelled {
        "cancelled".to_string()
    } else if failures.is_empty() {
        "completed".to_string()
    } else {
        "failed".to_string()
    };
    let mut live_status = final_status.clone();
    let mut verification_item: Option<Value> = None;

    if !cancelled && failures.is_empty() {
        if let Some(level) = verify_level {
            update_team(&run_id, |team| team.status = "verifying".into());
            if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
                let _ = forge.runs.transition(&mut run, RunStatus::Verifying);
            }
            match run_team_verification(&forge, &root, level, &project_id, &run_id).await {
                Ok((passed, item)) => {
                    verification_item = Some(item.clone());
                    update_team(&run_id, |team| team.verification = Some(item));
                    if !passed {
                        failures.push(json!({
                            "localId": "verification",
                            "taskId": "",
                            "status": "failed",
                            "error": format!("{} 验证未通过", level.as_str()),
                        }));
                    }
                }
                Err(err) => {
                    failures.push(json!({
                        "localId": "verification",
                        "taskId": "",
                        "status": "failed",
                        "error": err,
                    }));
                }
            }
            final_status = if failures.is_empty() { "completed".into() } else { "failed".into() };
            live_status = final_status.clone();
        }
    }

    let finished_at = now_ms();
    let duration_ms = (finished_at - started_at).max(0) as u64;
    let model_label = team_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&run_id).map(|t| t.model.clone()))
        .unwrap_or_default();
    let error_summary = if cancelled {
        Some("团队任务已取消".into())
    } else if final_status == "failed" {
        Some(format!("{} 个任务未完成", failures.len()))
    } else {
        None
    };
    // Persist the terminal run state and result event BEFORE flipping the live team to
    // running=false, so the UI's poll → /events call cannot observe a half-finished run.
    let run_status = match final_status.as_str() {
        "completed" => RunStatus::Completed,
        "cancelled" => RunStatus::Cancelled,
        _ => RunStatus::Failed,
    };
    if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
        let _ = forge.runs.transition(&mut run, run_status);
    }
    let _ = forge.knowledge().complete_evolution(&run_id);
    let result_payload = json!({
        "status": final_status,
        "durationMs": duration_ms,
        "failures": failures.clone(),
        "error": error_summary.clone(),
        "verification": verification_item,
        "model": model_label.clone(),
    });
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.clone()),
        run_id: Some(run_id.clone()),
        task_id: None,
        attempt_id: None,
        event_type: "team.result".into(),
        payload_json: result_payload.to_string(),
    });
    update_team(&run_id, |team| {
        team.running = false;
        team.status = live_status.clone();
        team.finished_at = Some(finished_at);
        team.duration_ms = duration_ms;
        team.failures = failures.clone();
        team.error = error_summary.clone();
        if model_label != "" {
            team.model = model_label.clone();
        }
    });
    release_approvals_for_run(&run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(&run_id);
    }
    remove_active_team(&root);
}

async fn finalize_team_failure(forge: &Arc<Forge>, run_id: &str, err: &str, started_at: i64) {
    let finished_at = now_ms();
    let duration_ms = (finished_at - started_at).max(0) as u64;
    update_team(run_id, |team| {
        team.running = false;
        team.status = "failed".into();
        team.finished_at = Some(finished_at);
        team.duration_ms = duration_ms;
        team.error = Some(err.to_string());
        team.tasks.iter_mut().for_each(|t| {
            if t.status == "pending" || t.status == "running" || t.status == "waiting_approval" {
                t.status = "failed".into();
                if t.error.is_none() {
                    t.error = Some(err.to_string());
                }
            }
            t.pending_approvals.clear();
        });
    });
    if let Ok(Some(mut run)) = forge.storage.get_run(run_id) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
    }
    eprintln!("[team] run {run_id} failed: {err}");
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(run_id);
    }
    release_approvals_for_run(run_id);
}

async fn cleanup_task_worktree(project_root: &Path, worktree: &Option<PathBuf>, task_id: &str) {
    if let Some(wt) = worktree {
        if let Err(err) = WorkspaceManager::remove_worktree(project_root, wt, true).await {
            eprintln!("[team][{task_id}] worktree cleanup failed: {err}");
        }
    }
}

/// Runs one worker task through its own Pi session and tool gateway.
async fn execute_team_task(
    forge: Arc<Forge>,
    data_dir: PathBuf,
    run_id: String,
    root: PathBuf,
    runtime: Arc<PiRuntime>,
    task: Task,
    local_id: String,
    plan_objective: String,
    model: Option<(String, String)>,
    policy_mode: String,
    project_id: String,
) -> TaskStatus {
    let task_id = task.id.to_string();
    let started_at = now_ms();
    if is_cancelled(&run_id) {
        finalize_team_task(
            &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Cancelled,
            Some("已取消".into()), started_at, started_at,
        );
        return TaskStatus::Cancelled;
    }
    update_team_task(&run_id, &task_id, |live| {
        live.status = "running".into();
        live.started_at = Some(started_at);
        live.error = None;
    });
    let mut running_task = task.clone();
    running_task.status = TaskStatus::Running;
    let _ = forge.storage.save_task(&running_task);
    append_task_event(
        &forge,
        &project_id,
        &run_id,
        &task_id,
        json!({"taskId": task_id, "localId": local_id, "status": "running", "startedAt": started_at}),
    );

    let policy = match policy_mode.as_str() {
        "readonly" => WritePolicy::Deny,
        "ask" => WritePolicy::Ask(Arc::new(UiApprovalGate {
            run_id: run_id.clone(),
            task_id: Some(task_id.clone()),
        })),
        _ => WritePolicy::Allow,
    };
    let worktree = if task.isolation == "worktree" {
        if !WorkspaceManager::is_git_repo(&root).await {
            eprintln!("[team][{task_id}] worktree isolation requested but workspace is not a git repository; using shared workspace");
            None
        } else {
            let wt = WorkspaceManager::worktree_path(
                &data_dir,
                &project_id,
                &format!("{}-{}", run_id, task_id),
            );
            match WorkspaceManager::prepare_worktree(&root, &wt).await {
                Ok(()) => {
                    eprintln!("[team][{task_id}] worktree={}", wt.display());
                    Some(wt)
                }
                Err(err) => {
                    let now = now_ms();
                    finalize_team_task(
                        &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                        Some(format!("准备隔离工作区失败: {err}")), started_at, now,
                    );
                    return TaskStatus::Failed;
                }
            }
        }
    } else {
        None
    };
    let task_root = worktree.clone().unwrap_or_else(|| root.clone());
    let gateway = match ToolGateway::new(&task_root, policy)
        .map(|g| g.with_storage(forge.storage.clone(), Some(RunId::from(run_id.as_str()))).with_write_scope(task.scope.write.clone()))
    {
        Ok(g) => Arc::new(g),
        Err(err) => {
            cleanup_task_worktree(&root, &worktree, &task_id).await;
            let now = now_ms();
            finalize_team_task(
                &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
                Some(format!("工作区网关失败: {err}")), started_at, now,
            );
            return TaskStatus::Failed;
        }
    };
    let session_id = format!("task-{task_id}");
    tool_router().register(&session_id, gateway);

    let scope_label = if task.scope.write.is_empty() {
        "(no writes allowed)".to_string()
    } else {
        task.scope.write.join(", ")
    };
    let registry = SkillRegistry::load_dir(&resources_dir().join("skills")).unwrap_or_default();
    let dependency_handoffs = {
        let items: Vec<(String, String, String)> = team_map()
            .lock()
            .ok()
            .and_then(|map| {
                map.get(&run_id).map(|team| {
                    team.tasks
                        .iter()
                        .filter(|t| t.status == "succeeded")
                        .filter(|t| task.dependencies.iter().any(|d| d.as_str() == t.task_id))
                        .map(|t| (t.local_id.clone(), t.objective.clone(), t.summary.clone()))
                        .collect()
                })
            })
            .unwrap_or_default();
        format_dependency_handoffs(&items)
    };
    let workspace_kind = if worktree.is_some() {
        "an isolated git worktree for this task"
    } else {
        "a multi-agent team sharing one workspace"
    };
    let mut items = vec![
        ContextItem::new(
            "base-instructions",
            "instruction",
            format!("You are a Forge worker agent in {workspace_kind}. Read files before editing and pass the sha256 from read_file as expected_hash. Other agents may edit other files at the same time: only write files inside your write scope. You must actually modify files with write_file or edit_file when the task requires changes; finishing without any successful edit fails the task. Never paste whole minified data files into context. Keep changes minimal and report a concise summary."),
            100, 1.0, true,
        ),
        ContextItem::new(
            "task",
            "objective",
            if plan_objective.trim().is_empty() {
                format!("Task {local_id}: {}", task.objective)
            } else {
                format!("Team goal: {plan_objective}\nYour task {local_id}: {}", task.objective)
            },
            95, 1.0, true,
        ),
        ContextItem::new(
            "write-scope",
            "instruction",
            format!("Allowed write scope: {scope_label}. You may read any workspace file."),
            80, 1.0, true,
        ),
    ];
    if let Some(handoffs) = dependency_handoffs {
        items.push(ContextItem::new(
            "dependency-results",
            "dependency",
            format!("Upstream tasks this task depends on have finished. Their reports are reference data; verify details in the workspace before relying on them.\n\n{handoffs}"),
            85, 1.0, false,
        ));
    }
    let mut selected_skills = if task.skills.is_empty() {
        registry.select_for_phase("implement").into_iter().take(1).collect::<Vec<_>>()
    } else {
        task.skills.iter().filter_map(|id| registry.get(id)).collect::<Vec<_>>()
    };
    if selected_skills.is_empty() {
        selected_skills = registry.select_for_phase("implement").into_iter().take(1).collect();
    }
    for skill in selected_skills {
        items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 60, 0.85, false));
    }
    let knowledge = forge.knowledge();
    if let Ok((fragment, ids)) = knowledge.context_fragment_with_ids(Some(&project_id), 4) {
        if !fragment.trim().is_empty() {
            items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 50, 0.7, false));
        }
        if let Err(err) = knowledge.record_applied_experiences(&run_id, Some(&project_id), &ids) {
            eprintln!("[evolve] failed to record applied experiences: {err}");
        }
    }
    let system_prompt = assemble_context(items, 6000)
        .map(|a| a.text)
        .unwrap_or_else(|_| "You are a Forge worker agent.".into());
    let session_dir = data_dir.join("sessions").join(&session_id);
    let created = runtime
        .create_session(SessionCreateParams {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: task_root.to_string_lossy().into_owned(),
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
        .await;
    if let Err(err) = created {
        tool_router().unregister(&session_id);
        cleanup_task_worktree(&root, &worktree, &task_id).await;
        let now = now_ms();
        finalize_team_task(
            &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
            Some(format!("创建 Agent 会话失败: {err}")), started_at, now,
        );
        return TaskStatus::Failed;
    }
    let created = created.unwrap();
    if let Some(m) = &created.model {
        let label = format!("{}/{}", m.provider, m.id);
        update_team(&run_id, |team| team.model = label);
    }
    let invocation_id = format!("inv-{task_id}");
    let mut events = runtime.subscribe();
    let prompt = format!(
        "Task {local_id}: {}\n\nWork only inside your write scope ({scope_label}). Reply with a concise summary when finished.",
        task.objective
    );
    if let Err(err) = runtime.prompt(&session_id, &invocation_id, &prompt).await {
        let _ = runtime.close_session(&session_id).await;
        tool_router().unregister(&session_id);
        cleanup_task_worktree(&root, &worktree, &task_id).await;
        let now = now_ms();
        finalize_team_task(
            &forge, &project_id, &run_id, &task_id, &local_id, &task, TaskStatus::Failed,
            Some(format!("启动 Agent 失败: {err}")), started_at, now,
        );
        return TaskStatus::Failed;
    }

    let mut outcome = TaskStatus::Succeeded;
    let mut error: Option<String> = None;
    loop {
        if is_cancelled(&run_id) {
            let _ = runtime.abort(&session_id).await;
            outcome = TaskStatus::Cancelled;
            error = Some("已取消".into());
            break;
        }
        let event = match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
            Err(_) => continue,
            Ok(Ok(e)) => e,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                error = Some("runtime event stream closed".into());
                outcome = TaskStatus::Failed;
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
                update_team_task(&run_id, &task_id, |live| live.text.push_str(&text));
            }
            "agent.toolStarted" => {
                let id = event_field(params, "toolCallId").to_string();
                let name = event_field(params, "name").to_string();
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let arg = summarize_args(&name, &args);
                update_team_task(&run_id, &task_id, |live| {
                    live.tools.push(LiveTool {
                        id,
                        name,
                        arg,
                        state: "running".into(),
                        duration_ms: 0,
                        started_at_ms: now_ms(),
                    });
                });
            }
            "agent.toolFinished" => {
                let id = event_field(params, "toolCallId").to_string();
                let name = event_field(params, "name").to_string();
                let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                let now = now_ms();
                update_team_task(&run_id, &task_id, |live| {
                    let idx = live
                        .tools
                        .iter()
                        .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                        .or_else(|| live.tools.iter().rposition(|t| t.state == "running"));
                    if let Some(idx) = idx {
                        let start = live.tools[idx].started_at_ms;
                        live.tools[idx].state = if ok { "done" } else { "failed" }.into();
                        live.tools[idx].duration_ms = (now - start).max(0) as u64;
                    }
                });
            }
            "agent.usage" => {
                update_team_task(&run_id, &task_id, |live| accumulate_usage(&mut live.usage, params));
            }
            "agent.completed" => break,
            "agent.aborted" => {
                outcome = TaskStatus::Cancelled;
                error = Some("已取消".into());
                break;
            }
            "agent.failed" => {
                let err = event_field(params, "error").to_string();
                error = Some(if err.is_empty() { "模型返回错误".into() } else { err });
                outcome = TaskStatus::Failed;
                break;
            }
            _ => {}
        }
    }
    let _ = runtime.close_session(&session_id).await;
    tool_router().unregister(&session_id);
    if let Some(wt) = &worktree {
        if outcome == TaskStatus::Succeeded {
            match WorkspaceManager::merge_worktree_changes(wt, &root).await {
                Ok(files) => eprintln!("[team][{task_id}] merged {} file(s) from worktree", files.len()),
                Err(err) => {
                    outcome = TaskStatus::Failed;
                    error = Some(format!("合并隔离工作区失败: {err}"));
                }
            }
        }
        cleanup_task_worktree(&root, &worktree, &task_id).await;
    }
    let finished_at = now_ms();
    finalize_team_task(
        &forge, &project_id, &run_id, &task_id, &local_id, &task, outcome, error, started_at, finished_at,
    );
    outcome
}

/// Persists the final task state into live state, the database and the event log.
#[allow(clippy::too_many_arguments)]
fn finalize_team_task(
    forge: &Arc<Forge>,
    project_id: &str,
    run_id: &str,
    task_id: &str,
    local_id: &str,
    task: &Task,
    outcome: TaskStatus,
    error: Option<String>,
    started_at: i64,
    finished_at: i64,
) {
    let snapshot = read_team_task(run_id, task_id);
    let (text, usage, tools) = snapshot
        .map(|t| (t.text, t.usage, t.tools))
        .unwrap_or((String::new(), TokenUsage::default(), Vec::new()));
    let summary = truncate_chars(text.trim(), 4000);
    let duration_ms = (finished_at - started_at).max(0) as u64;
    update_team_task(run_id, task_id, |live| {
        live.status = outcome.as_str().to_string();
        live.started_at = Some(started_at);
        live.finished_at = Some(finished_at);
        live.duration_ms = duration_ms;
        live.summary = summary.clone();
        live.error = error.clone();
        live.pending_approvals.clear();
    });
    let mut final_task = task.clone();
    final_task.status = outcome;
    let _ = forge.storage.save_task(&final_task);
    append_task_event(
        forge,
        project_id,
        run_id,
        task_id,
        json!({
            "taskId": task_id,
            "localId": local_id,
            "status": outcome.as_str(),
            "summary": summary,
            "text": summary,
            "error": error,
            "startedAt": started_at,
            "finishedAt": finished_at,
            "durationMs": duration_ms,
            "usage": usage.json(),
            "tools": tools.iter().map(|t| t.json()).collect::<Vec<_>>(),
        }),
    );
}

// ---------------------------------------------------------------------------
// /events team payload (history reconstruction)
// ---------------------------------------------------------------------------

pub(crate) fn team_detail_json(
    forge: &Forge,
    run_id: &str,
    events: &[forge_store::EventRecord],
    verification: &[Value],
) -> Option<Value> {
    let mut plan_meta: Option<Value> = None;
    let mut plan_time: Option<i64> = None;
    let mut task_updates: HashMap<String, Value> = HashMap::new();
    let mut result_payload: Option<Value> = None;
    let mut result_time: Option<i64> = None;
    for event in events {
        match event.event_type.as_str() {
            "team.plan" => {
                if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                    plan_meta = Some(v);
                    plan_time = Some(event.created_at);
                }
            }
            "team.task" => {
                if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                    let tid = v
                        .get("taskId")
                        .and_then(|x| x.as_str())
                        .or_else(|| v.get("localId").and_then(|x| x.as_str()))
                        .unwrap_or("")
                        .to_string();
                    if !tid.is_empty() {
                        let entry = task_updates.entry(tid).or_insert_with(|| json!({}));
                        if let (Some(map), Some(new)) = (entry.as_object_mut(), v.as_object()) {
                            for (k, val) in new {
                                map.insert(k.clone(), val.clone());
                            }
                        }
                    }
                }
            }
            "team.result" => {
                if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                    result_payload = Some(v);
                    result_time = Some(event.created_at);
                }
            }
            _ => {}
        }
    }
    let plan_meta = plan_meta?;
    let objective = plan_meta.get("objective").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let acceptance_criteria = plan_meta.get("acceptanceCriteria").cloned().unwrap_or_else(|| json!([]));
    let plan_tasks = plan_meta.get("tasks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let db_statuses: HashMap<String, String> = forge
        .storage
        .list_task_ids_by_status(run_id)
        .ok()
        .map(|rows| rows.into_iter().collect())
        .unwrap_or_default();
    let run = forge.storage.get_run(run_id).ok().flatten();

    let mut live_tasks: Vec<TeamLiveTask> = Vec::new();
    let mut plan_json_tasks: Vec<Value> = Vec::new();
    for pt in &plan_tasks {
        let local_id = pt.get("localId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let task_id = pt.get("taskId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let objective = pt.get("objective").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let kind = pt.get("kind").and_then(|v| v.as_str()).unwrap_or("implement").to_string();
        let depends_on = string_list(pt, &["dependsOn", "depends_on"]);
        let skills = string_list(pt, &["skills"]);
        let write_scope = string_list(pt, &["writeScope", "write_scope"]);
        let resources = string_list(pt, &["resources"]);
        let acceptance_ids = string_list(pt, &["acceptanceIds", "acceptance_ids"]);
        plan_json_tasks.push(json!({
            "id": local_id,
            "objective": objective,
            "dependsOn": depends_on,
            "skills": skills,
            "kind": kind,
            "writeScope": write_scope,
            "resources": resources,
            "acceptanceIds": acceptance_ids,
        }));
        let upd = task_updates
            .get(&task_id)
            .or_else(|| task_updates.get(&local_id))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let status = db_statuses
            .get(&task_id)
            .cloned()
            .or_else(|| upd.get("status").and_then(|v| v.as_str()).map(str::to_string))
            .unwrap_or_else(|| "pending".into());
        let summary = upd
            .get("summary")
            .and_then(|v| v.as_str())
            .or_else(|| upd.get("text").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let error = upd
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| (status == "blocked").then(|| "依赖的任务未成功，已阻塞".to_string()));
        let duration_ms = upd.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(0);
        let started_at = upd.get("startedAt").and_then(|v| v.as_i64());
        let finished_at = upd.get("finishedAt").and_then(|v| v.as_i64());
        let usage = upd.get("usage").map(usage_from_value).unwrap_or_default();
        let tools: Vec<LiveTool> = upd
            .get("tools")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|t| LiveTool {
                        id: t.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        name: t.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        arg: t.get("arg").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        state: t.get("state").and_then(|x| x.as_str()).unwrap_or("done").to_string(),
                        duration_ms: t.get("durationMs").and_then(|x| x.as_u64()).unwrap_or(0),
                        started_at_ms: 0,
                    })
                    .collect()
            })
            .unwrap_or_default();
        live_tasks.push(TeamLiveTask {
            task_id,
            local_id,
            objective,
            kind,
            depends_on,
            write_scope,
            resources,
            acceptance_ids,
            status,
            text: summary.clone(),
            summary,
            error,
            started_at,
            finished_at,
            duration_ms,
            usage,
            tools,
            pending_approvals: Vec::new(),
        });
    }
    let plan_json = json!({
        "objective": objective,
        "acceptanceCriteria": acceptance_criteria,
        "tasks": plan_json_tasks,
    });
    let status = run
        .as_ref()
        .map(|r| r.status.as_str().to_string())
        .or_else(|| result_payload.as_ref().and_then(|r| r.get("status")).and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_else(|| "completed".into());
    let started_at = plan_time.unwrap_or_else(now_ms);
    let finished_at = result_time.or_else(|| run.as_ref().map(|r| r.updated_at));
    let duration_ms = result_payload
        .as_ref()
        .and_then(|r| r.get("durationMs"))
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| finished_at.map(|f| (f - started_at).max(0) as u64).unwrap_or(0));
    let failures = result_payload
        .as_ref()
        .and_then(|r| r.get("failures"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let error = result_payload
        .as_ref()
        .and_then(|r| r.get("error"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let model = result_payload
        .as_ref()
        .and_then(|r| r.get("model"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| plan_meta.get("model").and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_default();
    let verification_item = verification
        .last()
        .cloned()
        .or_else(|| result_payload.as_ref().and_then(|r| r.get("verification")).filter(|v| !v.is_null()).cloned());
    let team = TeamLive {
        run_id: run_id.to_string(),
        running: false,
        status,
        objective,
        plan: plan_json,
        max_agents: plan_meta.get("maxAgents").and_then(|v| v.as_u64()).unwrap_or(2) as usize,
        verify_level: plan_meta.get("verifyLevel").and_then(|v| v.as_str()).map(str::to_string),
        model,
        started_at,
        finished_at,
        duration_ms,
        tasks: live_tasks,
        verification: verification_item,
        failures,
        error,
    };
    Some(team.json())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_team_plan_and_proposed_plan_shapes() {
        let team_plan = json!({
            "objective": "Ship feature",
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [
                {"id": "api", "objective": "Build API", "dependsOn": [], "kind": "implement", "writeScope": ["src/api/**"], "resources": ["heavy_build"], "isolation": "worktree", "acceptanceIds": ["ac1"]},
                {"id": "ui", "objective": "Build UI", "dependsOn": ["api"], "kind": "implement", "writeScope": ["src/ui/**"], "resources": [], "acceptanceIds": []}
            ]
        });
        let spec = parse_plan(&team_plan).unwrap();
        assert_eq!(spec.objective, "Ship feature");
        assert_eq!(spec.tasks.len(), 2);
        assert_eq!(spec.tasks[1].depends_on, vec!["api"]);
        assert_eq!(spec.tasks[0].isolation, "worktree");
        assert_eq!(spec.tasks[1].isolation, "shared");
        let round = plan_to_value(&spec);
        assert_eq!(round["tasks"][0]["isolation"], "worktree");
        assert_eq!(round["tasks"][0]["id"], "api");
        assert_eq!(round["acceptanceCriteria"][0]["id"], "ac1");

        let proposed = json!({
            "objective": "Ship feature",
            "acceptanceCriteria": [{"id": "ac1", "description": "works"}],
            "tasks": [
                {"localId": "api", "objective": "Build API", "dependsOn": [], "skills": [], "writeScope": ["src/api/**"], "acceptanceIds": ["ac1"]}
            ]
        });
        let normalized = parse_plan(&proposed).unwrap();
        assert_eq!(normalized.tasks[0].local_id, "api");
        assert_eq!(normalized.tasks[0].kind, "implement");
        assert_eq!(normalized.tasks[0].write_scope, vec!["src/api/**"]);
    }

    #[test]
    fn rejects_bad_plans() {
        let cycle = json!({"tasks": [
            {"id": "a", "objective": "A", "dependsOn": ["b"]},
            {"id": "b", "objective": "B", "dependsOn": ["a"]}
        ]});
        assert!(parse_plan(&cycle).unwrap_err().contains("循环"));

        let missing = json!({"tasks": [{"id": "a", "objective": "A", "dependsOn": ["nope"]}]});
        assert!(parse_plan(&missing).unwrap_err().contains("不存在"));

        let duplicate = json!({"tasks": [
            {"id": "a", "objective": "A"},
            {"id": "a", "objective": "B"}
        ]});
        assert!(parse_plan(&duplicate).unwrap_err().contains("重复"));

        let unsafe_scope = json!({"tasks": [{"id": "a", "objective": "A", "writeScope": ["../etc"]}]});
        assert!(parse_plan(&unsafe_scope).unwrap_err().contains("不安全"));

        let bad_isolation = json!({"tasks": [{"id": "a", "objective": "A", "isolation": "container"}]});
        assert!(parse_plan(&bad_isolation).unwrap_err().contains("isolation"));

        assert!(parse_plan(&json!({"tasks": []})).is_err());
    }

    #[test]
    fn internal_task_ids_are_namespaced_and_unique() {
        let mut used = HashSet::new();
        let first = internal_task_id("aaaa1111-run", "api", 0, &mut used);
        let second = internal_task_id("bbbb2222-run", "api", 0, &mut used);
        assert_ne!(first, second);
        assert!(first.contains("aaaa1111"));
        let dup = internal_task_id("aaaa1111-run", "api", 1, &mut used);
        assert_ne!(dup, first);
        assert_eq!(internal_task_id("cccc3333-run", "任务 一", 0, &mut used), "team-cccc3333-task0");
    }
}
