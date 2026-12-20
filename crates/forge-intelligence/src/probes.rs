//! Probe/loop detection for worker commands and no-progress detection for model turns.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressPolicy {
    pub max_identical_probes: usize,
    pub max_repeated_failures: usize,
    pub warn_requests_without_edit: usize,
    pub intervene_requests_without_edit: usize,
}

impl Default for ProgressPolicy {
    fn default() -> Self {
        Self {
            max_identical_probes: 8,
            max_repeated_failures: 3,
            warn_requests_without_edit: 8,
            intervene_requests_without_edit: 18,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeDecision {
    Allow,
    Block { count: usize, reason: String },
}

#[derive(Debug, Clone, Default)]
struct ProbeEntry {
    count: usize,
    failures: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ProbeManager {
    policy: ProgressPolicy,
    entries: HashMap<String, ProbeEntry>,
    edits: u64,
}

impl ProbeManager {
    pub fn new(policy: ProgressPolicy) -> Self {
        Self { policy, entries: HashMap::new(), edits: 0 }
    }

    /// Check whether an identical command may run now, without mutating counters.
    pub fn check(&self, key: &str) -> ProbeDecision {
        let Some(entry) = self.entries.get(key) else {
            return ProbeDecision::Allow;
        };
        if entry.failures >= self.policy.max_repeated_failures && entry.failures > 0 {
            return ProbeDecision::Block {
                count: entry.failures,
                reason: format!(
                    "REPEATED_FAILURE: this exact command has failed {} times without an intervening edit; change strategy instead of retrying it",
                    entry.failures
                ),
            };
        }
        if entry.count >= self.policy.max_identical_probes {
            return ProbeDecision::Block {
                count: entry.count,
                reason: format!(
                    "PROBE_LIMIT: this exact command already ran {} times without an intervening edit; use the prior result or change approach",
                    entry.count
                ),
            };
        }
        ProbeDecision::Allow
    }

    /// Record an actual completed invocation after it ran.
    pub fn record(&mut self, key: &str, success: bool) {
        let entry = self.entries.entry(key.to_string()).or_default();
        entry.count += 1;
        if !success {
            entry.failures += 1;
        }
    }

    /// Check and record in one step (used by tests and simple callers).
    pub fn observe(&mut self, key: &str, success: bool) -> ProbeDecision {
        let decision = self.check(key);
        if decision == ProbeDecision::Allow {
            self.record(key, success);
        }
        decision
    }

    /// A successful source edit resets probe limits because tests/builds may legitimately
    /// be re-run against changed code.
    pub fn note_edit(&mut self) {
        self.edits += 1;
        self.entries.clear();
    }

    pub fn edits(&self) -> u64 {
        self.edits
    }

    pub fn observed_count(&self, key: &str) -> usize {
        self.entries.get(key).map(|e| e.count).unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressVerdict {
    Healthy,
    Warn(String),
    Intervene(String),
}

#[derive(Debug, Clone)]
pub struct ProgressTracker {
    policy: ProgressPolicy,
    requests_without_edit: usize,
    tool_calls_without_edit: usize,
    total_requests: usize,
    total_edits: usize,
    warned: bool,
}

impl ProgressTracker {
    pub fn new(policy: ProgressPolicy) -> Self {
        Self {
            policy,
            requests_without_edit: 0,
            tool_calls_without_edit: 0,
            total_requests: 0,
            total_edits: 0,
            warned: false,
        }
    }

    pub fn record_request(&mut self) -> ProgressVerdict {
        self.requests_without_edit += 1;
        self.total_requests += 1;
        if self.policy.intervene_requests_without_edit > 0
            && self.requests_without_edit >= self.policy.intervene_requests_without_edit
        {
            ProgressVerdict::Intervene(format!(
                "no source edit after {} model requests and {} tool calls; stop exploring and either make the change or report a concrete blocker",
                self.requests_without_edit, self.tool_calls_without_edit
            ))
        } else if self.policy.warn_requests_without_edit > 0
            && self.requests_without_edit >= self.policy.warn_requests_without_edit
            && !self.warned
        {
            self.warned = true;
            ProgressVerdict::Warn(format!(
                "no source edit after {} model requests; narrow the task and edit files",
                self.requests_without_edit
            ))
        } else {
            ProgressVerdict::Healthy
        }
    }

    pub fn record_tool_call(&mut self) {
        self.tool_calls_without_edit += 1;
    }

    pub fn record_edit(&mut self) {
        self.requests_without_edit = 0;
        self.tool_calls_without_edit = 0;
        self.total_edits += 1;
        self.warned = false;
    }

    pub fn requests_without_edit(&self) -> usize {
        self.requests_without_edit
    }
    pub fn total_requests(&self) -> usize {
        self.total_requests
    }
    pub fn total_edits(&self) -> usize {
        self.total_edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_successful_probes_are_bounded_and_edits_reset() {
        let mut probes = ProbeManager::new(ProgressPolicy { max_identical_probes: 3, max_repeated_failures: 2, ..Default::default() });
        assert!(matches!(probes.observe("nsh test", true), ProbeDecision::Allow));
        assert!(matches!(probes.observe("nsh test", true), ProbeDecision::Allow));
        assert!(matches!(probes.observe("nsh test", true), ProbeDecision::Allow));
        let blocked = probes.observe("nsh test", true);
        assert!(matches!(blocked, ProbeDecision::Block { .. }));
        probes.note_edit();
        assert!(matches!(probes.observe("nsh test", true), ProbeDecision::Allow));
    }

    #[test]
    fn repeated_failures_block_until_edit() {
        let mut probes = ProbeManager::new(ProgressPolicy { max_identical_probes: 10, max_repeated_failures: 2, ..Default::default() });
        assert!(matches!(probes.observe("swift test", false), ProbeDecision::Allow));
        assert!(matches!(probes.observe("swift test", false), ProbeDecision::Allow));
        assert!(matches!(probes.observe("swift test", false), ProbeDecision::Block { .. }));
        // other commands are unaffected
        assert!(matches!(probes.observe("nsh check", true), ProbeDecision::Allow));
        probes.note_edit();
        assert!(matches!(probes.observe("swift test", false), ProbeDecision::Allow));
    }

    #[test]
    fn progress_tracker_warns_then_intervenes_and_resets_on_edit() {
        let policy = ProgressPolicy { warn_requests_without_edit: 2, intervene_requests_without_edit: 4, ..Default::default() };
        let mut tracker = ProgressTracker::new(policy);
        assert_eq!(tracker.record_request(), ProgressVerdict::Healthy);
        assert!(matches!(tracker.record_request(), ProgressVerdict::Warn(_)));
        assert_eq!(tracker.record_request(), ProgressVerdict::Healthy);
        assert!(matches!(tracker.record_request(), ProgressVerdict::Intervene(_)));
        tracker.record_edit();
        assert_eq!(tracker.requests_without_edit(), 0);
        assert_eq!(tracker.total_edits(), 1);
        assert_eq!(tracker.record_request(), ProgressVerdict::Healthy);
    }
}
