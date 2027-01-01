use serde_json::{json, Value};

use super::events::{BlackboardSeed, MissionEvent, TaskCard};
use super::state::MissionState;

pub const BB_KINDS: [&str; 6] = ["contract", "decision", "fact", "ownership", "question", "risk"];

#[derive(Debug, Clone, Default)]
pub struct ContractDiff {
    pub breaking: Vec<String>,
    pub additive: bool,
}

fn compact(v: &Value) -> String {
    let s = v.to_string();
    s.chars().take(60).collect()
}

fn is_param_like(v: &Value) -> bool {
    v.as_array()
        .map(|arr| !arr.is_empty() && arr.iter().all(|x| x.get("name").is_some()))
        .unwrap_or(false)
}

fn diff_params(path: &str, old: &Value, new: &Value, out: &mut ContractDiff) {
    let empty = Vec::new();
    let old_arr = old.as_array().unwrap_or(&empty);
    let new_arr = new.as_array().unwrap_or(&empty);
    for item in old_arr {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else { continue };
        match new_arr.iter().find(|x| x.get("name").and_then(|v| v.as_str()) == Some(name)) {
            None => out.breaking.push(format!("{path}{name} removed")),
            Some(updated) => {
                if item.get("type") != updated.get("type") {
                    out.breaking.push(format!("{path}{name} type changed"));
                }
                let was_required = item.get("required").and_then(|v| v.as_bool()).unwrap_or(false);
                let now_required = updated.get("required").and_then(|v| v.as_bool()).unwrap_or(false);
                if now_required && !was_required {
                    out.breaking.push(format!("{path}{name} became required"));
                } else if was_required && !now_required {
                    out.additive = true;
                }
                if let (Some(a), Some(b)) = (item.get("fields"), updated.get("fields")) {
                    diff_values(&format!("{path}{name}."), a, b, out);
                }
            }
        }
    }
    for item in new_arr {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else { continue };
        if old_arr.iter().any(|x| x.get("name").and_then(|v| v.as_str()) == Some(name)) {
            continue;
        }
        if item.get("required").and_then(|v| v.as_bool()).unwrap_or(false) {
            out.breaking.push(format!("{path}{name} added as required"));
        } else {
            out.additive = true;
        }
    }
}

fn diff_values(path: &str, old: &Value, new: &Value, out: &mut ContractDiff) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, ov) in a {
                match b.get(k) {
                    None => out.breaking.push(format!("{path}{k} removed")),
                    Some(nv) => {
                        if k == "params" || (is_param_like(ov) && is_param_like(nv)) {
                            diff_params(&format!("{path}{k}."), ov, nv, out);
                        } else {
                            diff_values(&format!("{path}{k}."), ov, nv, out);
                        }
                    }
                }
            }
            for k in b.keys() {
                if !a.contains_key(k) {
                    out.additive = true;
                }
            }
            if let (Some(oa), Some(na)) = (a.get("required"), b.get("required")) {
                if let (Some(oarr), Some(narr)) = (oa.as_array(), na.as_array()) {
                    for x in oarr {
                        if !narr.contains(x) {
                            out.breaking.push(format!("{path}required entry {} removed", compact(x)));
                        }
                    }
                    for x in narr {
                        if !oarr.contains(x) {
                            out.additive = true;
                        }
                    }
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if is_param_like(old) || is_param_like(new) {
                diff_params(path, old, new, out);
            } else {
                for x in a {
                    if !b.iter().any(|y| y == x) {
                        out.breaking.push(format!("{path} item {} removed", compact(x)));
                    }
                }
                for x in b {
                    if !a.iter().any(|y| y == x) {
                        out.additive = true;
                    }
                }
            }
        }
        _ => out
            .breaking
            .push(format!("{path} changed: {} -> {}", compact(old), compact(new))),
    }
}

pub fn diff_contract(old: &Value, new: &Value) -> ContractDiff {
    let mut out = ContractDiff::default();
    diff_values("", old, new, &mut out);
    out
}

fn consumes_key(contracts: &Value, key: &str) -> bool {
    let Some(arr) = contracts.get("consumes").and_then(|v| v.as_array()) else {
        return false;
    };
    arr.iter().any(|v| {
        v.as_str().map(|s| s == key).unwrap_or_else(|| {
            v.get("key").and_then(|k| k.as_str()) == Some(key)
                || v.get("name").and_then(|k| k.as_str()) == Some(key)
        })
    })
}

