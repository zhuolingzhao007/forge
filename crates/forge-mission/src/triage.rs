use serde_json::{json, Value};

use super::events::{InboxSeed, MissionEvent};
use super::state::MissionState;

#[derive(Debug, Clone)]
pub struct TriageOutcome {
    pub category: String,
    pub confidence: f64,
    pub signature: String,
    pub repro: Option<String>,
    pub env_action: Option<String>,
    pub auto_retryable: bool,
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

pub fn signature(reason: &str) -> String {
    let lower = reason.to_lowercase();
    let mut out = String::new();
    let mut last_space = false;
    for ch in lower.chars() {
        let ch = if ch.is_ascii_digit() { '#' } else { ch };
        if ch.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(ch);
            last_space = false;
        }
        if out.chars().count() >= 96 {
            break;
        }
    }
    out.trim().to_string()
}

pub fn classify(reason: &str) -> TriageOutcome {
    let lower = reason.to_lowercase();
    let sig = signature(reason);
    let env_action = if contains_any(&lower, &["address already in use", "eaddrinuse"]) {
        Some("free_port".to_string())
    } else if contains_any(&lower, &["etimedout", "timed out", "timeout"]) {
        Some("retry_backoff".to_string())
    } else {
        None
    };
    if let Some(action) = env_action {
        return TriageOutcome {
            category: "env".to_string(),
            confidence: 0.9,
            signature: sig,
            repro: None,
            env_action: Some(action),
            auto_retryable: true,
        };
    }
    // Failures no in-process retry can fix on its own (nothing performs gc/reinstall here).
    if contains_any(
        &lower,
        &[
            "no space left",
            "enospc",
            "disk full",
            "cannot find module",
            "missing dependency",
            "version mismatch",
            "command not found",
            "cache corrupted",
            "corrupt cache",
            "runtime entry not found",
            "error: linker",
            "ld: library not found",
            "failed to spawn",
        ],
    ) {
        return TriageOutcome {
            category: "env".to_string(),
            confidence: 0.9,
            signature: sig,
            repro: Some(reason.chars().take(160).collect()),
            env_action: None,
            auto_retryable: false,
        };
    }
    if contains_any(
        &lower,
        &[
            "out of write scope",
            "write scope",
            "path is locked",
            "locked path",
            "越界",
        ],
    ) {
        return TriageOutcome {
            category: "policy".to_string(),
            confidence: 0.9,
            signature: sig,
            repro: None,
            env_action: None,
            auto_retryable: false,
        };
    }
    if contains_any(&lower, &["flaky", "intermittent", "non-deterministic"]) {
        return TriageOutcome {
            category: "flaky".to_string(),
            confidence: 0.8,
            signature: sig,
            repro: None,
            env_action: None,
            auto_retryable: false,
        };
    }
    if contains_any(
        &lower,
        &[
            "ambiguous",
            "unclear requirement",
            "spec missing",
            "需求不明确",
        ],
    ) {
        return TriageOutcome {
            category: "spec_ambiguity".to_string(),
            confidence: 0.7,
            signature: sig,
            repro: Some(reason.chars().take(160).collect()),
            env_action: None,
            auto_retryable: false,
        };
    }
    if contains_any(
        &lower,
        &[
            "test is wrong",
            "wrong test",
            "acceptance test",
            "test expected",
        ],
    ) {
        return TriageOutcome {
            category: "test_wrong".to_string(),
            confidence: 0.65,
            signature: sig,
            repro: Some(reason.chars().take(160).collect()),
            env_action: None,
            auto_retryable: false,
        };
    }
    if contains_any(
        &lower,
        &[
            "design flaw",
            "design",
            "contract violation",
            "architecture",
        ],
    ) {
        return TriageOutcome {
            category: "design_flaw".to_string(),
            confidence: 0.65,
            signature: sig,
            repro: Some(reason.chars().take(160).collect()),
            env_action: None,
            auto_retryable: false,
        };
    }
    if contains_any(&lower, &["assert", "panic", "expected", "failed", "error"]) {
        return TriageOutcome {
            category: "impl_bug".to_string(),
            confidence: 0.75,
            signature: sig,
            repro: Some(reason.chars().take(160).collect()),
            env_action: None,
            auto_retryable: true,
        };
    }
    TriageOutcome {
        category: "unknown".to_string(),
        confidence: 0.3,
        signature: sig,
        repro: Some(reason.chars().take(160).collect()),
        env_action: None,
        auto_retryable: false,
    }
}

