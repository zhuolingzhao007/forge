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
    /// `(outcome, executed_level, result_json)` ordered by creation time.
    pub verification: Vec<(String, String, String)>,
    pub run_status: Option<RunStatus>,
}

pub trait ObservationDetector: Send + Sync {
    fn id(&self) -> &'static str;
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft>;
}

fn severity_from_str(value: &str) -> ObservationSeverity {
    match value {
        "high" => ObservationSeverity::High,
        "low" => ObservationSeverity::Low,
        _ => ObservationSeverity::Medium,
    }
}

fn finding_draft(
    finding: &WasteFinding,
    kind: ObservationKind,
    subject_key: String,
) -> ObservationDraft {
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
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "duplicate_read")
            .map(|f| {
                finding_draft(
                    f,
                    ObservationKind::RepeatedFileRead,
                    path_from_duplicate_read(&f.message),
                )
            })
            .collect()
    }
}

/// Identical commands run repeatedly (`repeated_command` waste findings).
pub struct RepeatedCommandDetector;
impl ObservationDetector for RepeatedCommandDetector {
    fn id(&self) -> &'static str {
        "repeated_command"
    }
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "repeated_command")
            .map(|f| {
                finding_draft(
                    f,
                    ObservationKind::RepeatedCommand,
                    command_from_message(&f.message),
                )
            })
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
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        let mut drafts: Vec<ObservationDraft> = input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "repeated_failure_loop")
            .map(|f| {
                finding_draft(
                    f,
                    ObservationKind::RepeatedDiagnostic,
                    command_from_message(&f.message),
                )
            })
            .collect();
        let mut failures: BTreeMap<String, usize> = BTreeMap::new();
        for call in input.tool_calls.iter().filter(|c| !c.success) {
            let error_code = serde_json::from_str::<Value>(&call.result_json)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/code")
                        .and_then(|c| c.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| "UNKNOWN".into());
            *failures
                .entry(format!("{}:{}", call.name, error_code))
                .or_insert(0) += 1;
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
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        if input.report.resource_wait_ms == 0 {
            return Vec::new();
        }
        let severity = if input.report.resource_wait_ms >= policy.max_resource_wait_ms {
            ObservationSeverity::Medium
        } else {
            ObservationSeverity::Low
        };
        let mut findings: Vec<&WasteFinding> = input
            .waste
            .findings
            .iter()
            .filter(|f| f.kind == "resource_wait")
            .collect();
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
                let mut draft =
                    finding_draft(f, ObservationKind::ResourceWait, "resource_wait".into());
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
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        let mut drafts = Vec::new();
        for f in &input.waste.findings {
            match f.kind.as_str() {
                "oversized_read" => drafts.push(finding_draft(
                    f,
                    ObservationKind::ExcessiveContext,
                    "oversized_read".into(),
                )),
                "no_edit_exploration" => drafts.push(finding_draft(
                    f,
                    ObservationKind::ExcessiveModelRequests,
                    format!(
                        "no_edit_exploration:{}",
                        f.task_id.clone().unwrap_or_else(|| "run".into())
                    ),
                )),
                "duplicate_code_generation" => drafts.push(finding_draft(
                    f,
                    ObservationKind::DuplicateImplementation,
                    "duplicate_code_generation".into(),
                )),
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
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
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

/// User rejected writes/commands (approval or permission denials). This is the
/// highest-signal correction: the instruction or plan needs to change.
pub struct UserRejectedChangeDetector;
impl ObservationDetector for UserRejectedChangeDetector {
    fn id(&self) -> &'static str {
        "user_rejected_change"
    }
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        let mut counts: BTreeMap<String, (usize, i64)> = BTreeMap::new();
        for call in &input.tool_calls {
            let denied = call.result_json.contains("APPROVAL_DENIED")
                || call.result_json.contains("PERMISSION_DENIED");
            if !denied {
                continue;
            }
            let entry = counts.entry(call.name.clone()).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += call.duration_ms.max(0);
        }
        counts
            .into_iter()
            .map(|(tool, (count, ms))| ObservationDraft {
                kind: ObservationKind::UserRejectedChange,
                task_id: None,
                agent_instance_id: None,
                subject: json!({
                    "message": format!("{tool} was denied by the user {count} time(s)"),
                    "tool": tool,
                }),
                context: json!({ "source": "tool_calls" }),
                metrics: json!({ "count": count, "estimated_ms": ms }),
                evidence: vec![],
                severity: ObservationSeverity::Medium,
                subject_key: format!("{tool}:denied"),
            })
            .collect()
    }
}

/// Edit conflicts: the agent wrote with a stale hash and had to re-read.
pub struct FailedCorrectionDetector;
impl ObservationDetector for FailedCorrectionDetector {
    fn id(&self) -> &'static str {
        "failed_correction"
    }
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        let mut counts: BTreeMap<String, (usize, i64)> = BTreeMap::new();
        for call in &input.tool_calls {
            if !call.result_json.contains("EDIT_CONFLICT") {
                continue;
            }
            let entry = counts.entry(call.name.clone()).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += call.duration_ms.max(0);
        }
        counts
            .into_iter()
            .map(|(tool, (count, ms))| ObservationDraft {
                kind: ObservationKind::FailedCorrection,
                task_id: None,
                agent_instance_id: None,
                subject: json!({
                    "message": format!("{tool} hit EDIT_CONFLICT {count} time(s)"),
                    "tool": tool,
                }),
                context: json!({ "source": "tool_calls" }),
                metrics: json!({ "count": count, "estimated_ms": ms }),
                evidence: vec![],
                severity: if count >= 2 {
                    ObservationSeverity::High
                } else {
                    ObservationSeverity::Medium
                },
                subject_key: format!("{tool}:edit_conflict"),
            })
            .collect()
    }
}