/// Posts a blackboard entry with optimistic concurrency; contract entries trigger
/// systematic stale/steer/follow-up propagation to consumer tasks.
pub fn post_events(
    state: &MissionState,
    kind: &str,
    key: &str,
    value: Value,
    author: String,
    evidence: Vec<String>,
    expected_version: Option<i64>,
) -> Result<Vec<MissionEvent>, String> {
    if !BB_KINDS.contains(&kind) {
        return Err(format!("unknown blackboard kind: {kind}"));
    }
    let key = key.trim();
    if key.is_empty() {
        return Err("blackboard key is required".to_string());
    }
    let current = state.active_blackboard(key);
    let current_version = current.map(|e| e.version).unwrap_or_else(|| {
        state
            .blackboard
            .iter()
            .filter(|e| e.key == key)
            .map(|e| e.version)
            .max()
            .unwrap_or(0)
    });
    if let Some(exp) = expected_version {
        if exp != current_version {
            return Err(format!(
                "blackboard version conflict for {key}: expected {exp}, current {current_version}"
            ));
        }
    }
    let version = current_version + 1;
    let id = format!("bb-{}", state.blackboard.len() + 1);
    let mut events = vec![MissionEvent::BbPosted {
        entry: BlackboardSeed {
            id: id.clone(),
            kind: kind.to_string(),
            key: key.to_string(),
            version,
            value: value.clone(),
            author,
            evidence,
        },
    }];
    if let Some(old) = current {
        events.push(MissionEvent::BbSuperseded {
            entry_id: old.id.clone(),
            superseded_by: id.clone(),
        });
        if kind == "contract" {
            let diff = diff_contract(&old.value, &value);
            let consumers: Vec<&crate::state::TaskState> = state
                .tasks
                .iter()
                .filter(|t| {
                    !matches!(t.status.as_str(), "stale" | "superseded")
                        && consumes_key(&t.card.contracts, key)
                })
                .collect();
            if !diff.breaking.is_empty() {
                let reason = format!("契约 {} 发生 breaking 变更：{}", key, diff.breaking.join("; "));
                for task in consumers {
                    match task.status.as_str() {
                        "running" => {
                            if let Some(att) = state.attempts.iter().find(|a| {
                                a.task_id.as_deref() == Some(task.id.as_str())
                                    && matches!(a.status.as_str(), "queued" | "running" | "takeover")
                            }) {
                                events.push(MissionEvent::AttemptSteered {
                                    attempt_id: att.id.clone(),
                                    message: reason.clone(),
                                });
                            }
                        }
                        "verifying" => {
                            if let Some(att) = state.attempts.iter().find(|a| {
                                a.task_id.as_deref() == Some(task.id.as_str())
                                    && a.status == "submitted"
                            }) {
                                events.push(MissionEvent::AttemptRejected {
                                    attempt_id: att.id.clone(),
                                    reason: reason.clone(),
                                });
                            }
                            events.push(MissionEvent::TaskStaled {
                                task_id: task.id.clone(),
                                reason: reason.clone(),
                            });
                        }
                        "merged" => {
                            let new_id = format!("{}-contract-{}", task.id, version);
                            let card = TaskCard {
                                slot_id: None,
                                id: new_id,
                                objective: format!("适配契约变更 {} (v{})", key, version),
                                kind: "feature".to_string(),
                                ac_ids: Vec::new(),
                                depends_on: Vec::new(),
                                read_scope: task.card.read_scope.clone(),
                                write_scope: task.card.write_scope.clone(),
                                contracts: json!({ "provides": [], "consumes": [key] }),
                                risk: task.card.risk.clone(),
                                verify_level: task.card.verify_level,
                                profile: task.card.profile.clone(),
                                agent_id: None,
                                output_kind: None,
                                est: task.card.est.clone(),
                            };
                            events.push(MissionEvent::TaskAdded {
                                plan_version: state.plan_version,
                                task: card,
                            });
                        }
                        _ => events.push(MissionEvent::TaskStaled {
                            task_id: task.id.clone(),
                            reason: reason.clone(),
                        }),
                    }
                }
            } else if diff.additive {
                let notice = format!("契约 {} 有 additive 变更（新增可选字段/参数）", key);
                for task in consumers {
                    if let Some(att) = state.attempts.iter().find(|a| {
                        a.task_id.as_deref() == Some(task.id.as_str())
                            && matches!(a.status.as_str(), "queued" | "running" | "takeover")
                    }) {
                        events.push(MissionEvent::AttemptSteered {
                            attempt_id: att.id.clone(),
                            message: notice.clone(),
                        });
                    }
                }
            }
        }
    }
    Ok(events)
}
