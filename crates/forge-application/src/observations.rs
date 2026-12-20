//! Deterministic observation detectors (Phase A02). Reuses the metrics and
//! waste findings from `forge-observability` instead of re-deriving traces.

use forge_domain::*;
use forge_observability::{analyze_waste, build_run_report, RunReport, WasteFinding, WasteReport};
use forge_store::{Storage, ToolCallRecord};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct ObservationPolicy {
    pub max_model_requests: u64,
    pub max_resource_wait_ms: u64,
    pub repeated_error_limit: usize,
}

impl Default for ObservationPolicy {
    fn default() -> Self {
        Self {
            max_model_requests: 30,
            max_resource_wait_ms: 1_000,
            repeated_error_limit: 2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionAnalysisInput {
    pub run_id: String,
    pub report: RunReport,
    pub waste: WasteReport,
    pub tool_calls: Vec<ToolCallRecord>,
}

pub trait ObservationDetector: Send + Sync {
    fn id(&self) -> &'static str;
    fn analyze(&self, input: &ExecutionAnalysisInput, policy: &ObservationPolicy) -> Vec<ObservationDraft>;
}

fn severity_from_str(value: &str) -> ObservationSeverity {
    match value {
        "high" => ObservationSeverity::High,
        "low" => ObservationSeverity::Low,
        _ => ObservationSeverity::Medium,
    }
}

fn finding_draft(finding: &WasteFinding, kind: ObservationKind, subject_key: String) -> ObservationDraft {
    ObservationDraft {
        kind,
        task_id: finding.task_id.clone(),
        agent_instance_id: None,
        subject: json!({
            "message": finding.message,
            "waste_kind": finding.kind,
            "task_id": finding.task_id,
        }),
        context: json!({ "source": "observability.waste" }),
        metrics: json!({
            "count": finding.count,
            "estimated_ms": finding.estimated_ms,
        }),
        evidence: finding.task_id.clone().into_iter().collect(),
        severity: severity_from_str(&finding.severity),
        subject_key,
    }
}

fn command_from_message(message: &str) -> String {
    message
        .split('`')
        .nth(1)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| message.to_string())
}

fn path_from_duplicate_read(message: &str) -> String {
    message
        .split(" read ")
        .next()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| message.to_string())
}

/// Repeated reads of the same file content (from `duplicate_read` findings).
pub struct RepeatedFileReadDetector;
impl ObservationDetector for RepeatedFileReadDetector {
    fn id(&self) -> &'static str {
        "repeated_file_read"
    }
    fn analyze(&self, input: &ExecutionAnalysisInput, _policy: &ObservationPolicy) -> Vec<ObservationDraft> {
        input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "duplicate_read")
            .map(|f| finding_draft(f, ObservationKind::RepeatedFileRead, path_from_duplicate_read(&f.message)))
            .collect()
    }
}

/// Identical commands run repeatedly (`repeated_command` waste findings).
pub struct RepeatedCommandDetector;
impl ObservationDetector for RepeatedCommandDetector {
    fn id(&self) -> &'static str {
        "repeated_command"
    }
    fn analyze(&self, input: &ExecutionAnalysisInput, _policy: &ObservationPolicy) -> Vec<ObservationDraft> {
        input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "repeated_command")
            .map(|f| finding_draft(f, ObservationKind::RepeatedCommand, command_from_message(&f.message)))
            .collect()
    }
}

/// Repeated identical failures: repeated command failure loops plus at least two
/// failed tool calls sharing the same tool + error code.
pub struct RepeatedDiagnosticDetector;
impl ObservationDetector for RepeatedDiagnosticDetector {
    fn id(&self) -> &'static str {
        "repeated_diagnostic"
    }
    fn analyze(&self, input: &ExecutionAnalysisInput, policy: &ObservationPolicy) -> Vec<ObservationDraft> {
        let mut drafts: Vec<ObservationDraft> = input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "repeated_failure_loop")
            .map(|f| finding_draft(f, ObservationKind::RepeatedDiagnostic, command_from_message(&f.message)))
            .collect();
        let mut failures: BTreeMap<String, usize> = BTreeMap::new();
        for call in input.tool_calls.iter().filter(|c| !c.success) {
            let error_code = serde_json::from_str::<Value>(&call.result_json)
                .ok()
                .and_then(|v| v.pointer("/error/code").and_then(|c| c.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "UNKNOWN".into());
            *failures.entry(format!("{}:{}", call.name, error_code)).or_insert(0) += 1;
        }
        for (key, count) in failures {
            if count >= policy.repeated_error_limit.max(2) {
                let subject_key = key.clone();
                drafts.push(ObservationDraft {
                    kind: ObservationKind::RepeatedDiagnostic,
                    task_id: None,
                    agent_instance_id: None,
                    subject: json!({ "tool_error": key, "message": format!("{key} failed {count} times") }),
                    context: json!({ "source": "tool_calls" }),
                    metrics: json!({ "count": count }),
                    evidence: vec![],
                    severity: ObservationSeverity::Medium,
                    subject_key,
                });
            }
        }
        drafts
    }
}

