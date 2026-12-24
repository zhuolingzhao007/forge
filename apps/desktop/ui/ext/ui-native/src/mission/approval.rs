//! Mission `ask` policy: each write opens a concrete Inbox item and blocks the
//! tool call until the user answers it. Answers are single-use and re-validated
//! against the current mission/attempt before the write proceeds.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_tools::{ApprovalGate, ApprovalRequest, WriteGuard};
use serde_json::{json, Value};
use tokio::sync::oneshot;

static NEXT_OP: AtomicU64 = AtomicU64::new(1);

struct PendingApproval {
    mission_id: String,
    attempt_id: String,
    sender: oneshot::Sender<bool>,
}

static PENDING: LazyLock<Mutex<HashMap<String, PendingApproval>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) struct MissionApprovalGate {
    forge: Arc<Forge>,
    mission_id: String,
    attempt_id: String,
}

pub(crate) struct MissionWriteGuard {
    forge: Arc<Forge>,
    mission_id: String,
    attempt_id: String,
}

impl MissionWriteGuard {
    pub(crate) fn new(forge: Arc<Forge>, mission_id: String, attempt_id: String) -> Self {
        Self { forge, mission_id, attempt_id }
    }
}

impl WriteGuard for MissionWriteGuard {
    fn check_write(&self, _tool: &str, _path: &str) -> Result<(), String> {
        if attempt_active(&self.forge, &self.mission_id, &self.attempt_id) {
            Ok(())
        } else {
            Err("mission is paused/cancelled or this attempt is no longer active".into())
        }
    }
}

impl MissionApprovalGate {
    pub(crate) fn new(forge: Arc<Forge>, mission_id: String, attempt_id: String) -> Self {
        Self { forge, mission_id, attempt_id }
    }
}

fn allow_from_answer(answer: Option<&Value>) -> bool {
    answer
        .and_then(|a| a.get("allow"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn attempt_active(forge: &Arc<Forge>, mission_id: &str, attempt_id: &str) -> bool {
    let svc = MissionService::new(forge);
    let Ok(state) = svc.state(mission_id) else {
        return false;
    };
    if state.status != "running" {
        return false;
    }
    state.attempts.iter().any(|a| {
        a.id == attempt_id && matches!(a.status.as_str(), "running" | "takeover")
    })
}

#[async_trait]
impl ApprovalGate for MissionApprovalGate {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        if !attempt_active(&self.forge, &self.mission_id, &self.attempt_id) {
            return false;
        }
        let operation_id = format!(
            "op-{}-{}",
            crate::now_ms(),
            NEXT_OP.fetch_add(1, Ordering::Relaxed)
        );
        let payload = json!({
            "gate": "tool_approval",
            "operationId": operation_id,
            "missionId": self.mission_id,
            "attemptId": self.attempt_id,
            "tool": request.tool,
            "path": request.path,
            "summary": request.summary,
            "detail": request.detail.clone().unwrap_or_default(),
        });
        let svc = MissionService::new(&self.forge);
        let state = match svc.execute(
            &self.mission_id,
            Command::OpenInbox {
                kind: "tool_approval".into(),
                blocking: true,
                payload,
            },
            "runner",
            None,
        ) {
            Ok(state) => state,
            Err(_) => return false,
        };
        let Some(item) = state
            .inbox
            .iter()
            .rev()
            .find(|i| {
                i.payload.get("operationId").and_then(Value::as_str)
                    == Some(operation_id.as_str())
            })
            .cloned()
        else {
            return false;
        };
        if item.status != "open" {
            return allow_from_answer(item.answer.as_ref());
        }
        let (tx, rx) = oneshot::channel();
        if let Ok(mut map) = PENDING.lock() {
            map.insert(
                item.id.clone(),
                PendingApproval {
                    mission_id: self.mission_id.clone(),
                    attempt_id: self.attempt_id.clone(),
                    sender: tx,
                },
            );
        }
        // If the answer landed between OpenInbox and registration, consume it now.
        if let Ok(latest) = svc.state(&self.mission_id) {
            if let Some(current) = latest.inbox.iter().find(|i| i.id == item.id) {
                if current.status != "open" {
                    if let Ok(mut map) = PENDING.lock() {
                        map.remove(&item.id);
                    }
                    return allow_from_answer(current.answer.as_ref());
                }
            }
        }
        let allow = match tokio::time::timeout(Duration::from_secs(600), rx).await {
            Ok(Ok(value)) => value,
            _ => false,
        };
        if let Ok(mut map) = PENDING.lock() {
            map.remove(&item.id);
        }
        if !allow {
            return false;
        }
        let Ok(latest) = svc.state(&self.mission_id) else {
            return false;
        };
        if latest.status != "running" {
            return false;
        }
        let still_active = latest.attempts.iter().any(|a| {
            a.id == self.attempt_id && matches!(a.status.as_str(), "running" | "takeover")
        });
        if !still_active {
            return false;
        }
        let Some(current) = latest.inbox.iter().find(|i| i.id == item.id) else {
            return false;
        };
        if current.payload.get("operationId").and_then(Value::as_str)
            != Some(operation_id.as_str())
        {
            return false;
        }
        allow_from_answer(current.answer.as_ref())
    }
}

/// Wake the waiter for an answered Inbox item. The caller has already persisted
/// the answer, so a duplicate click cannot consume it twice.
pub(crate) fn notify_answered(mission_id: &str, inbox_id: &str, allow: bool) {
    let entry = PENDING
        .lock()
        .ok()
        .and_then(|mut map| map.remove(inbox_id));
    if let Some(entry) = entry {
        if entry.mission_id == mission_id {
            let _ = entry.sender.send(allow);
        }
    }
}

/// Pause/cancel/restart closes all waiting approvals for the mission.
pub(crate) fn release_for_mission(mission_id: &str) {
    let entries: Vec<(String, PendingApproval)> = PENDING
        .lock()
        .ok()
        .map(|mut map| {
            let ids: Vec<String> = map
                .iter()
                .filter(|(_, entry)| entry.mission_id == mission_id)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| map.remove(&id).map(|entry| (id, entry)))
                .collect()
        })
        .unwrap_or_default();
    for (_, entry) in entries {
        let _ = entry.sender.send(false);
    }
}

pub(crate) fn release_for_attempt(mission_id: &str, attempt_id: &str) {
    let entries: Vec<PendingApproval> = PENDING
        .lock()
        .ok()
        .map(|mut map| {
            let ids: Vec<String> = map
                .iter()
                .filter(|(_, entry)| {
                    entry.mission_id == mission_id && entry.attempt_id == attempt_id
                })
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter().filter_map(|id| map.remove(&id)).collect()
        })
        .unwrap_or_default();
    for entry in entries {
        let _ = entry.sender.send(false);
    }
}

/// Validate and consume an Inbox answer for a tool approval. Returns the parsed
/// decision or an explicit error when the caller omitted/used an invalid value.
pub(crate) fn parse_tool_decision(decision: Option<&Value>) -> Result<bool, String> {
    let raw = decision
        .and_then(|v| v.as_str())
        .ok_or_else(|| "decision is required for tool approval".to_string())?;
    match raw {
        "pass" | "passed" | "approve" | "approved" | "allow" | "allowed" => Ok(true),
        "fail" | "failed" | "reject" | "rejected" | "deny" | "denied" => Ok(false),
        other => Err(format!("invalid tool approval decision: {other}")),
    }
}
