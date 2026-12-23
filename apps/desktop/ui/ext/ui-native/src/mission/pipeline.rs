use serde_json::{json, Value};

use super::events::StageSeed;

pub const PIPELINES: &[&str] = &["quick", "standard", "full", "bugfix", "refactor"];

pub fn resolve_pipeline(name: Option<&str>) -> Result<&'static str, String> {
    let raw = name.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("standard");
    PIPELINES
        .iter()
        .find(|p| **p == raw)
        .copied()
        .ok_or_else(|| format!("unknown pipeline: {raw} (expected one of {})", PIPELINES.join(", ")))
}

pub fn stages(pipeline: &str) -> Vec<StageSeed> {
    let kinds: &[&str] = match pipeline {
        "quick" => &["plan", "implement", "deliver"],
        "full" => &["spec", "plan", "implement", "verify", "deliver", "retro"],
        "bugfix" => &["repro", "implement", "verify"],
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

/// Deterministic intake advisor; model-assisted recommendations come later.
pub fn advise(objective: &str) -> Value {
    let text = objective.trim();
    let lower = text.to_lowercase();
    let chars = text.chars().count();
    let (pipeline, reason) = if text.is_empty() {
        ("standard", "empty objective: default template")
    } else if lower.contains("bug") || lower.contains("fix") || text.contains("修复") || text.contains("报错") || text.contains("失败") || text.contains("崩溃") {
        ("bugfix", "defect keywords: bugfix pipeline")
    } else if text.contains("重构") || lower.contains("refactor") {
        ("refactor", "refactor keywords: baseline tests as guardrail")
    } else if text.contains("需求") && (text.contains("不明确") || text.contains("探索") || chars > 220) {
        ("full", "ambiguous or broad requirement: full pipeline")
    } else if chars <= 40 {
        ("quick", "small objective: quick pipeline")
    } else {
        ("standard", "default standard pipeline")
    };
    json!({
        "pipeline": pipeline,
        "autonomy": 1,
        "budget": { "costUsd": 10.0, "wallSecs": 3600, "attemptsPerTask": 3 },
        "reasons": [reason],
        "advisoryOnly": true
    })
}

pub fn default_title(objective: &str) -> String {
    let trimmed = objective.trim();
    let mut title: String = trimmed.chars().take(48).collect();
    if trimmed.chars().count() > 48 {
        title.push('…');
    }
    if title.is_empty() { "未命名任务".to_string() } else { title }
}
