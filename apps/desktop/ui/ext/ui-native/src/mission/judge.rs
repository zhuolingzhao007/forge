use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFinding {
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewEscalation {
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewInput {
    #[serde(default)]
    pub checks_completed: Vec<String>,
    #[serde(default)]
    pub findings: Vec<ReviewFinding>,
    #[serde(default)]
    pub escalations: Vec<ReviewEscalation>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Invalid(String),
    Incomplete(Vec<String>),
    WaitingHuman,
    Revise(Vec<String>),
    Approve,
}

pub fn required_checks(gate_name: &str) -> Vec<&'static str> {
    match gate_name {
        "architect_review" => vec!["cards", "contracts", "scope"],
        "redteam" => vec!["attacks"],
        _ => vec![],
    }
}

pub fn schema_valid(input: &ReviewInput) -> bool {
    let findings_ok = input.findings.iter().all(|f| {
        matches!(f.severity.as_str(), "blocker" | "warning" | "suggestion")
            && matches!(f.status.as_str(), "open" | "resolved" | "waived")
    });
    let checks_ok = input.checks_completed.iter().all(|c| !c.trim().is_empty());
    findings_ok && checks_ok
}

/// Deterministic review verdict (code decides, never the model alone).
pub fn judge_review(input: &ReviewInput, required: &[&str]) -> Verdict {
    if !schema_valid(input) {
        return Verdict::Invalid("review schema invalid".into());
    }
    let missing: Vec<String> = required
        .iter()
        .filter(|c| !input.checks_completed.iter().any(|x| x == **c))
        .map(|c| c.to_string())
        .collect();
    if !missing.is_empty() {
        return Verdict::Incomplete(missing);
    }
    if input.escalations.iter().any(|e| e.blocking) {
        return Verdict::WaitingHuman;
    }
    let blockers: Vec<String> = input
        .findings
        .iter()
        .filter(|f| f.severity == "blocker" && f.status == "open")
        .map(|f| if f.message.is_empty() { "blocker".into() } else { f.message.clone() })
        .collect();
    if !blockers.is_empty() {
        return Verdict::Revise(blockers);
    }
    Verdict::Approve
}
