use super::events::{AttackReport, RedteamReport};

pub const MAX_ATTACKS: usize = 200;

pub enum RedteamVerdict {
    Pass { total: usize },
    Breaches(Vec<AttackReport>),
    WaitingHuman(Vec<AttackReport>),
}

pub const VALID_KINDS: [&str; 8] = [
    "property",
    "boundary",
    "fuzz",
    "fake_impl",
    "contract",
    "concurrency",
    "security",
    "incident",
];

/// Validate a red-team report. Incomplete or over-limit reports are rejected and
/// can never be treated as a pass.
pub fn validate_report(report: &RedteamReport) -> Result<RedteamVerdict, String> {
    if report.attacks.is_empty() {
        return Err("redteam report incomplete: no attacks reported".into());
    }
    if report.attacks.len() > MAX_ATTACKS {
        return Err(format!(
            "redteam report exceeds limit ({} > {})",
            report.attacks.len(),
            MAX_ATTACKS
        ));
    }
    for attack in &report.attacks {
        if !VALID_KINDS.contains(&attack.kind.as_str()) {
            return Err(format!(
                "attack {} has unknown kind: {}",
                attack.id, attack.kind
            ));
        }
        if !matches!(attack.outcome.as_str(), "held" | "breached" | "uncertain") {
            return Err(format!(
                "attack {} has invalid outcome: {}",
                attack.id, attack.outcome
            ));
        }
    }
    let breaches: Vec<AttackReport> = report
        .attacks
        .iter()
        .filter(|a| a.outcome == "breached")
        .cloned()
        .collect();
    if !breaches.is_empty() {
        return Ok(RedteamVerdict::Breaches(breaches));
    }
    let uncertain: Vec<AttackReport> = report
        .attacks
        .iter()
        .filter(|a| a.outcome == "uncertain")
        .cloned()
        .collect();
    if !uncertain.is_empty() {
        return Ok(RedteamVerdict::WaitingHuman(uncertain));
    }
    Ok(RedteamVerdict::Pass {
        total: report.attacks.len(),
    })
}

pub fn needs_redteam(state: &crate::mission::state::MissionState) -> bool {
    state.tasks.iter().any(|t| t.risk == "high")
        || state
            .policy
            .get("redteam")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        || state.autonomy >= 3
}
