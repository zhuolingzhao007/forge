use serde_json::{Value, json};

use super::events::StageSeed;

pub const PIPELINES: &[&str] = &["quick", "standard", "full", "bugfix", "refactor"];

pub fn resolve_pipeline(name: Option<&str>) -> Result<&'static str, String> {
    let raw = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("standard");
    PIPELINES
        .iter()
        .find(|p| **p == raw)
        .copied()
        .ok_or_else(|| {
            format!(
                "unknown pipeline: {raw} (expected one of {})",
                PIPELINES.join(", ")
            )
        })
}

pub fn stages(pipeline: &str) -> Vec<StageSeed> {
    let kinds: &[&str] = match pipeline {
        "quick" => &["plan", "implement", "deliver"],
        "full" => &["spec", "plan", "implement", "verify", "deliver", "retro"],
        "bugfix" => &["repro", "plan", "implement", "verify"],
        "refactor" => &["baseline", "plan", "implement", "verify"],
        _ => &["plan", "implement", "verify", "deliver"],
    };
    kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| StageSeed {
            id: format!("{pipeline}:{kind}"),
            kind: (*kind).to_string(),
            seq: i as i64,
        })
        .collect()
}

pub(crate) fn default_budget() -> Value {
    json!({ "costUsd": 10.0, "wallSecs": 3600, "attemptsPerTask": 3 })
}

/// Deterministic intake advisor; model-assisted recommendations come later.
pub fn advise(objective: &str) -> Value {
    let text = objective.trim();
    let lower = text.to_lowercase();
    let chars = text.chars().count();
    let (pipeline, reason) = if text.is_empty() {
        ("standard", "empty objective: default template")
    } else if lower.contains("bug")
        || lower.contains("fix")
        || text.contains("修复")
        || text.contains("报错")
        || text.contains("失败")
        || text.contains("崩溃")
    {
        ("bugfix", "defect keywords: bugfix pipeline")
    } else if text.contains("重构") || lower.contains("refactor") {
        ("refactor", "refactor keywords: baseline tests as guardrail")
    } else if text.contains("需求")
        && (text.contains("不明确") || text.contains("探索") || chars > 220)
    {
        ("full", "ambiguous or broad requirement: full pipeline")
    } else if chars <= 40 {
        ("quick", "small objective: quick pipeline")
    } else {
        ("standard", "default standard pipeline")
    };
    json!({
        "pipeline": pipeline,
        "autonomy": 1,
        "budget": default_budget(),
        "reasons": [reason],
        "advisoryOnly": true
    })
}

pub fn confirmation_autonomy(mode: &str) -> Result<u8, String> {
    match mode {
        "auto" => Ok(3),
        "key" => Ok(1),
        "strict" => Ok(0),
        _ => Err(format!("invalid confirm mode: {mode}")),
    }
}

/// Confirmation policy for human gates:
/// - `policy.confirmMode` ("auto" | "key" | "strict") takes precedence, else `autonomy` maps
///   0-1 -> key, 2-3 -> auto, 4 -> strict.
/// - `key`: confirm the first plan approval once; later rounds / incremental tasks run automatically.
///   The `quick` pipeline never stops for plan approval.
/// - `auto`: confirm nothing by default.
/// - `strict`: confirm every human gate.
pub fn confirm_mode(state: &super::state::MissionState) -> &'static str {
    match state
        .policy
        .get("confirmMode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
    {
        "auto" => "auto",
        "strict" => "strict",
        "key" => "key",
        // Legacy callers without an explicit confirmMode (kernel tests, triggers)
        // keep strict gate semantics; the desktop UI writes confirmMode explicitly.
        _ => "legacy",
    }
}

pub fn auto_pass_human_gate(
    state: &super::state::MissionState,
    stage_kind: &str,
    gate_name: &str,
) -> bool {
    match confirm_mode(state) {
        "auto" => true,
        "strict" | "legacy" => false,
        _ => {
            if gate_name == "plan_approval" && stage_kind == "plan" {
                // `key` mode asks until the user has approved one plan. `quick` missions are
                // small enough that submitting them is the approval.
                state.pipeline == "quick" || state.has_user_approved_plan
            } else {
                // Acceptance / spec confirmations are summarized in the delivery view.
                true
            }
        }
    }
}

pub fn default_title(objective: &str) -> String {
    let trimmed = objective.trim();
    let mut title: String = trimmed.chars().take(48).collect();
    if trimmed.chars().count() > 48 {
        title.push('…');
    }
    if title.is_empty() {
        "未命名任务".to_string()
    } else {
        title
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateSpec {
    pub kind: &'static str,
    pub name: &'static str,
    /// Simple declarative condition evaluated by the gate runner; None = always.
    pub when: Option<&'static str>,
}

/// Ordered gates for a stage kind. Gates run sequentially; failure stops the stage.
pub fn stage_gates(stage_kind: &str) -> Vec<GateSpec> {
    match stage_kind {
        "spec" => vec![GateSpec {
            kind: "human",
            name: "spec_approval",
            when: None,
        }],
        "plan" => vec![
            GateSpec {
                kind: "mechanical",
                name: "plan_lint",
                when: None,
            },
            GateSpec {
                kind: "review",
                name: "architect_review",
                when: Some("risk>=medium"),
            },
            GateSpec {
                kind: "human",
                name: "plan_approval",
                when: None,
            },
        ],
        "implement" => vec![GateSpec {
            kind: "mechanical",
            name: "tasks_merged",
            when: None,
        }],
        "verify" => vec![
            GateSpec {
                kind: "mechanical",
                name: "tasks_merged",
                when: None,
            },
            GateSpec {
                kind: "review",
                name: "redteam",
                when: Some("redteam"),
            },
            GateSpec {
                kind: "human",
                name: "acceptance",
                when: None,
            },
        ],
        "deliver" | "repro" | "baseline" | "retro" => vec![],
        _ => vec![],
    }
}