/// Resource contention observed as command/verification resource waits.
pub struct ResourceContentionDetector;
impl ObservationDetector for ResourceContentionDetector {
    fn id(&self) -> &'static str {
        "resource_wait"
    }
    fn analyze(&self, input: &ExecutionAnalysisInput, policy: &ObservationPolicy) -> Vec<ObservationDraft> {
        if input.report.resource_wait_ms == 0 {
            return Vec::new();
        }
        let severity = if input.report.resource_wait_ms >= policy.max_resource_wait_ms {
            ObservationSeverity::Medium
        } else {
            ObservationSeverity::Low
        };
        let mut findings: Vec<&WasteFinding> = input.waste.findings.iter().filter(|f| f.kind == "resource_wait").collect();
        findings.sort_by(|a, b| a.message.cmp(&b.message));
        if findings.is_empty() {
            return vec![ObservationDraft {
                kind: ObservationKind::ResourceWait,
                task_id: None,
                agent_instance_id: None,
                subject: json!({ "message": format!("{} ms spent waiting for resources", input.report.resource_wait_ms) }),
                context: json!({ "source": "run_report" }),
                metrics: json!({ "resource_wait_ms": input.report.resource_wait_ms }),
                evidence: vec![],
                severity,
                subject_key: "resource_wait".into(),
            }];
        }
        findings
            .into_iter()
            .map(|f| {
                let mut draft = finding_draft(f, ObservationKind::ResourceWait, "resource_wait".into());
                draft.severity = severity;
                draft.metrics["resource_wait_ms"] = json!(input.report.resource_wait_ms);
                draft
            })
            .collect()
    }
}

/// Context waste: oversized reads, no-edit exploration and duplicate
/// implementations.
pub struct ContextWasteDetector;
impl ObservationDetector for ContextWasteDetector {
    fn id(&self) -> &'static str {
        "context_waste"
    }
    fn analyze(&self, input: &ExecutionAnalysisInput, _policy: &ObservationPolicy) -> Vec<ObservationDraft> {
        let mut drafts = Vec::new();
        for f in &input.waste.findings {
            match f.kind.as_str() {
                "oversized_read" => drafts.push(finding_draft(f, ObservationKind::ExcessiveContext, "oversized_read".into())),
                "no_edit_exploration" => drafts.push(finding_draft(
                    f,
                    ObservationKind::ExcessiveModelRequests,
                    format!("no_edit_exploration:{}", f.task_id.clone().unwrap_or_else(|| "run".into())),
                )),
                "duplicate_code_generation" => drafts.push(finding_draft(f, ObservationKind::DuplicateImplementation, "duplicate_code_generation".into())),
                _ => {}
            }
        }
        drafts
    }
}

/// Excessive total model requests for a run.
pub struct ExcessiveModelRequestsDetector;
impl ObservationDetector for ExcessiveModelRequestsDetector {
    fn id(&self) -> &'static str {
        "excessive_model_requests"
    }
    fn analyze(&self, input: &ExecutionAnalysisInput, policy: &ObservationPolicy) -> Vec<ObservationDraft> {
        if input.report.model_requests as u64 <= policy.max_model_requests {
            return Vec::new();
        }
        let requests = input.report.model_requests as u64;
        let severity = if requests >= policy.max_model_requests.saturating_mul(2) {
            ObservationSeverity::High
        } else {
            ObservationSeverity::Medium
        };
        vec![ObservationDraft {
            kind: ObservationKind::ExcessiveModelRequests,
            task_id: None,
            agent_instance_id: None,
            subject: json!({
                "message": format!("run made {requests} model requests (limit {})", policy.max_model_requests)
            }),
            context: json!({ "source": "run_report" }),
            metrics: json!({
                "model_requests": requests,
                "limit": policy.max_model_requests,
                "total_input_tokens": input.report.total_input_tokens,
                "total_output_tokens": input.report.total_output_tokens,
            }),
            evidence: vec![],
            severity,
            subject_key: "model_requests".into(),
        }]
    }
}

