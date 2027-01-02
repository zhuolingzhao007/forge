use async_trait::async_trait;
use crate::{now_ms, read_u64};
use forge_tools::{
    ApprovalGate, ApprovalRequest, PlanApprovalGate, PlanDecision, UserQuestionGate,
    UserQuestionRequest,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use forge_protocol::desktop::LiveQuery;
pub(crate) use forge_runtime::session::TokenUsage;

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
    pub(crate) output: String,
    pub(crate) error: String,
    pub(crate) diff: String,
    pub(crate) path: String,
}

impl LiveTool {
    pub(crate) fn json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "arg": self.arg,
            "state": self.state, "durationMs": self.duration_ms,
            "output": self.output, "error": self.error, "diff": self.diff, "path": self.path,
        })
    }
}

/// Chronological assistant output: reply text, reasoning, a tool call (index into `tools`),
/// or a context-compaction marker.
#[derive(Clone)]
pub(crate) enum LiveSegment {
    Text(String),
    Thinking(String),
    Tool(usize),
    Compaction(LiveCompaction),
}

#[derive(Clone)]
pub(crate) struct LiveCompaction {
    pub(crate) reason: String,
    pub(crate) tokens_before: u64,
    pub(crate) summary: String,
    pub(crate) aborted: bool,
    pub(crate) error_message: Option<String>,
    pub(crate) done: bool,
}

impl LiveCompaction {
    fn json(&self) -> Value {
        json!({
            "type": "compaction",
            "reason": self.reason,
            "tokensBefore": self.tokens_before,
            "summary": self.summary,
            "aborted": self.aborted,
            "errorMessage": self.error_message,
            "done": self.done,
        })
    }
}

impl LiveSegment {
    fn json(&self, tools: &[LiveTool]) -> Option<Value> {
        match self {
            LiveSegment::Text(text) => Some(json!({"type": "text", "text": text})),
            LiveSegment::Thinking(text) => Some(json!({"type": "thinking", "text": text})),
            LiveSegment::Tool(index) => tools.get(*index).map(|tool| {
                json!({
                    "type": "tool",
                    "toolCallId": tool.id,
                    "name": tool.name,
                    "arg": tool.arg,
                    "state": tool.state,
                    "durationMs": tool.duration_ms,
                })
            }),
            LiveSegment::Compaction(compaction) => Some(compaction.json()),
        }
    }
}

pub(crate) fn usage_json(usage: &TokenUsage) -> Value {
    json!({
        "input": usage.input, "output": usage.output,
        "cacheRead": usage.cache_read, "cacheWrite": usage.cache_write,
        "total": usage.total_tokens(), "costUsd": usage.cost_usd,
    })
}

#[allow(dead_code)]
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

#[derive(Clone)]
pub(crate) struct PendingApproval {
    pub(crate) id: String,
    pub(crate) tool: String,
    pub(crate) path: String,
    pub(crate) summary: String,
    pub(crate) detail: String,
}

impl PendingApproval {
    pub(crate) fn json(&self) -> Value {
        json!({"id": self.id, "tool": self.tool, "path": self.path, "summary": self.summary, "detail": self.detail})
    }
}

#[derive(Clone)]
pub(crate) struct PendingQuestion {
    pub(crate) id: String,
    pub(crate) question: String,
    pub(crate) options: Vec<String>,
    pub(crate) allow_free_text: bool,
}

impl PendingQuestion {
    pub(crate) fn json(&self) -> Value {
        json!({
            "id": self.id,
            "question": self.question,
            "options": self.options,
            "allowFreeText": self.allow_free_text,
        })
    }
}

#[derive(Clone)]
pub(crate) struct PendingPlan {
    pub(crate) id: String,
    pub(crate) plan: Value,
}

impl PendingPlan {
    pub(crate) fn json(&self) -> Value {
        json!({"id": self.id, "plan": self.plan})
    }
}

