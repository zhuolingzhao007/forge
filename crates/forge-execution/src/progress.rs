use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressSnapshot {
    pub attempt_id: String,
    pub turn: u32,
    pub changed_files_fingerprint: String,
    pub diagnostics_fingerprint: String,
    pub passed_checks: usize,
    pub failed_checks: usize,
    pub satisfied_acceptance: usize,
    pub tool_calls: usize,
    pub total_tokens: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressSignal {
    Progressing,
    RepeatedFailure,
    Oscillation,
    RepeatedRead,
    RepeatedCommand,
    NoEffectiveChanges,
    ExcessiveCost,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Remediation {
    Continue,
    ProvideFocusedFeedback,
    RefreshContext,
    RequestDifferentApproach,
    SpawnIndependentReviewer,
    Replan,
    EscalateHuman,
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressAssessment {
    pub signal: ProgressSignal,
    pub remediation: Remediation,
    pub reason: String,
}

/// Soft diagnostic thresholds; never a hard stop by themselves.
#[derive(Debug, Clone)]
pub struct ProgressPolicy {
    pub same_failure_limit: usize,
    pub oscillation_limit: usize,
    pub no_progress_turn_limit: usize,
    pub token_warning: u64,
}

impl Default for ProgressPolicy {
    fn default() -> Self {
        Self { same_failure_limit: 3, oscillation_limit: 2, no_progress_turn_limit: 5, token_warning: 500_000 }
    }
}

pub fn assess_progress(snapshots: &[ProgressSnapshot], policy: &ProgressPolicy) -> ProgressAssessment {
    if snapshots.len() < 2 {
        return ProgressAssessment {
            signal: ProgressSignal::Unknown,
            remediation: Remediation::Continue,
            reason: "not enough snapshots".into(),
        };
    }
    let tail = if snapshots.len() > 8 { &snapshots[snapshots.len() - 8..] } else { snapshots };
    let last = tail.last().unwrap();

    let n = tail.len();
    if n >= 4 {
        let a = &tail[n - 4];
        let b = &tail[n - 3];
        let c = &tail[n - 2];
        let d = &tail[n - 1];
        let oscillating = a.changed_files_fingerprint == c.changed_files_fingerprint
            && b.changed_files_fingerprint == d.changed_files_fingerprint
            && a.changed_files_fingerprint != b.changed_files_fingerprint
            && a.diagnostics_fingerprint == d.diagnostics_fingerprint
            && a.diagnostics_fingerprint == b.diagnostics_fingerprint;
        if oscillating {
            return ProgressAssessment {
                signal: ProgressSignal::Oscillation,
                remediation: Remediation::RequestDifferentApproach,
                reason: "code/error fingerprints oscillate between two states".into(),
            };
        }
    }


    let same_failure_run = tail
        .iter()
        .rev()
        .take_while(|s| s.diagnostics_fingerprint == last.diagnostics_fingerprint && s.failed_checks > 0)
        .count();
    if same_failure_run >= policy.same_failure_limit {
        return ProgressAssessment {
            signal: ProgressSignal::RepeatedFailure,
            remediation: Remediation::ProvideFocusedFeedback,
            reason: format!("same failure fingerprint repeated {same_failure_run} times"),
        };
    }

    let stagnant = tail
        .iter()
        .rev()
        .take(policy.no_progress_turn_limit)
        .take_while(|s| s.changed_files_fingerprint == last.changed_files_fingerprint
            && s.diagnostics_fingerprint == last.diagnostics_fingerprint
            && s.satisfied_acceptance == last.satisfied_acceptance)
        .count();
    if stagnant >= policy.no_progress_turn_limit {
        return ProgressAssessment {
            signal: ProgressSignal::NoEffectiveChanges,
            remediation: Remediation::RefreshContext,
            reason: format!("no effective change across {stagnant} turns"),
        };
    }

    if last.total_tokens >= policy.token_warning {
        return ProgressAssessment {
            signal: ProgressSignal::ExcessiveCost,
            remediation: Remediation::SpawnIndependentReviewer,
            reason: format!("token spend {} exceeded warning threshold", last.total_tokens),
        };
    }

    ProgressAssessment {
        signal: ProgressSignal::Progressing,
        remediation: Remediation::Continue,
        reason: "state is changing".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(files: &str, errors: &str, failed: usize) -> ProgressSnapshot {
        ProgressSnapshot {
            attempt_id: "a".into(),
            turn: 0,
            changed_files_fingerprint: files.into(),
            diagnostics_fingerprint: errors.into(),
            passed_checks: 0,
            failed_checks: failed,
            satisfied_acceptance: 0,
            tool_calls: 1,
            total_tokens: 100,
        }
    }

    #[test]
    fn detects_oscillation_and_repeated_failure() {
        let policy = ProgressPolicy::default();
        let seq = vec![snap("A", "X", 1), snap("B", "X", 1), snap("A", "X", 1), snap("B", "X", 1)];
        assert_eq!(assess_progress(&seq, &policy).signal, ProgressSignal::Oscillation);
        let repeated = vec![snap("A", "X", 1), snap("A", "X", 1), snap("A", "X", 1)];
        assert_eq!(assess_progress(&repeated, &policy).signal, ProgressSignal::RepeatedFailure);
    }

    #[test]
    fn detects_stagnation_and_reports_progress() {
        let policy = ProgressPolicy { no_progress_turn_limit: 3, ..Default::default() };
        let stagnant = vec![snap("A", "", 0), snap("A", "", 0), snap("A", "", 0)];
        assert_eq!(assess_progress(&stagnant, &policy).signal, ProgressSignal::NoEffectiveChanges);
        let moving = vec![snap("A", "", 0), snap("B", "", 0)];
        assert_eq!(assess_progress(&moving, &policy).signal, ProgressSignal::Progressing);
    }
}
