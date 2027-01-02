//! Deterministic observation detectors (Phase A02). Reuses the metrics and
//! waste findings from `forge-observability` instead of re-deriving traces.

use forge_domain::*;

use forge_observability::{analyze_waste, build_run_report, RunReport, WasteFinding, WasteReport};

use forge_store::{Storage, ToolCallRecord};

use serde_json::{json, Value};

use std::collections::BTreeMap;

use std::sync::Arc;

mod detectors;

#[allow(unused_imports)]
pub use detectors::*;
#[allow(unused_imports)]
use detectors::*;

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