#[derive(Clone)]
pub(crate) struct LiveRun {
    pub(crate) running: bool,
    pub(crate) save_failed: bool,
    revision: u64,
    pub(crate) status: String,
    pub(crate) text: String,
    pub(crate) segments: Vec<LiveSegment>,
    pub(crate) tools: Vec<LiveTool>,
    pub(crate) error: Option<String>,
    pub(crate) usage: TokenUsage,
    pub(crate) model: String,
    /// Latest `getContextUsage()` payload from Pi (`{tokens, contextWindow, percent}`).
    pub(crate) context_usage: Option<Value>,
    pub(crate) session_id: String,
    pub(crate) thread_id: String,
    pub(crate) started_at: i64,
    pub(crate) finished_at: Option<i64>,
    pub(crate) pending_approval: Option<PendingApproval>,
    pub(crate) pending_question: Option<PendingQuestion>,
    pub(crate) pending_plan: Option<PendingPlan>,
    pub(crate) mission_id: Option<String>,
}

impl LiveRun {
    pub(crate) fn new(session_id: String, thread_id: String) -> Self {
        Self {
            running: true,
            save_failed: false,
            revision: 1,
            status: "正在启动 Agent…".into(),
            text: String::new(),
            segments: Vec::new(),
            tools: Vec::new(),
            error: None,
            usage: TokenUsage::default(),
            model: String::new(),
            context_usage: None,
            session_id,
            thread_id,
            started_at: now_ms(),
            finished_at: None,
            pending_approval: None,
            pending_question: None,
            pending_plan: None,
            mission_id: None,
        }
    }

    /// Appends a reply delta, coalescing consecutive text into one chronological segment.
    pub(crate) fn push_text(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.text.push_str(delta);
        match self.segments.last_mut() {
            Some(LiveSegment::Text(text)) => text.push_str(delta),
            _ => self.segments.push(LiveSegment::Text(delta.to_string())),
        }
    }

    /// Appends a reasoning delta, coalescing consecutive thinking into one segment.
    pub(crate) fn push_thinking(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        match self.segments.last_mut() {
            Some(LiveSegment::Thinking(text)) => text.push_str(delta),
            _ => self.segments.push(LiveSegment::Thinking(delta.to_string())),
        }
    }

    pub(crate) fn push_tool(&mut self, tool: LiveTool) {
        self.segments.push(LiveSegment::Tool(self.tools.len()));
        self.tools.push(tool);
    }

    pub(crate) fn push_compaction(&mut self, compaction: LiveCompaction) {
        self.segments.push(LiveSegment::Compaction(compaction));
    }

    /// Completes the pending compaction segment (or appends one if the start event was missed).
    pub(crate) fn finish_compaction(
        &mut self,
        reason: &str,
        tokens_before: u64,
        summary: String,
        aborted: bool,
        error_message: Option<String>,
    ) {
        for segment in self.segments.iter_mut().rev() {
            if let LiveSegment::Compaction(compaction) = segment {
                if !compaction.done {
                    compaction.reason = reason.to_string();
                    compaction.tokens_before = tokens_before;
                    compaction.summary = summary;
                    compaction.aborted = aborted;
                    compaction.error_message = error_message;
                    compaction.done = true;
                    return;
                }
                break;
            }
        }
        self.segments.push(LiveSegment::Compaction(LiveCompaction {
            reason: reason.to_string(),
            tokens_before,
            summary,
            aborted,
            error_message,
            done: true,
        }));
    }

    /// Chronological segments serialized with each tool's current state.
    pub(crate) fn segments_json(&self) -> Vec<Value> {
        self.segments
            .iter()
            .filter_map(|segment| segment.json(&self.tools))
            .collect()
    }

