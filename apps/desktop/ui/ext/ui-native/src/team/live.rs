use super::*;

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
    pub(crate) agent: Option<String>,
    pub(crate) changed_files: Vec<String>,
    pub(crate) contracts: Vec<String>,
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
    pub(crate) pending_question: Option<PendingQuestion>,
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
            "agent": self.agent,
            "changedFiles": self.changed_files,
            "contracts": self.contracts,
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
            "pendingQuestion": self.pending_question.as_ref().map(|q| q.json()),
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
    pub(crate) change_set: Option<Value>,
    pub(crate) dirty_at_start: Vec<String>,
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
            "changeSet": self.change_set,
            "dirtyAtStart": self.dirty_at_start,
        })
    }
}

pub(crate) fn active_teams() -> &'static Mutex<HashMap<String, String>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn remove_active_team(root: &Path) {
    if let Ok(mut map) = active_teams().lock() {
        map.remove(&root.to_string_lossy().to_string());
    }
}

pub(crate) fn team_map() -> &'static Mutex<HashMap<String, TeamLive>> {
    static MAP: OnceLock<Mutex<HashMap<String, TeamLive>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn update_team(run_id: &str, f: impl FnOnce(&mut TeamLive)) {
    if let Ok(mut map) = team_map().lock() {
        if let Some(team) = map.get_mut(run_id) {
            f(team);
        }
    }
}

pub(crate) fn update_team_task(run_id: &str, task_id: &str, f: impl FnOnce(&mut TeamLiveTask)) {
    update_team(run_id, |team| {
        if let Some(task) = team.tasks.iter_mut().find(|t| t.task_id == task_id) {
            f(task);
        }
    });
}

pub(crate) fn read_team_task(run_id: &str, task_id: &str) -> Option<TeamLiveTask> {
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

pub(crate) fn task_add_pending_question(run_id: &str, task_id: &str, pending: PendingQuestion) {
    update_team(run_id, |team| {
        if let Some(task) = team.tasks.iter_mut().find(|t| t.task_id == task_id || t.local_id == task_id) {
            task.pending_question = Some(pending);
        }
    });
}

pub(crate) fn task_clear_pending_question(run_id: &str, task_id: &str, question_id: &str) {
    update_team(run_id, |team| {
        if let Some(task) = team.tasks.iter_mut().find(|t| t.task_id == task_id || t.local_id == task_id) {
            if task.pending_question.as_ref().map(|q| q.id == question_id).unwrap_or(false) {
                task.pending_question = None;
            }
        }
    });
}

pub(crate) fn append_task_event(forge: &Forge, project_id: &str, run_id: &str, task_id: &str, payload: Value) {
    let _ = forge.storage.append_event(NewEvent {
        project_id: Some(project_id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: Some(task_id.to_string()),
        attempt_id: None,
        event_type: "team.task".into(),
        payload_json: payload.to_string(),
    });
}

pub(crate) fn changed_paths_for_run(forge: &Forge, run_id: &str) -> Vec<String> {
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

pub(crate) async fn run_team_verification(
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

/// Uncommitted/untracked paths already present when the team run started.
pub(crate) fn dirty_paths_at_start(snapshot: &forge_domain::ProjectSnapshot) -> Vec<String> {
    let Some(git) = snapshot.git.as_ref() else {
        return Vec::new();
    };
    let mut paths = git.dirty_paths.clone();
    for path in &git.untracked_paths {
        if !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths
}

/// Captures the end snapshot, diffs it against the start snapshot, records a
/// `run.change_set` event and returns the payload (also stored in team.result).
pub(crate) fn capture_team_change_set(
    storage: &Arc<forge_store::Storage>,
    object_store: &forge_artifacts::ObjectStore,
    project_id: &str,
    run_id: &str,
    start: &forge_domain::ProjectSnapshot,
    root: &Path,
) -> Option<Value> {
    let end = match object_store.capture_snapshot(
        &forge_domain::ProjectId::from(project_id),
        root,
        &forge_artifacts::CaptureOptions {
            mode: forge_domain::SnapshotCaptureMode::Incremental,
            include_ignored: false,
            parent: Some(start.id.clone()),
        },
    ) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            eprintln!("[team] final snapshot unavailable: {err}");
            return None;
        }
    };
    let diff = match object_store.diff_snapshots(start.id.as_str(), end.id.as_str()) {
        Ok(diff) => diff,
        Err(err) => {
            eprintln!("[team] snapshot diff unavailable: {err}");
            return None;
        }
    };
    let dirty_at_start = dirty_paths_at_start(start);
    let payload = json!({
        "startSnapshotId": start.id.as_str(),
        "endSnapshotId": end.id.as_str(),
        "fingerprint": diff.fingerprint,
        "changes": diff.changes,
        "dirtyAtStart": dirty_at_start,
    });
    if let Err(err) = storage.append_event(NewEvent {
        project_id: Some(project_id.to_string()),
        run_id: Some(run_id.to_string()),
        task_id: None,
        attempt_id: None,
        event_type: "run.change_set".into(),
        payload_json: payload.to_string(),
    }) {
        eprintln!("[team] failed to record change set event: {err}");
    }
    Some(payload)
}

// ---------------------------------------------------------------------------
// Route: /team/plan (planner agent)
// ---------------------------------------------------------------------------