/// Verification regressed at the same level: passed, then failed/blocked later.
pub struct RegressionDetector;
impl ObservationDetector for RegressionDetector {
    fn id(&self) -> &'static str {
        "regression"
    }
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        let mut passed_levels: BTreeMap<String, bool> = BTreeMap::new();
        let mut regressed_levels: BTreeMap<String, usize> = BTreeMap::new();
        for (outcome, level, _) in &input.verification {
            match outcome.as_str() {
                "passed" => {
                    passed_levels.insert(level.clone(), true);
                }
                "failed" | "blocked" => {
                    if passed_levels.get(level).copied().unwrap_or(false) {
                        *regressed_levels.entry(level.clone()).or_insert(0) += 1;
                    }
                }
                _ => {}
            }
        }
        if regressed_levels.is_empty() {
            return Vec::new();
        }
        let count: usize = regressed_levels.values().sum();
        let levels: Vec<&String> = regressed_levels.keys().collect();
        vec![ObservationDraft {
            kind: ObservationKind::Regression,
            task_id: None,
            agent_instance_id: None,
            subject: json!({
                "message": format!("verification regressed after passing ({count} failure(s) at level(s) {levels:?})"),
                "levels": levels,
            }),
            context: json!({ "source": "verification_results" }),
            metrics: json!({ "count": count }),
            evidence: vec![],
            severity: ObservationSeverity::High,
            subject_key: "verification_regression".into(),
        }]
    }
}