    pub(crate) fn json(&self) -> Value {
        let elapsed = self.finished_at.unwrap_or_else(now_ms) - self.started_at;
        json!({
            "running": self.running,
            "saveFailed": self.save_failed,
            "revision": self.revision,
            "status": self.status,
            "text": self.text,
            "segments": self.segments_json(),
            "tools": self.tools.iter().map(|t| t.json()).collect::<Vec<_>>(),
            "error": self.error,
            "usage": usage_json(&self.usage),
            "contextUsage": self.context_usage,
            "model": self.model,
            "sessionId": self.session_id,
            "threadId": self.thread_id,
            "missionId": self.mission_id,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "elapsedMs": elapsed.max(0),
            "pendingApproval": self.pending_approval.as_ref().map(|p| p.json()),
            "pendingQuestion": self.pending_question.as_ref().map(|q| q.json()),
            "pendingPlan": self.pending_plan.as_ref().map(|p| p.json()),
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
            live.revision += 1;
            drop(map);
            crate::ui_sync::runs_changed();
        }
    }
}

#[cfg(test)]
pub(crate) fn insert_live_run(run_id: &str, session_id: String, thread_id: String, status: &str) {
    if let Ok(mut map) = live_map().lock() {
        let mut live = LiveRun::new(session_id, thread_id);
        live.status = status.to_string();
        map.insert(run_id.to_string(), live);
    }
}

pub(crate) fn live_json() -> Value {
    let map = live_map().lock().unwrap();
    let obj: serde_json::Map<String, Value> = map.iter().map(|(id, l)| (id.clone(), l.json())).collect();
    Value::Object(obj)
}

pub(crate) fn live_snapshot(params: Value) -> Result<Value, String> {
    let query: LiveQuery = serde_json::from_value(params).map_err(|e| format!("invalid /live query: {e}"))?;
    let Some(ids) = query.run_ids else {
        return Ok(json!({"runs": live_json()}));
    };
    let since = query.since.unwrap_or_default();
    let mut result = json!({"runs": {}, "unchanged": {}});
    let mut changed = Vec::new();
    {
        let map = live_map().lock().map_err(|e| e.to_string())?;
        for id in ids {
            let Some(run) = map.get(&id) else { continue };
            // Terminal frames must be retried until the UI confirms durable state via /events.
            if run.running && since.get(&id) == Some(&run.revision) {
                result["unchanged"][id] = json!((now_ms() - run.started_at).max(0));
            } else {
                changed.push((id, run.clone()));
            }
        }
    }
    for (id, run) in changed {
        result["runs"][id] = run.json();
    }
    Ok(result)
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

#[derive(Debug)]
pub(crate) struct ApprovalDecision {
    pub(crate) allow: bool,
    pub(crate) remember: bool,
}

pub(crate) struct PendingEntry {
    pub(crate) run_id: String,
    pub(crate) sender: tokio::sync::oneshot::Sender<ApprovalDecision>,
}

pub(crate) fn pending_approvals() -> &'static Mutex<HashMap<String, PendingEntry>> {
    static MAP: OnceLock<Mutex<HashMap<String, PendingEntry>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn decide_pending_approval(id: &str, allow: bool, remember: bool) -> bool {
    let entry = pending_approvals().lock().ok().and_then(|mut map| map.remove(id));
    match entry {
        Some(entry) => {
            let _ = entry.sender.send(ApprovalDecision { allow, remember });
            true
        }
        None => false,
    }
}

pub(crate) struct UiApprovalGate {
    pub(crate) run_id: String,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) thread_id: Option<String>,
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
            detail: request.detail.clone().unwrap_or_default(),
        };
        update_live(&self.run_id, |l| l.pending_approval = Some(pending));
        let decision = match tokio::time::timeout(Duration::from_secs(600), rx).await {
            Ok(Ok(v)) => v,
            _ => ApprovalDecision { allow: false, remember: false },
        };
        if let Ok(mut map) = pending_approvals().lock() {
            map.remove(&id);
        }
        update_live(&self.run_id, |l| l.pending_approval = None);
        if decision.allow && decision.remember {
            if let (Some(data_dir), Some(thread_id)) = (&self.data_dir, &self.thread_id) {
                crate::approvals::remember(data_dir, thread_id, request);
            }
        }
        decision.allow
    }
}