pub fn default_detectors() -> Vec<Box<dyn ObservationDetector>> {
    vec![
        Box::new(RepeatedFileReadDetector),
        Box::new(RepeatedCommandDetector),
        Box::new(RepeatedDiagnosticDetector),
        Box::new(ResourceContentionDetector),
        Box::new(ContextWasteDetector),
        Box::new(ExcessiveModelRequestsDetector),
    ]
}

/// Normalize a subject key for cross-run fingerprinting (digits collapsed).
pub fn normalize_subject_key(key: &str) -> String {
    let mut out = String::new();
    let mut last_digit = false;
    for ch in key.trim().chars() {
        if ch.is_ascii_digit() {
            if !last_digit {
                out.push('#');
                last_digit = true;
            }
        } else {
            out.push(ch);
            last_digit = false;
        }
    }
    out
}

pub fn observation_fingerprint(kind: ObservationKind, subject_key: &str) -> ContentId {
    ContentId::from_bytes(format!("{}|{}", kind.as_str(), normalize_subject_key(subject_key)).as_bytes())
}

#[derive(Clone)]
pub struct ObservationService {
    storage: Arc<Storage>,
    policy: ObservationPolicy,
    detectors: Arc<Vec<Box<dyn ObservationDetector>>>,
}

impl ObservationService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self {
            storage,
            policy: ObservationPolicy::default(),
            detectors: Arc::new(default_detectors()),
        }
    }

    pub fn with_policy(mut self, policy: ObservationPolicy) -> Self {
        self.policy = policy;
        self
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn analysis_input(&self, run_id: &str) -> Result<ExecutionAnalysisInput, ForgeError> {
        let report = build_run_report(self.storage.as_ref(), run_id).map_err(ForgeError::Other)?;
        let waste = analyze_waste(self.storage.as_ref(), run_id).map_err(ForgeError::Other)?;
        let tool_calls = self.storage.list_tool_calls(run_id)?;
        Ok(ExecutionAnalysisInput {
            run_id: run_id.to_string(),
            report,
            waste,
            tool_calls,
        })
    }

    /// Run all detectors without persisting (useful for dry runs/tests).
    pub fn analyze(&self, run_id: &str) -> Result<Vec<ObservationDraft>, ForgeError> {
        let input = self.analysis_input(run_id)?;
        let mut drafts = Vec::new();
        for detector in self.detectors.iter() {
            drafts.extend(detector.analyze(&input, &self.policy));
        }
        Ok(drafts)
    }

    /// Deterministically collect and persist observations for a run. Duplicate
    /// `(run_id, fingerprint)` pairs are ignored idempotently; returns all
    /// stored observations for the run.
    pub fn collect_run(&self, run_id: &str) -> Result<Vec<Observation>, ForgeError> {
        let _ = self.storage.get_run(run_id)?.ok_or_else(|| {
            ForgeError::InvalidInput(format!("run not found: {run_id}"))
        })?;
        let drafts = self.analyze(run_id)?;
        let now = now_millis();
        for draft in drafts {
            let fingerprint = observation_fingerprint(draft.kind, &draft.subject_key);
            let observation = Observation {
                id: ObservationId::new(),
                kind: draft.kind,
                run_id: RunId::from(run_id),
                task_id: draft.task_id.map(TaskId::from),
                attempt_id: None,
                agent_instance_id: draft.agent_instance_id.map(AgentInstanceId::from),
                agent_genome: None,
                subject: draft.subject,
                fingerprint,
                context: draft.context,
                metrics: draft.metrics,
                evidence: draft.evidence,
                severity: draft.severity,
                created_at: now,
            };
            self.storage.insert_observation(&observation)?;
        }
        self.list(Some(run_id), None, 500)
    }

    pub fn list(
        &self,
        run_id: Option<&str>,
        kind: Option<ObservationKind>,
        limit: usize,
    ) -> Result<Vec<Observation>, ForgeError> {
        Ok(self.storage.list_observations(run_id, kind, limit)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_observability::record_model_span;
    use forge_store::Storage;

    fn sample_run(storage: &Storage) -> String {
        let now = now_millis();
        let project = Project {
            id: ProjectId::from("p1"),
            name: "demo".into(),
            root: "/tmp/demo".into(),
            created_at: now,
            updated_at: now,
        };
        storage.upsert_project(&project).unwrap();
        let run = Run {
            id: RunId::from("r1"),
            project_id: project.id,
            request: "observe".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Executing,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now,
            updated_at: now,
        };
        storage.insert_run(&run).unwrap();
        let call = |id: &str, name: &str, args: Value, result: Value, success: bool, duration_ms: i64| ToolCallRecord {
            id: id.into(),
            session_id: "task-t1".into(),
            run_id: Some("r1".into()),
            invocation_id: None,
            tool_call_id: None,
            name: name.into(),
            arguments_json: args.to_string(),
            result_json: result.to_string(),
            success,
            duration_ms,
            created_at: now,
        };
        for i in 0..2 {
            storage
                .insert_tool_call(&call(
                    &format!("r{i}"),
                    "read_file",
                    json!({"path": "a.json"}),
                    json!({"metadata": {"sha256": "h1"}}),
                    true,
                    20,
                ))
                .unwrap();
        }
        for i in 0..3 {
            storage
                .insert_tool_call(&call(
                    &format!("f{i}"),
                    "run_command",
                    json!({"program": "nsh", "args": ["test", "baye"]}),
                    json!({"error": {"code": "FAILED"}, "metadata": {"resource_wait_ms": 400}}),
                    false,
                    50,
                ))
                .unwrap();
        }
        for i in 0..2 {
            storage
                .insert_tool_call(&call(
                    &format!("e{i}"),
                    "run_command",
                    json!({"program": "echo", "args": ["ok"]}),
                    json!({"success": true}),
                    true,
                    10,
                ))
                .unwrap();
        }
        for i in 0..3 {
            record_model_span(
                storage,
                "r1",
                Some("t1"),
                1_000 + i * 100,
                100,
                json!({"requestId": format!("req-{i}"), "inputTokens": 100, "outputTokens": 20}),
            );
        }
        "r1".to_string()
    }

    #[test]
    fn detectors_produce_expected_observation_kinds_and_are_idempotent() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let run_id = sample_run(&storage);
        let service = ObservationService::new(storage.clone()).with_policy(ObservationPolicy {
            max_model_requests: 2,
            ..Default::default()
        });
        let drafts = service.analyze(&run_id).unwrap();
        let kinds: Vec<ObservationKind> = drafts.iter().map(|d| d.kind).collect();
        assert!(kinds.contains(&ObservationKind::RepeatedFileRead), "{kinds:?}");
        assert!(kinds.contains(&ObservationKind::RepeatedCommand), "{kinds:?}");
        assert!(kinds.contains(&ObservationKind::RepeatedDiagnostic), "{kinds:?}");
        assert!(kinds.contains(&ObservationKind::ResourceWait), "{kinds:?}");
        assert!(kinds.contains(&ObservationKind::ExcessiveModelRequests), "{kinds:?}");

        let stored = service.collect_run(&run_id).unwrap();
        assert!(!stored.is_empty());
        let count = stored.len();
        let again = service.collect_run(&run_id).unwrap();
        assert_eq!(again.len(), count);
        let reads = service
            .list(Some(&run_id), Some(ObservationKind::RepeatedFileRead), 10)
            .unwrap();
        assert_eq!(reads.len(), 1);
        assert!(reads[0].subject["message"].as_str().unwrap().contains("a.json"));
        assert_eq!(reads[0].metrics["count"], 1);
        assert!(service.collect_run("missing-run").is_err());
    }

    #[test]
    fn subject_key_normalization_and_fingerprints_are_stable_across_counts() {
        assert_eq!(normalize_subject_key("run_command: nsh test 12"), "run_command: nsh test #");
        assert_eq!(
            observation_fingerprint(ObservationKind::RepeatedFileRead, "src/a.json"),
            observation_fingerprint(ObservationKind::RepeatedFileRead, "src/a.json")
        );
        assert_ne!(
            observation_fingerprint(ObservationKind::RepeatedFileRead, "src/a.json"),
            observation_fingerprint(ObservationKind::RepeatedFileRead, "src/b.json")
        );
    }
}