/// A completed run that edited files and passed verification: a reusable
/// positive strategy signal (low severity, no estimated waste).
pub struct SuccessfulStrategyDetector;
impl ObservationDetector for SuccessfulStrategyDetector {
    fn id(&self) -> &'static str {
        "successful_strategy"
    }
    fn analyze(
        &self,
        input: &ExecutionAnalysisInput,
        _policy: &ObservationPolicy,
    ) -> Vec<ObservationDraft> {
        if input.run_status != Some(RunStatus::Completed) {
            return Vec::new();
        }
        let writes = input
            .tool_calls
            .iter()
            .filter(|c| matches!(c.name.as_str(), "write_file" | "edit_file") && c.success)
            .count();
        let passed = input
            .verification
            .iter()
            .any(|(outcome, _, _)| outcome == "passed");
        if writes == 0 || !passed {
            return Vec::new();
        }
        let tool_calls = input.tool_calls.len();
        let duration_ms: i64 = input.tool_calls.iter().map(|c| c.duration_ms.max(0)).sum();
        vec![ObservationDraft {
            kind: ObservationKind::SuccessfulStrategy,
            task_id: None,
            agent_instance_id: None,
            subject: json!({
                "message": format!("verified delivery: {writes} write(s), {tool_calls} tool call(s), verification passed"),
                "writes": writes,
            }),
            context: json!({ "source": "verification_results" }),
            metrics: json!({ "writes": writes, "tool_calls": tool_calls, "duration_ms": duration_ms }),
            evidence: vec![],
            severity: ObservationSeverity::Low,
            subject_key: "verified_delivery".into(),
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
        Box::new(UserRejectedChangeDetector),
        Box::new(FailedCorrectionDetector),
        Box::new(RegressionDetector),
        Box::new(SuccessfulStrategyDetector),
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
    ContentId::from_bytes(
        format!("{}|{}", kind.as_str(), normalize_subject_key(subject_key)).as_bytes(),
    )
}

#[derive(Clone)]
pub struct ObservationService {
    storage: Arc<Storage>,
    policy: ObservationPolicy,
    detectors: Arc<Vec<Box<dyn ObservationDetector>>>,
}

/// Facts gathered from one finished Mission attempt for observation mining.
#[derive(Debug, Clone)]
pub struct MissionAttemptObservationInput {
    pub mission_id: String,
    pub project_id: String,
    pub task_id: String,
    pub attempt_id: String,
    pub attempt_number: i64,
    pub status: String,
    pub reason: Option<String>,
    pub summary: String,
    pub changed_files_count: usize,
    pub tokens: i64,
    pub cost_usd: f64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub verification_passed: Option<bool>,
    pub verification_summary: Option<String>,
    pub model: Option<String>,
    pub profile: String,
    pub tool_events: Vec<(String, String)>,
}

fn compact_sequence(names: &[String], max_segments: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    for name in names {
        if let Some(last) = parts.last_mut() {
            if let Some((prev, n)) = last.rsplit_once('×') {
                if prev == name {
                    if let Ok(count) = n.parse::<u32>() {
                        *last = format!("{name}×{}", count + 1);
                        continue;
                    }
                }
            }
        }
        if parts.len() >= max_segments {
            break;
        }
        parts.push(format!("{name}×1"));
    }
    parts.join(" → ")
}

/// Pure mapping from Mission attempt facts to observation drafts.
pub fn mission_attempt_drafts(input: &MissionAttemptObservationInput) -> Vec<ObservationDraft> {
    let duration_ms = match (input.started_at, input.ended_at) {
        (Some(s), Some(e)) => (e - s).max(0) as u64,
        _ => 0,
    };
    let context = json!({
        "source": "mission_attempt",
        "project_id": input.project_id,
        "mission_id": input.mission_id,
        "attempt_number": input.attempt_number,
    });
    let metrics = json!({
        "attempt_duration_ms": duration_ms,
        "tokens": input.tokens.max(0),
    });
    let mut drafts: Vec<ObservationDraft> = Vec::new();
    let mut seen_keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    let mut tool_seq_names: Vec<String> = Vec::new();
    let mut repeat_counts: BTreeMap<(String, String), (u32, String)> = BTreeMap::new();
    for (tool, text) in &input.tool_events {
        if tool.trim().is_empty() {
            continue;
        }
        tool_seq_names.push(tool.clone());
        if tool == "run_command" || tool == "read_file" {
            let norm = normalize_subject_key(text);
            let entry = repeat_counts
                .entry((tool.clone(), norm))
                .or_insert((0, text.clone()));
            entry.0 += 1;
        }
    }
    for ((tool, norm), (count, raw)) in repeat_counts {
        if count < 2 {
            continue;
        }
        let short_raw: String = raw.chars().take(160).collect();
        let (kind, subject_key, msg) = if tool == "run_command" {
            (
                ObservationKind::RepeatedCommand,
                format!("run_command:{norm}"),
                format!("Mission 任务内同一命令重复执行 {count} 次：{short_raw}"),
            )
        } else {
            (
                ObservationKind::RepeatedFileRead,
                format!("read_file:{norm}"),
                format!("Mission 任务内同一文件重复读取 {count} 次：{short_raw}"),
            )
        };
        if seen_keys.insert(subject_key.clone()) {
            let mut subject = json!({ "message": msg, "count": count });
            subject[if tool == "run_command" {
                "command"
            } else {
                "path"
            }] = json!(short_raw);
            drafts.push(ObservationDraft {
                kind,
                task_id: Some(input.task_id.clone()),
                agent_instance_id: None,
                subject,
                context: context.clone(),
                metrics: metrics.clone(),
                evidence: vec![short_raw],
                severity: ObservationSeverity::Medium,
                subject_key,
            });
        }
    }

    if input.verification_passed == Some(false) {
        let raw = input
            .verification_summary
            .as_deref()
            .unwrap_or("verification failed");
        let summary: String = raw.chars().take(400).collect();
        let key = format!(
            "mission_verify:{}",
            normalize_subject_key(&summary.chars().take(140).collect::<String>())
        );
        if seen_keys.insert(key.clone()) {
            drafts.push(ObservationDraft {
                kind: ObservationKind::RepeatedDiagnostic,
                task_id: Some(input.task_id.clone()),
                agent_instance_id: None,
                subject: json!({
                    "message": format!("Mission 合并前验证未通过（第 {} 次尝试）：{summary}", input.attempt_number),
                    "source": "verification",
                }),
                context: context.clone(),
                metrics: metrics.clone(),
                evidence: vec![summary],
                severity: ObservationSeverity::Medium,
                subject_key: key,
            });
        }
    }

    if input.status == "failed" {
        if let Some(reason) = input.reason.as_deref().filter(|r| !r.trim().is_empty()) {
            let short: String = reason.chars().take(400).collect();
            let kind = if short.contains("EDIT_CONFLICT") {
                ObservationKind::FailedCorrection
            } else {
                ObservationKind::RepeatedDiagnostic
            };
            let key = format!(
                "mission_fail:{}:{}",
                kind.as_str(),
                normalize_subject_key(&short.chars().take(140).collect::<String>())
            );
            if seen_keys.insert(key.clone()) {
                drafts.push(ObservationDraft {
                    kind,
                    task_id: Some(input.task_id.clone()),
                    agent_instance_id: None,
                    subject: json!({
                        "message": format!("Mission 任务执行失败（第 {} 次尝试）：{short}", input.attempt_number),
                        "reason": short,
                    }),
                    context: context.clone(),
                    metrics: metrics.clone(),
                    evidence: vec![short],
                    severity: ObservationSeverity::Medium,
                    subject_key: key,
                });
            }
        }
    }

    let positive = input.status != "failed"
        && input.status != "aborted"
        && input.verification_passed != Some(false)
        && (input.changed_files_count > 0 || input.verification_passed == Some(true));
    if positive {
        let seq = compact_sequence(&tool_seq_names, 16);
        drafts.push(ObservationDraft {
            kind: ObservationKind::SuccessfulStrategy,
            task_id: Some(input.task_id.clone()),
            agent_instance_id: None,
            subject: json!({
                "message": format!(
                    "Mission 任务交付并验证通过（{} 个文件变更），工具路径：{}",
                    input.changed_files_count, seq
                ),
                "tool_sequence": seq,
                "summary": input.summary.chars().take(300).collect::<String>(),
            }),
            context: context,
            metrics: metrics.clone(),
            evidence: vec![input.summary.chars().take(200).collect::<String>()],
            severity: ObservationSeverity::Low,
            subject_key: "verified_delivery".into(),
        });
    }

    drafts
}

impl ObservationService {
    /// Persist deterministic observations from a finished Mission attempt.
    /// Uses a stable per-attempt `run_id` key and `UNIQUE(run_id, fingerprint)`
    /// `INSERT OR IGNORE`, so repeated calls at task/mission end never duplicate
    /// rows even though Mission attempts do not create `runs` table entries.
    pub fn collect_mission_attempt(
        &self,
        input: &MissionAttemptObservationInput,
    ) -> Result<Vec<Observation>, ForgeError> {
        let drafts = mission_attempt_drafts(input);
        let run_key = format!("mission-attempt-{}", input.attempt_id);
        let created_at = input.ended_at.unwrap_or_else(now_millis);
        let genome = json!({
            "source": "mission",
            "mission_id": input.mission_id,
            "model": input.model,
            "profile": input.profile,
        })
        .to_string();
        for draft in drafts {
            let fingerprint = observation_fingerprint(draft.kind, &draft.subject_key);
            let observation = Observation {
                id: ObservationId::new(),
                kind: draft.kind,
                run_id: RunId::from(run_key.clone()),
                task_id: Some(TaskId::from(input.task_id.clone())),
                attempt_id: Some(AttemptId::from(input.attempt_id.clone())),
                agent_instance_id: None,
                agent_genome: Some(genome.clone()),
                subject: draft.subject,
                fingerprint,
                context: draft.context,
                metrics: draft.metrics,
                evidence: draft.evidence,
                severity: draft.severity,
                created_at,
            };
            self.storage.insert_observation(&observation)?;
        }
        self.list(Some(run_key.as_str()), None, 500)
    }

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
        let verification = self
            .storage
            .list_verification_results(run_id)
            .unwrap_or_default();
        let run_status = self
            .storage
            .get_run(run_id)
            .ok()
            .flatten()
            .map(|run| run.status);
        Ok(ExecutionAnalysisInput {
            run_id: run_id.to_string(),
            report,
            waste,
            tool_calls,
            verification,
            run_status,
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
        let _ = self
            .storage
            .get_run(run_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("run not found: {run_id}")))?;
        let drafts = self.analyze(run_id)?;
        let manifest_genome = self
            .storage
            .get_execution_manifest(run_id)
            .ok()
            .flatten()
            .map(|m| {
                let agent = m
                    .agent
                    .as_ref()
                    .map(|a| json!({"id": a.agent_id.as_str(), "revision": a.revision}));
                let agents: Vec<Value> = m
                    .agents
                    .iter()
                    .map(|a| json!({"id": a.agent_id.as_str(), "revision": a.revision}))
                    .collect();
                let model = m
                    .model
                    .as_ref()
                    .map(|x| json!({"provider": x.provider, "id": x.id}));
                let skills: Vec<Value> = m
                    .skills
                    .iter()
                    .map(|s| json!({"id": s.skill_id, "version": s.version}))
                    .collect();
                let knowledge: Vec<Value> = m
                    .knowledge
                    .iter()
                    .map(|k| json!({"id": k.knowledge_id, "revision": k.revision}))
                    .collect();
                json!({
                    "agent": agent,
                    "agents": agents,
                    "model": model,
                    "skills": skills,
                    "knowledge": knowledge,
                    "manifest_fingerprint": m.fingerprint,
                })
                .to_string()
            });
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
                agent_genome: manifest_genome.clone(),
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
#[path = "observations_tests.rs"]
mod tests;