pub(crate) fn release_approvals_for_run(run_id: &str) {
    if let Ok(mut map) = pending_approvals().lock() {
        let ids: Vec<String> = map.iter().filter(|(_, e)| e.run_id == run_id).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some(entry) = map.remove(&id) {
                let _ = entry.sender.send(ApprovalDecision { allow: false, remember: false });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Structured user question gate (ask_user tool)
// ---------------------------------------------------------------------------

pub(crate) struct PendingQuestionEntry {
    pub(crate) run_id: String,
    pub(crate) sender: tokio::sync::oneshot::Sender<String>,
}

pub(crate) fn pending_questions() -> &'static Mutex<HashMap<String, PendingQuestionEntry>> {
    static MAP: OnceLock<Mutex<HashMap<String, PendingQuestionEntry>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn answer_pending_question(id: &str, answer: String) -> bool {
    if let Ok(mut map) = pending_questions().lock() {
        if let Some(entry) = map.remove(id) {
            let _ = entry.sender.send(answer);
            return true;
        }
    }
    false
}

pub(crate) fn release_questions_for_run(run_id: &str) {
    if let Ok(mut map) = pending_questions().lock() {
        let ids: Vec<String> = map.iter().filter(|(_, e)| e.run_id == run_id).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some(entry) = map.remove(&id) {
                let _ = entry.sender.send("（任务已停止或结束，用户未回答）".to_string());
            }
        }
    }
}

pub(crate) struct UiQuestionGate {
    pub(crate) run_id: String,
}

#[async_trait]
impl UserQuestionGate for UiQuestionGate {
    async fn ask(&self, request: &UserQuestionRequest) -> String {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = format!("uq-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = tokio::sync::oneshot::channel();
        if let Ok(mut map) = pending_questions().lock() {
            map.insert(id.clone(), PendingQuestionEntry { run_id: self.run_id.clone(), sender: tx });
        }
        let pending = PendingQuestion {
            id: id.clone(),
            question: request.question.clone(),
            options: request.options.clone(),
            allow_free_text: request.allow_free_text,
        };
        update_live(&self.run_id, |l| l.pending_question = Some(pending));
        let answer = match tokio::time::timeout(Duration::from_secs(1800), rx).await {
            Ok(Ok(v)) if !v.trim().is_empty() => v.trim().to_string(),
            _ => "（用户未回答；请按最佳判断继续，并在回复中说明你的假设）".to_string(),
        };
        if let Ok(mut map) = pending_questions().lock() {
            map.remove(&id);
        }
        update_live(&self.run_id, |l| l.pending_question = None);
        answer
    }
}

pub(crate) struct PendingPlanEntry {
    pub(crate) run_id: String,
    pub(crate) sender: tokio::sync::oneshot::Sender<PlanDecision>,
}

pub(crate) fn pending_plans() -> &'static Mutex<HashMap<String, PendingPlanEntry>> {
    static MAP: OnceLock<Mutex<HashMap<String, PendingPlanEntry>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn decide_pending_plan(id: &str, approved: bool, feedback: String) -> bool {
    if let Ok(mut map) = pending_plans().lock() {
        if let Some(entry) = map.remove(id) {
            let _ = entry.sender.send(PlanDecision { approved, feedback });
            return true;
        }
    }
    false
}

pub(crate) fn release_plans_for_run(run_id: &str) {
    if let Ok(mut map) = pending_plans().lock() {
        let ids: Vec<String> = map.iter().filter(|(_, e)| e.run_id == run_id).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some(entry) = map.remove(&id) {
                let _ = entry.sender.send(PlanDecision {
                    approved: false,
                    feedback: "task was stopped before the plan was approved".into(),
                });
            }
        }
    }
}

pub(crate) struct UiPlanGate {
    pub(crate) run_id: String,
}

#[async_trait]
impl PlanApprovalGate for UiPlanGate {
    async fn review(&self, plan: &Value, _run_id: Option<&str>) -> PlanDecision {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = format!("up-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = tokio::sync::oneshot::channel();
        if let Ok(mut map) = pending_plans().lock() {
            map.insert(id.clone(), PendingPlanEntry { run_id: self.run_id.clone(), sender: tx });
        }
        update_live(&self.run_id, |l| {
            l.pending_plan = Some(PendingPlan { id: id.clone(), plan: plan.clone() });
        });
        let decision = match tokio::time::timeout(Duration::from_secs(1800), rx).await {
            Ok(Ok(decision)) => decision,
            _ => PlanDecision {
                approved: false,
                feedback: "user did not approve the plan in time; wait for the user to continue".into(),
            },
        };
        if let Ok(mut map) = pending_plans().lock() {
            map.remove(&id);
        }
        update_live(&self.run_id, |l| l.pending_plan = None);
        decision
    }
}
