//! Non-coding role report prompt note, blackboard publishing and upstream injection.

use forge_mission::decide::Command;
use forge_mission::service::MissionService;
use forge_mission::state::{MissionState, TaskState};
use serde_json::json;

const MAX_REPORTS_CHARS: usize = 60_000;

/// Extra prompt instruction telling report-only workers to answer in text, not edit files.
pub fn prompt_instruction(report_only: bool) -> String {
    if report_only {
        "\n\n[Role output] Do not modify files. Return your complete report/spec/triage/review in your final answer text.".into()
    } else {
        String::new()
    }
}

/// Persists the full (untruncated) report as an active blackboard `fact` keyed by task.
/// Idempotency key per attempt prevents duplicate posts on replay.
pub fn publish(
    svc: &MissionService,
    mission_id: &str,
    task: &TaskState,
    attempt_id: &str,
    report: &str,
) -> Result<(), String> {
    svc.execute(
        mission_id,
        Command::PostBlackboard {
            kind: "fact".into(),
            key: format!("role-report/{}", task.id),
            value: json!({
                "report": report,
                "agentId": task.card.agent_id.as_deref(),
                "taskId": task.id.as_str(),
                "attemptId": attempt_id,
            }),
            author: "runner".into(),
            evidence: Vec::new(),
            expected_version: None,
        },
        "runner",
        Some(&format!("role-report-{attempt_id}")),
    )?;
    Ok(())
}

/// Formats full report bodies of active `role-report/*` blackboard entries (bounded total size).
pub fn reports_block(state: &MissionState) -> String {
    let mut entries: Vec<(&str, &str)> = state
        .blackboard
        .iter()
        .filter(|b| b.status == "active" && b.key.starts_with("role-report/"))
        .filter_map(|b| {
            b.value
                .get("report")
                .and_then(|v| v.as_str())
                .map(|text| (b.key.as_str(), text))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::new();
    for (key, text) in entries {
        if out.chars().count() >= MAX_REPORTS_CHARS {
            break;
        }
        let remaining = MAX_REPORTS_CHARS - out.chars().count();
        let block = format!("\n### {key}\n{text}\n");
        out.extend(block.chars().take(remaining));
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("\n\n[Upstream role reports]{out}")
    }
}
