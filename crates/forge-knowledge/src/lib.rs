use forge_domain::ForgeError;
use forge_domain::*;
use forge_store::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

pub struct KnowledgeService {
    storage: Arc<Storage>,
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
        let knowledge = self.storage.list_knowledge(project_id, max_items)?;
        let active = self.storage.list_experiences(Some(ExperienceStatus::Active), max_items)?;
        if knowledge.is_empty() && active.is_empty() {
            return Ok(String::new());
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
        Ok(out)
    }

    /// Deterministic retro over persisted tool calls and verification results.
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
