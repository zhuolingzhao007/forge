use super::*;

impl EvolutionService {
    pub fn data_dir_path(&self) -> &Path {
        &self.data_dir
    }

    /// Create an L5 self-bootstrap proposal carrying a real Forge source patch.
    pub fn create_code_patch_proposal(
        &self,
        opportunity_id: Option<&str>,
        title_hint: Option<&str>,
        hypothesis: &str,
        patch: &CodePatchSpec,
        repo_root: &Path,
    ) -> Result<EvolutionProposal, ForgeError> {
        validate_code_patch_spec(patch)?;
        if let Some(opp_id) = opportunity_id {
            self.get_opportunity(opp_id)?;
        }
        let summary_title = title_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let s = patch.summary.trim();
                if s.is_empty() {
                    format!("自举代码补丁（{} 个文件）", patch.files.len())
                } else {
                    s.chars().take(60).collect()
                }
            });
        let now = now_millis();
        let change = json!({
            "kind": CODE_PATCH_KIND,
            "title": summary_title,
            "code_patch": {
                "summary": patch.summary,
                "forge_repo": repo_root.to_string_lossy(),
                "files": patch.files.iter().map(|f| json!({
                    "path": f.path,
                    "content": f.content,
                    "expected_blake3": f.expected_blake3,
                })).collect::<Vec<_>>(),
            },
        });
        let proposal = EvolutionProposal {
            id: EvolutionProposalId::new(),
            opportunity_id: opportunity_id.map(OpportunityId::from),
            target_kind: EvolutionTargetKind::RuntimeComponent,
            target_id: Some(CODE_PATCH_TARGET_ID.to_string()),
            baseline_revision: None,
            candidate_revision: None,
            hypothesis: if hypothesis.trim().is_empty() {
                "自举代码补丁：需经沙箱编译与独立评测验证".into()
            } else {
                hypothesis.trim().to_string()
            },
            proposed_change: change,
            risk: "high".into(),
            status: "candidate".into(),
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    pub(crate) fn persist_patch_state<F: FnOnce(&mut Value)>(
        &self,
        proposal_id: &str,
        f: F,
    ) -> Result<EvolutionProposal, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let mut change = proposal.proposed_change.clone();
        f(&mut change);
        let now = now_millis();
        self.storage.set_evolution_proposal_change(
            proposal.id.as_str(),
            &change.to_string(),
            now,
        )?;
        Ok(self.get_proposal(proposal_id)?)
    }

    pub(crate) fn persist_code_lab_meta(
        &self,
        proposal_id: &str,
        candidate: &LabCandidate,
        diffs: &[FileDiffSummary],
        build: Option<&Value>,
        eval: Option<&Value>,
        bundle_id: Option<&str>,
        experiment_id: Option<&str>,
    ) -> Result<(), ForgeError> {
        self.persist_patch_state(proposal_id, |change| {
            let patch = change.as_object_mut().and_then(|obj| {
                obj.entry("code_patch")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
            });
            if let Some(p) = patch {
                p.insert("lab_candidate_id".into(), json!(candidate.id.as_str()));
                p.insert("lab_status".into(), json!(candidate.status));
                p.insert("slot_path".into(), json!(candidate.slot_path));
                p.insert(
                    "diffs".into(),
                    serde_json::to_value(diffs).unwrap_or(Value::Null),
                );
                if let Some(b) = build {
                    p.insert("last_build".into(), b.clone());
                }
                if let Some(ev) = eval {
                    p.insert("last_eval".into(), ev.clone());
                }
                if let Some(eid) = experiment_id {
                    p.insert("last_experiment_id".into(), json!(eid));
                }
                if let Some(bid) = bundle_id {
                    p.insert("bundle_id".into(), json!(bid));
                }
            }
        })?;
        Ok(())
    }

    /// Fork a Lab candidate from the repository snapshot and apply `code_patch` ONLY
    /// inside the isolated layer; materialize into a fixed slot for incremental rebuilds.
    pub fn prepare_code_candidate(
        &self,
        proposal_id: &str,
        repo_root_override: Option<&str>,
        slot_kind: &str,
    ) -> Result<(LabCandidate, Vec<FileDiffSummary>, PathBuf), ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let spec = parse_code_patch(&proposal.proposed_change)?;
        let repo_root = find_forge_repo_root(
            &self.data_dir,
            repo_root_override.or(spec.forge_repo.as_deref()),
        )
        .map_err(ForgeError::InvalidInput)?;
        if !repo_root.is_dir() {
            return Err(ForgeError::InvalidInput(format!(
                "仓库目录不存在: {}",
                repo_root.display()
            )));
        }

        // Verify expected_blake3 against the live repo (read-only) to catch stale patches.
        for f in &spec.files {
            let abs = repo_root.join(&f.path);
            if abs.is_file() {
                let bytes = std::fs::read(&abs)?;
                let hash = blake3::hash(&bytes).to_hex().to_string();
                if let Some(expected) = &f.expected_blake3 {
                    let exp = expected.trim().to_lowercase();
                    if exp.len() == 64 && exp != hash {
                        return Err(ForgeError::InvalidInput(format!(
                            "文件 {} 自生成草稿后已被修改（基线哈希不一致），请重新读取源码生成补丁",
                            f.path
                        )));
                    }
                }
            } else if f.expected_blake3.is_some() {
                return Err(ForgeError::InvalidInput(format!(
                    "补丁期望修改已存在文件 {}，但当前仓库中不存在",
                    f.path
                )));
            }
        }

        let project = crate::ProjectService::new(self.storage.clone()).open_project(&repo_root)?;
        let store = ObjectStore::new(&self.data_dir, self.storage.clone());
        let snapshot =
            store.capture_snapshot(&project.id, &repo_root, &CaptureOptions::default())?;
        let lab = LabService::new(self.storage.clone(), &self.data_dir);
        let slot = self
            .data_dir
            .join("evolution-code-build")
            .join(format!("{slot_kind}-slot"));
        std::fs::create_dir_all(&slot)?;

        let candidate =
            lab.create_candidate(Some(project.id.as_str()), snapshot.id.as_str(), Some(&slot))?;

        // Read baseline contents from the forked workspace before writing patches.
        let workspace = lab.candidate_workspace(candidate.id.as_str())?;
        let mut before_map: BTreeMap<String, Option<String>> = BTreeMap::new();
        for f in &spec.files {
            let before = match workspace.read_file(&f.path) {
                Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
                Err(_) => None,
            };
            before_map.insert(f.path.clone(), before);
        }

        for f in &spec.files {
            lab.write_candidate_file(candidate.id.as_str(), &f.path, f.content.as_bytes())?;
        }

        let mut diffs = Vec::new();
        for f in &spec.files {
            let before_str = before_map.get(&f.path).cloned().flatten();
            let is_new = before_str.is_none();
            let before_text = before_str.as_deref().unwrap_or("");
            let (added, removed, diff_text) = unified_diff(&f.path, before_text, &f.content);
            diffs.push(FileDiffSummary {
                path: f.path.clone(),
                is_new,
                added_lines: added,
                removed_lines: removed,
                before_blake3: before_str
                    .as_ref()
                    .map(|s| blake3::hash(s.as_bytes()).to_hex().to_string()),
                after_blake3: blake3::hash(f.content.as_bytes()).to_hex().to_string(),
                diff: diff_text.chars().take(24_000).collect(),
                security_sensitive: is_security_sensitive_path(&f.path),
            });
        }

        lab.materialize_candidate(candidate.id.as_str())?;
        let candidate = lab.get_candidate(candidate.id.as_str())?;
        self.persist_code_lab_meta(proposal_id, &candidate, &diffs, None, None, None, None)?;
        Ok((candidate, diffs, repo_root))
    }

    pub fn code_candidate(&self, proposal_id: &str) -> Result<LabCandidate, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let candidate_id = proposal.proposed_change["code_patch"]["lab_candidate_id"]
            .as_str()
            .ok_or_else(|| ForgeError::InvalidInput("提案尚未生成 Lab 候选".into()))?;
        LabService::new(self.storage.clone(), &self.data_dir).get_candidate(candidate_id)
    }

    /// Record build outcome onto the proposal for UI inspection.
    pub fn record_code_build_result(
        &self,
        proposal_id: &str,
        candidate_id: &str,
        build_manifest: Value,
    ) -> Result<(), ForgeError> {
        self.persist_patch_state(proposal_id, |change| {
            if let Some(p) = change
                .as_object_mut()
                .and_then(|o| o.get_mut("code_patch"))
                .and_then(Value::as_object_mut)
            {
                p.insert("lab_candidate_id".into(), json!(candidate_id));
                p.insert("last_build".into(), build_manifest);
            }
        })?;
        Ok(())
    }

    /// Record the desktop-UI (`nsh build`) result onto the proposal for UI inspection.
    pub fn record_code_ui_build(
        &self,
        proposal_id: &str,
        candidate_id: &str,
        ui_build: Value,
    ) -> Result<(), ForgeError> {
        self.persist_patch_state(proposal_id, |change| {
            if let Some(p) = change
                .as_object_mut()
                .and_then(|o| o.get_mut("code_patch"))
                .and_then(Value::as_object_mut)
            {
                p.insert("lab_candidate_id".into(), json!(candidate_id));
                p.insert("desktop_ui_build".into(), ui_build);
            }
        })?;
        Ok(())
    }

    /// Dedicated deterministic self-test fixture (external evaluator directory separate
    /// from the workspace) used to compare baseline vs candidate desktop modules without an LLM.
    pub fn forge_selftest_fixture(&self) -> Result<IndependentFixture, ForgeError> {
        let dir = self
            .data_dir
            .join("evolution-fixtures")
            .join("forge-selftest");
        std::fs::create_dir_all(dir.join("source/src"))?;
        std::fs::create_dir_all(dir.join("evaluator"))?;
        let write = |rel: &str, content: &str| -> Result<(), ForgeError> {
            let p = dir.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(p, content)?;
            Ok(())
        };
        write(
            "fixture.toml",
            "[fixture]\nid = \"forge-selftest\"\nversion = \"2.0.0\"\ncategory = \"self-bootstrap\"\ndescription = \"Validate desktop bootstrap and project state from the compiled native module\"\ntimeout_seconds = 120\n\n[repository]\nsource = \"source\"\nbaseline = \"pinned\"\n\n[request]\ntext = \"Open this project in Forge and verify the desktop bootstrap response.\"\n\n[budget]\nmax_duration_seconds = 120\nmax_model_requests = 1\n\n[evaluation]\nindependent = true\nrequired_checks = [\"selftest\"]\n",
        )?;
        write(
            "source/README.md",
            "# Forge selftest sample workspace\nUsed to verify desktop bootstrap and project state.\n",
        )?;
        write("source/src/lib.rs", "pub fn answer() -> u32 { 42 }\n")?;
        write(
            "evaluator.toml",
            "[[commands]]\nid = \"selftest\"\nprogram = \"python3\"\nargs = [\"{evaluator}/check.py\", \"{workspace}\"]\n",
        )?;
        write(
            "evaluator/check.py",
            r#"import json, sys
from pathlib import Path

ws = Path(sys.argv[1])
report_path = ws / "selftest-result.json"
if not report_path.is_file():
    raise SystemExit("missing selftest-result.json (subject did not produce report)")
report = json.loads(report_path.read_text())
if not report.get("appVersion") or not isinstance(report.get("runs"), list):
    raise SystemExit("invalid desktop bootstrap response")
projects = report.get("projects", [])
if not any(Path(p["root"]).resolve() == ws.resolve() for p in projects):
    raise SystemExit("fixture project missing from desktop bootstrap")
if not isinstance(report.get("sequence"), int) or len(report.get("binary_blake3", "")) != 64:
    raise SystemExit("missing event sequence or desktop test digest")
print("desktop bootstrap passed", report["appVersion"])
"#,
        )?;
        load_independent_fixture(&dir).map_err(ForgeError::Other)
    }

    /// Attach last evaluation summary to proposal JSON (non-status; status comes from compare_experiment).
    pub fn record_code_eval_summary(
        &self,
        proposal_id: &str,
        experiment_id: &str,
        eval_summary: Value,
    ) -> Result<(), ForgeError> {
        self.persist_patch_state(proposal_id, |change| {
            if let Some(p) = change
                .as_object_mut()
                .and_then(|o| o.get_mut("code_patch"))
                .and_then(Value::as_object_mut)
            {
                p.insert("last_experiment_id".into(), json!(experiment_id));
                p.insert("last_eval".into(), eval_summary);
            }
        })?;
        Ok(())
    }

    /// Build a candidate bundle only from a sandboxed `built` Lab candidate whose artifacts match their recorded hashes.
    pub fn package_code_bundle(
        &self,
        proposal_id: &str,
        label: Option<&str>,
    ) -> Result<RuntimeBundle, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let patch = proposal
            .proposed_change
            .get("code_patch")
            .cloned()
            .unwrap_or(Value::Null);
        let candidate_id = patch
            .get("lab_candidate_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ForgeError::InvalidInput("尚未生成 Lab 候选，无法打包 bundle".into()))?;
        let lab = LabService::new(self.storage.clone(), &self.data_dir);
        let version = format!("selfboot.{}", forge_domain::now_millis());
        let bundle_label = label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| proposal.hypothesis.chars().take(48).collect());
        let bundle =
            lab.create_runtime_bundle(candidate_id, CODE_PATCH_TARGET_ID, &bundle_label, &version)?;
        self.persist_patch_state(proposal_id, |change| {
            if let Some(p) = change
                .as_object_mut()
                .and_then(|o| o.get_mut("code_patch"))
                .and_then(Value::as_object_mut)
            {
                p.insert("bundle_id".into(), json!(bundle.id.as_str()));
                p.insert("bundle_revision".into(), json!(bundle.revision));
                p.insert("bundle_status".into(), json!(bundle.status));
            }
        })?;
        Ok(bundle)
    }

    /// Human-approved activation of a code bundle via LabService::promote_bundle.
    /// Refuses activation without a completed non-rejected selftest experiment unless an explicit
    /// override reason is provided.
    pub fn promote_code_bundle(
        &self,
        proposal_id: &str,
        approved_by: &str,
        override_reason: Option<&str>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer, RuntimeBundle), ForgeError> {
        let approver = approved_by.trim();
        if approver.is_empty() {
            return Err(ForgeError::InvalidInput(
                "激活代码 bundle 必须填写审批人（人工确认）".into(),
            ));
        }
        let proposal = self.get_proposal(proposal_id)?;
        let patch = proposal
            .proposed_change
            .get("code_patch")
            .cloned()
            .unwrap_or(Value::Null);
        let last_build_ok = patch
            .get("last_build")
            .and_then(|b| b.get("success"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !last_build_ok {
            return Err(ForgeError::InvalidInput(
                "最近一次沙箱构建未成功（或尚未构建），禁止激活代码 bundle".into(),
            ));
        }

        let experiments = self.list_experiments(Some(proposal.id.as_str()), 20)?;
        let mut latest_contract: Option<EvolutionExperiment> = None;
        for exp in &experiments {
            if exp.specification.get("kind").and_then(Value::as_str) == Some("code_contract") {
                latest_contract = Some(exp.clone());
                break;
            }
        }
        let mut needs_override = false;
        let mut gate_reason = String::new();
        match &latest_contract {
            None => {
                needs_override = true;
                gate_reason = "尚未运行自举契约对照评测（baseline vs candidate）".into();
            }
            Some(exp) => match exp.status.as_str() {
                "evaluated" => {
                    // Check the experiment's samples for regressions: candidate task_success < baseline.
                    let samples = self.list_samples(exp.id.as_str())?;
                    let b_pass = samples
                        .iter()
                        .filter(|s| s.variant_id == "baseline" && s.task_success)
                        .count();
                    let c_pass = samples
                        .iter()
                        .filter(|s| s.variant_id == "candidate" && s.task_success)
                        .count();
                    if b_pass > c_pass {
                        needs_override = true;
                        gate_reason = format!("自举契约对照存在回归（baseline 通过 {b_pass}，candidate 通过 {c_pass}）");
                    }
                }
                other => {
                    needs_override = true;
                    gate_reason = format!("自举契约对照实验状态为 {other}（非已完成 evaluated）");
                }
            },
        }
        let override_note = override_reason.map(str::trim).filter(|s| !s.is_empty());
        if needs_override && override_note.is_none() {
            return Err(ForgeError::InvalidInput(format!(
                "{gate_reason}；如确认风险仍要激活，请填写明确的跳过理由（override reason）后重试"
            )));
        }

        let bundle_id = patch
            .get("bundle_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ForgeError::InvalidInput("尚未打包 bundle，请先执行打包步骤".into()))?;
        let lab = LabService::new(self.storage.clone(), &self.data_dir);
        let (promotion, pointer) = lab.promote_bundle(
            bundle_id,
            Some(approver),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )?;
        let bundle = lab.get_bundle(bundle_id)?;
        self.persist_patch_state(proposal_id, |change| {
            if let Some(p) = change
                .as_object_mut()
                .and_then(|o| o.get_mut("code_patch"))
                .and_then(Value::as_object_mut)
            {
                p.insert("active_bundle_id".into(), json!(bundle.id.as_str()));
                p.insert("active_bundle_revision".into(), json!(bundle.revision));
                p.insert("activated_at".into(), json!(now_millis()));
                if let Some(ui) = promotion.evidence_json.get("desktop_ui_hot_update") {
                    p.insert("desktop_ui_hot_update".into(), ui.clone());
                }
                if let Some(r) = override_note {
                    p.insert("promote_override_reason".into(), json!(r));
                }
            }
        })?;
        self.storage.set_evolution_proposal_status(
            proposal.id.as_str(),
            "promoted",
            now_millis(),
        )?;
        Ok((promotion, pointer, bundle))
    }

    pub fn rollback_code_bundle(
        &self,
        proposal_id: &str,
        approved_by: &str,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let lab = LabService::new(self.storage.clone(), &self.data_dir);
        let (rec, pointer) = lab.rollback_bundle(
            CODE_PATCH_TARGET_ID,
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            Some(approved_by.trim()),
        )?;
        self.storage.set_evolution_proposal_status(
            proposal.id.as_str(),
            "rolled_back",
            now_millis(),
        )?;
        self.persist_patch_state(proposal_id, |change| {
            if let Some(p) = change
                .as_object_mut()
                .and_then(|o| o.get_mut("code_patch"))
                .and_then(Value::as_object_mut)
            {
                p.insert("rolled_back_at".into(), json!(now_millis()));
                p.insert(
                    "rolled_back_to_revision".into(),
                    json!(pointer.active_revision),
                );
                if let Some(ui) = rec.evidence_json.get("desktop_ui_rollback") {
                    p.insert("desktop_ui_rollback".into(), ui.clone());
                }
            }
        })?;
        Ok((rec, pointer))
    }

    pub fn active_forge_bundle(&self) -> Result<Option<RuntimeBundle>, ForgeError> {
        LabService::new(self.storage.clone(), &self.data_dir).active_bundle(
            CODE_PATCH_TARGET_ID,
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
    }

    /// Read real source files from the Forge checkout for LLM patch generation.
    pub fn read_source_context(
        &self,
        repo_root_override: Option<&str>,
        paths: &[String],
    ) -> Result<Vec<Value>, String> {
        let root = find_forge_repo_root(&self.data_dir, repo_root_override)?;
        let mut out = Vec::new();
        for raw in paths.iter().take(12) {
            let clean = validate_patch_path(raw).map_err(|e| e.to_string())?;
            let abs = root.join(&clean);
            if !abs.is_file() {
                out.push(json!({ "path": clean, "exists": false, "content": "" }));
                continue;
            }
            let content =
                std::fs::read_to_string(&abs).map_err(|e| format!("读取 {clean} 失败: {e}"))?;
            let hash = blake3::hash(content.as_bytes()).to_hex().to_string();
            let total_lines = content.lines().count();
            let truncated = content.chars().count() > 28_000;
            let slice: String = content.chars().take(28_000).collect();
            out.push(json!({
                "path": clean,
                "exists": true,
                "blake3": hash,
                "totalLines": total_lines,
                "truncated": truncated,
                "content": slice,
            }));
        }
        Ok(out)
    }
}
