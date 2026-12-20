use forge_domain::ForgeError;
use forge_domain::*;
use forge_store::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub struct KnowledgeService {
    storage: Arc<Storage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeEffectiveness {
    pub id: String,
    pub title: String,
    pub status: String,
    pub confidence: f32,
    pub occurrences: u32,
    pub applied_count: usize,
    pub last_applied_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetroReport {
    pub run_id: String,
    pub tool_calls: usize,
    pub failed_tool_calls: usize,
    pub edit_conflicts: usize,
    pub verification_outcomes: Vec<String>,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadinessReport {
    pub total: u8,
    pub scores: BTreeMap<String, u8>,
    pub notes: Vec<String>,
    pub report_path: String,
}

/// Result of one closed self-evolution cycle: retro candidates, experiences
/// applied during the run, status upgrades, and experiences deprecated by failure feedback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolutionReport {
    pub run_id: String,
    pub retro: RetroReport,
    pub applied: Vec<String>,
    pub promoted: Vec<String>,
    pub deprecated: Vec<String>,
}

const EXPERIENCE_APPLIED_EVENT: &str = "evolution.applied";
const EVOLUTION_RETRO_EVENT: &str = "evolution.retro";
const EVOLUTION_FEEDBACK_EVENT: &str = "evolution.feedback";

impl KnowledgeService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn add_knowledge(
        &self,
        project_id: Option<&str>,
        kind: &str,
        title: &str,
        content: &str,
        source: Option<&str>,
    ) -> Result<KnowledgeItem, ForgeError> {
        let now = now_millis();
        let item = KnowledgeItem {
            id: uuid::Uuid::new_v4().to_string(),
            project_id: project_id.map(|s| s.to_string()),
            kind: kind.to_string(),
            title: title.to_string(),
            content: content.to_string(),
            source: source.map(|s| s.to_string()),
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_knowledge(&item)?;
        Ok(item)
    }

    pub fn add_knowledge_dependency(&self, knowledge_id: &str, path: &str) -> Result<(), ForgeError> {
        Ok(self.storage.add_knowledge_dependency(knowledge_id, path)?)
    }

    pub fn invalidate_for_path(&self, path: &str) -> Result<usize, ForgeError> {
        Ok(self.storage.invalidate_knowledge_for_path(path)?)
    }

    pub fn list_knowledge(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<KnowledgeItem>, ForgeError> {
        Ok(self.storage.list_knowledge(project_id, limit)?)
    }

    pub fn add_experience_candidate(
        &self,
        title: &str,
        rule: &str,
        scope: Value,
        evidence: Value,
    ) -> Result<(Experience, bool), ForgeError> {
        if let Some(mut existing) = self.storage.find_experience_by_title(title)? {
            let mut items: Vec<Value> = serde_json::from_str(&existing.evidence_json).unwrap_or_default();
            items.push(evidence);
            existing.evidence_json = serde_json::to_string(&items).unwrap_or_default();
            self.storage.bump_experience(&existing.id, &existing.evidence_json)?;
            existing.occurrences += 1;
            return Ok((existing, false));
        }
        let exp = Experience {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_string(),
            rule: rule.to_string(),
            scope_json: scope.to_string(),
            status: ExperienceStatus::Candidate,
            evidence_json: serde_json::to_string(&vec![evidence]).unwrap_or_else(|_| "[]".into()),
            occurrences: 1,
            confidence: 0.5,
            created_at: now_millis(),
            last_applied_at: None,
        };
        self.storage.insert_experience(&exp)?;
        Ok((exp, true))
    }

    pub fn list_experiences(
        &self,
        status: Option<ExperienceStatus>,
        limit: usize,
    ) -> Result<Vec<Experience>, ForgeError> {
        Ok(self.storage.list_experiences(status, limit)?)
    }

    pub fn set_experience_status(&self, id: &str, status: ExperienceStatus) -> Result<bool, ForgeError> {
        Ok(self.storage.set_experience_status(id, status)?)
    }

    /// Context fragment injected into agent prompts: project knowledge + active experiences.
    pub fn context_fragment(&self, project_id: Option<&str>, max_items: usize) -> Result<String, ForgeError> {
        Ok(self.context_fragment_with_ids(project_id, max_items)?.0)
    }

    /// Same as `context_fragment`, also returning the ids of experiences that were injected.
    pub fn context_fragment_with_ids(
        &self,
        project_id: Option<&str>,
        max_items: usize,
    ) -> Result<(String, Vec<String>), ForgeError> {
        let knowledge = self.storage.list_knowledge(project_id, max_items)?;
        let active = self.learned_experiences(max_items)?;
        if knowledge.is_empty() && active.is_empty() {
            return Ok((String::new(), Vec::new()));
        }
        let mut out = String::from("\n\nProject knowledge (verified by the team):\n");
        for item in &knowledge {
            out.push_str(&format!("- [{}] {}: {}\n", item.kind, item.title, item.content));
        }
        if !active.is_empty() {
            out.push_str("\nActive engineering experiences:\n");
            for exp in &active {
                out.push_str(&format!("- {} (confidence {:.2}, {} uses)\n", exp.rule, exp.confidence, exp.occurrences));
            }
        }
        let ids = active.into_iter().map(|e| e.id).collect();
        Ok((out, ids))
    }

    fn learned_experiences(&self, max_items: usize) -> Result<Vec<Experience>, ForgeError> {
        let mut all = self.storage.list_experiences(None, 200)?;
        all.retain(|e| matches!(e.status, ExperienceStatus::Active | ExperienceStatus::Promoted));
        all.truncate(max_items);
        Ok(all)
    }

    /// Record which active experiences were injected into a run so its outcome can adjust
    /// confidence later (the feedback edge of the evolution loop).
    pub fn record_applied_experiences(
        &self,
        run_id: &str,
        project_id: Option<&str>,
        experience_ids: &[String],
    ) -> Result<(), ForgeError> {
        if experience_ids.is_empty() {
            return Ok(());
        }
        let now = now_millis();
        for id in experience_ids {
            self.storage.mark_experience_applied(id, now)?;
        }
        self.storage.append_event(forge_store::NewEvent {
            project_id: project_id.map(str::to_string),
            run_id: Some(run_id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: EXPERIENCE_APPLIED_EVENT.into(),
            payload_json: json!({"experienceIds": experience_ids}).to_string(),
        })?;
        Ok(())
    }

    /// Closed evolution loop after a run: auto-retro candidates, apply outcome feedback to
    /// experiences injected into this run, and promote repeated candidates automatically.
    /// Idempotent: repeated calls for the same run do not re-count retro evidence or feedback.
    pub fn complete_evolution(&self, run_id: &str) -> Result<EvolutionReport, ForgeError> {
        let run = self
            .storage
            .get_run(run_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("run not found: {run_id}")))?;
        let events = self.storage.list_events(Some(run_id), 0, 2000)?;
        let existing_retro = events
            .iter()
            .rev()
            .find(|e| e.event_type == EVOLUTION_RETRO_EVENT)
            .and_then(|e| serde_json::from_str::<RetroReport>(&e.payload_json).ok());
        let retro = match existing_retro {
            Some(report) => report,
            None => {
                let report = self.retro(run_id)?;
                self.storage.append_event(forge_store::NewEvent {
                    project_id: Some(run.project_id.to_string()),
                    run_id: Some(run_id.to_string()),
                    task_id: None,
                    attempt_id: None,
                    event_type: EVOLUTION_RETRO_EVENT.into(),
                    payload_json: serde_json::to_string(&report).unwrap_or_else(|_| "{}".into()),
                })?;
                report
            }
        };

        let mut applied_ids: HashSet<String> = HashSet::new();
        let mut feedback_already_applied = false;
        for event in &events {
            if event.event_type == EVOLUTION_FEEDBACK_EVENT {
                feedback_already_applied = true;
            }
            if event.event_type != EXPERIENCE_APPLIED_EVENT {
                continue;
            }
            if let Ok(payload) = serde_json::from_str::<Value>(&event.payload_json) {
                for id in payload.get("experienceIds").and_then(|v| v.as_array()).into_iter().flatten() {
                    if let Some(id) = id.as_str() {
                        applied_ids.insert(id.to_string());
                    }
                }
            }
        }

        let success = match run.status {
            RunStatus::Completed => Some(true),
            RunStatus::Failed => Some(false),
            _ => None,
        };
        let mut applied = Vec::new();
        let mut deprecated = Vec::new();
        if !feedback_already_applied && !applied_ids.is_empty() {
            for id in &applied_ids {
                let Some(exp) = self.storage.get_experience(id)? else { continue };
                applied.push(exp.title.clone());
                if let Some(ok) = success {
                    let mut confidence = exp.confidence;
                    let mut status = exp.status;
                    if ok {
                        confidence = (confidence + 0.05).min(1.0);
                    } else {
                        confidence = (confidence - 0.15).max(0.0);
                        if confidence <= 0.25 && status != ExperienceStatus::Deprecated {
                            status = ExperienceStatus::Deprecated;
                            deprecated.push(exp.title.clone());
                        }
                    }
                    if (confidence - exp.confidence).abs() > f32::EPSILON || status != exp.status {
                        self.storage.update_experience_feedback(id, status, confidence)?;
                    }
                }
            }
            if success.is_some() {
                self.storage.append_event(forge_store::NewEvent {
                    project_id: Some(run.project_id.to_string()),
                    run_id: Some(run_id.to_string()),
                    task_id: None,
                    attempt_id: None,
                    event_type: EVOLUTION_FEEDBACK_EVENT.into(),
                    payload_json: json!({
                        "experienceIds": applied_ids.iter().cloned().collect::<Vec<_>>(),
                        "outcome": if success == Some(true) { "success" } else { "failure" },
                    })
                    .to_string(),
                })?;
            }
        }

        let mut promoted = Vec::new();
        for exp in self.storage.list_experiences(None, 500)? {
            if exp.status == ExperienceStatus::Deprecated {
                continue;
            }
            let (next_status, next_confidence) = match exp.status {
                ExperienceStatus::Candidate if exp.occurrences >= 3 => {
                    (ExperienceStatus::Validated, exp.confidence.max(0.7))
                }
                ExperienceStatus::Validated if exp.occurrences >= 5 => {
                    (ExperienceStatus::Active, exp.confidence.max(0.8))
                }
                _ => continue,
            };
            if next_status != exp.status || (next_confidence - exp.confidence).abs() > f32::EPSILON {
                self.storage.update_experience_feedback(&exp.id, next_status, next_confidence)?;
                if next_status != exp.status {
                    promoted.push(exp.title.clone());
                }
            }
        }

        Ok(EvolutionReport {
            run_id: run_id.to_string(),
            retro,
            applied,
            promoted,
            deprecated,
        })
    }

    /// Deterministic retro over persisted tool calls and verification results.
    /// Measure how often each learned experience was actually injected into runs and how
    /// its confidence evolved; used to evaluate whether knowledge is effective.
    pub fn knowledge_effectiveness(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<KnowledgeEffectiveness>, ForgeError> {
        let mut applied: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        if let Ok(events) = self.storage.list_events(None, 0, 5000) {
            for event in events {
                if event.event_type != EXPERIENCE_APPLIED_EVENT {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&event.payload_json) {
                    if let Some(ids) = value.get("experienceIds").and_then(|v| v.as_array()) {
                        for id in ids.iter().filter_map(|v| v.as_str()) {
                            *applied.entry(id.to_string()).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        let mut rows: Vec<KnowledgeEffectiveness> = self
            .storage
            .list_experiences(None, 500)?
            .into_iter()
            .filter(|exp| project_id.map(|p| exp.scope_json.is_empty() || exp.scope_json.contains(p) || exp.scope_json.contains("\"global\"")).unwrap_or(true))
            .map(|exp| KnowledgeEffectiveness {
                applied_count: applied.get(&exp.id).copied().unwrap_or(0),
                id: exp.id,
                title: exp.title,
                status: exp.status.as_str().to_string(),
                confidence: exp.confidence,
                occurrences: exp.occurrences,
                last_applied_at: exp.last_applied_at,
            })
            .collect();
        rows.sort_by(|a, b| b.applied_count.cmp(&a.applied_count).then_with(|| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal)).then_with(|| a.id.cmp(&b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    pub fn retro(&self, run_id: &str) -> Result<RetroReport, ForgeError> {
        let run = self
            .storage
            .get_run(run_id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("run not found: {run_id}")))?;
        let calls = self.storage.list_tool_calls(run_id)?;
        let verifications = self.storage.list_verification_results(run_id)?;
        let failed = calls.iter().filter(|c| !c.success).count();
        let edit_conflicts = calls
            .iter()
            .filter(|c| c.result_json.contains("EDIT_CONFLICT"))
            .count();
        let permission_denials = calls
            .iter()
            .filter(|c| c.result_json.contains("APPROVAL_DENIED") || c.result_json.contains("PERMISSION_DENIED"))
            .count();
        let verification_outcomes: Vec<String> = verifications.iter().map(|v| v.0.clone()).collect();
        let verification_failed = verification_outcomes.iter().any(|o| o == "failed" || o == "blocked");
        let write_calls = calls
            .iter()
            .filter(|c| matches!(c.name.as_str(), "write_file" | "edit_file"))
            .count();

        let scope = json!({"projectId": run.project_id, "phases": ["implement"]});
        let mut candidates = Vec::new();
        if edit_conflicts > 0 {
            let title = "Read files immediately before writing";
            self.add_experience_candidate(
                title,
                "Always call read_file right before edit_file/write_file and pass the fresh sha256 expected_hash; re-read after any EDIT_CONFLICT.",
                scope.clone(),
                json!({"runId": run_id, "editConflicts": edit_conflicts}),
            )?;
            candidates.push(title.to_string());
        }
        if verification_failed {
            let title = "Verify targeted scope before finishing";
            self.add_experience_candidate(
                title,
                "Run forge verify at the required level and fix failures before reporting completion.",
                scope.clone(),
                json!({"runId": run_id, "verificationOutcomes": verification_outcomes}),
            )?;
            candidates.push(title.to_string());
        }
        if permission_denials > 0 {
            let title = "Respect workspace policy boundaries";
            self.add_experience_candidate(
                title,
                "Request a scope change or approval instead of retrying denied writes or commands.",
                scope.clone(),
                json!({"runId": run_id, "denials": permission_denials}),
            )?;
            candidates.push(title.to_string());
        }
        if write_calls > 0 && verifications.is_empty() && run.status == RunStatus::Completed {
            let title = "Verify changes even when the task looks small";
            self.add_experience_candidate(
                title,
                "After modifying files, run at least L1/L2 verification and inspect the outcome.",
                scope,
                json!({"runId": run_id, "writeCalls": write_calls}),
            )?;
            candidates.push(title.to_string());
        }
        Ok(RetroReport {
            run_id: run_id.to_string(),
            tool_calls: calls.len(),
            failed_tool_calls: failed,
            edit_conflicts,
            verification_outcomes,
            candidates,
        })
    }

    /// Quick readiness audit with 8 deterministic dimensions; writes `.agent/readiness.md`.
    pub fn readiness_audit(
        &self,
        project_root: &Path,
        project_id: Option<&str>,
        deep: bool,
    ) -> Result<ReadinessReport, ForgeError> {
        let root = project_root.canonicalize()?;
        let head = git(&root, &["rev-parse", "--verify", "HEAD"]);
        let status = git(&root, &["status", "--porcelain"]);
        let is_git = root.join(".git").exists();
        let clean = is_git && status.as_deref().map(|s| s.trim().is_empty()).unwrap_or(false);
        let has_agents_dir = root.join(".agent").exists();
        let config_path = root.join(".agent/project.toml");
        let command_count = config_path
            .exists()
            .then(|| std::fs::read_to_string(&config_path).ok())
            .flatten()
            .map(|text| text.matches("[[commands]]").count())
            .unwrap_or(0);
        let has_manifest = root.join("Cargo.toml").exists() || root.join("package.json").exists();
        let has_readme = ["README.md", "README", "readme.md"].iter().any(|f| root.join(f).exists());
        let has_docs = root.join("docs").is_dir();
        let has_tests = root.join("tests").is_dir()
            || root.join("src").exists()
            || root.join("package.json").exists();
        let rustc_ok = command_exists("rustc");
        let node_ok = command_exists("node");
        let toolchain_ok = (root.join("Cargo.toml").exists() && rustc_ok)
            || (root.join("package.json").exists() && node_ok);

        let mut scores: BTreeMap<String, u8> = BTreeMap::new();
        scores.insert("version_control".into(), if is_git { 100 } else { 0 });
        scores.insert("clean_tree".into(), if clean { 100 } else if is_git { 40 } else { 0 });
        scores.insert("build_command".into(), if has_manifest { 80 } else { 0 });
        scores.insert("test_discovery".into(), if has_tests { 60 } else { 0 } + if command_count > 0 { 40 } else { 0 });
        scores.insert("verification_config".into(), if command_count > 0 { 100 } else { 20 });
        scores.insert("documentation".into(), if has_readme { 60 } else { 0 } + if has_docs { 40 } else { 0 });
        scores.insert("agent_config".into(), if has_agents_dir { 100 } else { 20 });
        scores.insert("toolchain".into(), if toolchain_ok { 100 } else { 30 });

        let total = (scores.values().map(|v| *v as u32).sum::<u32>() / scores.len() as u32) as u8;
        let revision = head.clone().unwrap_or_else(|| "no-git".into());

        let mut notes = Vec::new();
        notes.push(format!("git repository: {}", if is_git { "yes" } else { "no" }));
        notes.push(format!("working tree clean: {}", if clean { "yes" } else { "no" }));
        notes.push(format!("declared verification commands: {command_count}"));
        notes.push(format!("deep audit requested (additional verification planning): {deep}"));

        let mut markdown = String::new();
        markdown.push_str("# Forge Readiness Report\n\n");
        markdown.push_str(&format!("- Project: {}\n", root.display()));
        markdown.push_str(&format!("- Revision: {revision}\n"));
        markdown.push_str(&format!("- Overall score: {total}/100\n\n"));
        markdown.push_str("## Dimensions\n\n");
        for (key, score) in &scores {
            markdown.push_str(&format!("- {key}: {score}\n"));
        }
        markdown.push_str("\n## Notes\n\n");
        for note in &notes {
            markdown.push_str(&format!("- {note}\n"));
        }
        if command_count == 0 {
            markdown.push_str("\n## Suggestion\n\nDeclare verification commands in `.agent/project.toml` so Forge can run targeted checks.\n");
        }

        let agent_dir = root.join(".agent");
        std::fs::create_dir_all(&agent_dir)?;
        let report_path = agent_dir.join("readiness.md");
        std::fs::write(&report_path, &markdown)?;

        for (key, score) in &scores {
            let measurement = Measurement {
                id: uuid::Uuid::new_v4().to_string(),
                project_id: project_id.map(|s| s.to_string()),
                key: format!("readiness.{key}"),
                value: score.to_string(),
                unit: Some("score".into()),
                revision: revision.clone(),
                measured_at: now_millis(),
            };
            self.storage.insert_measurement(&measurement)?;
        }
        Ok(ReadinessReport {
            total,
            scores,
            notes,
            report_path: report_path.to_string_lossy().into_owned(),
        })
    }
}


fn git(root: &Path, args: &[&str]) -> Option<String> {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn command_exists(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::ToolCallRecord;

    #[tokio::test]
    async fn retro_creates_and_dedups_experiences() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let project = Project {
            id: ProjectId::new(),
            name: "p".into(),
            root: "/tmp/p".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.upsert_project(&project).unwrap();
        let run = Run {
            id: RunId::new(),
            project_id: project.id.clone(),
            request: "edit".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.insert_run(&run).unwrap();
        storage
            .insert_tool_call(&ToolCallRecord {
                id: "t1".into(),
                session_id: "s".into(),
                run_id: Some(run.id.to_string()),
                invocation_id: Some("i".into()),
                tool_call_id: Some("c".into()),
                name: "edit_file".into(),
                arguments_json: "{}".into(),
                result_json: "{\"error\":{\"code\":\"EDIT_CONFLICT\"},\"success\":false}".into(),
                success: false,
                duration_ms: 1,
                created_at: now_millis(),
            })
            .unwrap();
        let knowledge = KnowledgeService::new(storage.clone());
        let report = knowledge.retro(run.id.as_str()).unwrap();
        assert_eq!(report.edit_conflicts, 1);
        assert!(!report.candidates.is_empty());
        let first = knowledge.list_experiences(None, 10).unwrap();
        assert_eq!(first.len(), 2);
        // second retro dedups by title and bumps occurrences
        let calls_before = first[0].occurrences;
        knowledge.retro(run.id.as_str()).unwrap();
        let after = knowledge.list_experiences(None, 10).unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].occurrences, calls_before + 1);
        assert_eq!(after[0].status, ExperienceStatus::Candidate);
    }

    #[tokio::test]
    async fn evolution_loop_promotes_repeated_candidates_and_tracks_outcome_feedback() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let project = Project {
            id: ProjectId::new(),
            name: "p".into(),
            root: "/tmp/p".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.upsert_project(&project).unwrap();
        let insert_run = |status: RunStatus| {
            let run = Run {
                id: RunId::new(),
                project_id: project.id.clone(),
                request: "evolve".into(),
                strategy: ExecutionStrategy::Focused,
                status,
                risk: RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: now_millis(),
                updated_at: now_millis(),
            };
            storage.insert_run(&run).unwrap();
            run.id.to_string()
        };
        let completed = insert_run(RunStatus::Completed);
        let knowledge = KnowledgeService::new(storage.clone());

        for _ in 0..5 {
            knowledge
                .add_experience_candidate("Read before edit", "Always re-read before editing.", json!({}), json!({}))
                .unwrap();
        }
        knowledge.complete_evolution(&completed).unwrap();
        let after_first = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_first.iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(exp.status, ExperienceStatus::Validated, "3+ occurrences auto-validate a candidate");
        knowledge.complete_evolution(&completed).unwrap();
        let after_second = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_second.iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(exp.status, ExperienceStatus::Active, "5+ occurrences auto-activate a validated experience");

        let (fragment, ids) = knowledge.context_fragment_with_ids(Some(project.id.as_str()), 5).unwrap();
        assert!(fragment.contains("Always re-read before editing."));
        assert_eq!(ids.len(), 1, "active experience id is reported for application tracking");
        let confidence_active = knowledge
            .list_experiences(None, 10)
            .unwrap()
            .into_iter()
            .find(|e| e.id == ids[0])
            .unwrap()
            .confidence;

        knowledge.record_applied_experiences(&completed, Some(project.id.as_str()), &ids).unwrap();
        let report = knowledge.complete_evolution(&completed).unwrap();
        assert_eq!(report.applied, vec!["Read before edit".to_string()]);
        let after_success = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_success.iter().find(|e| e.title == "Read before edit").unwrap();
        assert!(exp.confidence > confidence_active, "successful application raises confidence");
        assert_eq!(exp.occurrences, 5, "repeated complete_evolution for one run is idempotent");
        assert!(exp.last_applied_at.is_some());
        let confidence_after_success = exp.confidence;
        knowledge.complete_evolution(&completed).unwrap();
        let after_repeat = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_repeat.iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(exp.confidence, confidence_after_success, "outcome feedback is applied once per run");

        let mut deprecated_seen = false;
        for _ in 0..5 {
            let failed = insert_run(RunStatus::Failed);
            knowledge.record_applied_experiences(&failed, Some(project.id.as_str()), &ids).unwrap();
            let report = knowledge.complete_evolution(&failed).unwrap();
            if !report.deprecated.is_empty() {
                deprecated_seen = true;
                break;
            }
        }
        assert!(deprecated_seen);
        let final_exp = knowledge.list_experiences(None, 10).unwrap().into_iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(final_exp.status, ExperienceStatus::Deprecated, "repeated failed applications deprecate an experience");
        let (fragment_empty, ids_empty) = knowledge.context_fragment_with_ids(Some(project.id.as_str()), 5).unwrap();
        assert!(!ids_empty.contains(&final_exp.id));
        assert!(!fragment_empty.contains("Always re-read before editing."));
    }

    #[test]
    fn knowledge_roundtrip_and_context() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage);
        service
            .add_knowledge(Some("p1"), "fact", "API entry", "All requests go through src/api", None)
            .unwrap();
        let (exp, created) = service
            .add_experience_candidate("Read before edit", "Always read first.", json!({}), json!({}))
            .unwrap();
        assert!(created);
        service.set_experience_status(&exp.id, ExperienceStatus::Active).unwrap();
        let fragment = service.context_fragment(Some("p1"), 5).unwrap();
        assert!(fragment.contains("API entry"));
        assert!(fragment.contains("Always read first"));
    }

    #[tokio::test]
    async fn readiness_writes_report_and_measurements() {
        let base = std::env::temp_dir().join(format!("forge-ready-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join(".agent")).unwrap();
        std::fs::write(base.join("README.md"), "# demo").unwrap();
        std::fs::write(base.join("Cargo.toml"), "[package]\nname=\"demo\"").unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage.clone());
        let report = service.readiness_audit(&base, None, false).unwrap();
        assert!(report.scores.contains_key("documentation"));
        assert!(Path::new(&report.report_path).exists());
        assert!(!storage.list_measurements(None, 20).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(base);
    }
}