/// Builds triage events for a failed task: records the classification, applies
/// env/impl auto-retry (bounded), opens an Inbox for human triage, and trips the
/// circuit breaker after 3 identical failure signatures.
pub fn triage_events(
    state: &MissionState,
    task_id: Option<&str>,
    attempt_id: Option<&str>,
    reason: &str,
    infra: bool,
) -> Vec<MissionEvent> {
    let mut outcome = classify(reason);
    if infra {
        if outcome.category == "impl_bug" {
            outcome.category = "env".to_string();
        }
        outcome.auto_retryable = false;
        outcome.repro = Some(reason.chars().take(160).collect());
    }
    let mut events = Vec::new();
    let task = task_id.and_then(|id| state.tasks.iter().find(|t| t.id == id));
    let prior_same_sig = state
        .triage
        .iter()
        .filter(|t| t.signature == outcome.signature)
        .count();
    let new_sig_count = prior_same_sig + 1;
    let prior_task_records = state
        .triage
        .iter()
        .filter(|t| t.task_id.as_deref() == task_id && t.category == outcome.category)
        .count();
    let attempts = task.map(|t| t.attempts).unwrap_or(0);

    let mut action = "reject".to_string();
    let mut retry_task = false;
    let mut open_inbox: Option<(&str, Value)> = None;

    if outcome.category == "env" {
        if outcome.auto_retryable && prior_task_records == 0 {
            action = format!(
                "env_retry:{}",
                outcome.env_action.clone().unwrap_or_default()
            );
            retry_task = task.is_some();
        } else {
            action = "inbox".to_string();
            open_inbox = Some((
                "env",
                json!({
                    "category": outcome.category,
                    "reason": reason.chars().take(240).collect::<String>(),
                    "taskId": task_id,
                    "repro": outcome.repro,
                }),
            ));
        }
    } else if outcome.category == "impl_bug" && outcome.auto_retryable {
        if attempts < 3 {
            action = "retry_worker".to_string();
            retry_task = task.is_some();
        } else {
            action = "inbox".to_string();
            open_inbox = Some((
                "triage",
                json!({
                    "category": outcome.category,
                    "confidence": outcome.confidence,
                    "reason": reason.chars().take(240).collect::<String>(),
                    "taskId": task_id,
                    "repro": outcome.repro,
                }),
            ));
        }
    } else if matches!(
        outcome.category.as_str(),
        "spec_ambiguity" | "test_wrong" | "design_flaw" | "unknown" | "policy"
    ) {
        action = "inbox".to_string();
        open_inbox = Some((
            "triage",
            json!({
                "category": outcome.category,
                "confidence": outcome.confidence,
                "reason": reason.chars().take(240).collect::<String>(),
                "taskId": task_id,
                "repro": outcome.repro,
            }),
        ));
    } else if outcome.category == "flaky" {
        action = "quarantine".to_string();
    }

    events.push(MissionEvent::TriageRecorded {
        task_id: task_id.map(str::to_string),
        attempt_id: attempt_id.map(str::to_string),
        category: outcome.category.clone(),
        confidence: outcome.confidence,
        action: action.clone(),
        signature: outcome.signature.clone(),
        repro: outcome.repro.clone(),
    });

    if let Some((kind, mut payload)) = open_inbox {
        let inbox_id = format!("inbox-triage-{}", state.inbox.len() + 1);
        payload["triageId"] = json!(inbox_id);
        events.push(MissionEvent::InboxOpened {
            item: InboxSeed {
                id: inbox_id,
                kind: kind.to_string(),
                blocking: true,
                payload,
            },
        });
    }

    if retry_task {
        if let Some(task) = task {
            events.push(MissionEvent::TaskAdded {
                plan_version: state.plan_version,
                task: task.card.clone(),
            });
        }
    }

    if new_sig_count >= 3 && outcome.category != "env" {
        let already_open = state.inbox.iter().any(|i| {
            i.status == "open"
                && i.payload.get("signature").and_then(|v| v.as_str())
                    == Some(outcome.signature.as_str())
        });
        if !already_open {
            let inbox_id = format!("inbox-replan-{}", state.inbox.len() + 1);
            events.push(MissionEvent::InboxOpened {
                item: InboxSeed {
                    id: inbox_id,
                    kind: "replan".to_string(),
                    blocking: true,
                    payload: json!({
                        "signature": outcome.signature,
                        "count": new_sig_count,
                        "reason": reason.chars().take(240).collect::<String>(),
                        "taskId": task_id,
                    }),
                },
            });
        }
    }
    events
}
