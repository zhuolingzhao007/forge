//! L5 self-bootstrap ("Forge updates Forge") proposal payload, sandboxed build bridge
//! and real binary evaluation subjects.
//!
//! Safety invariants enforced here:
//! - Patch paths are restricted to source subdirectories; `migrations/`, `.git/`, credentials
//!   and Cargo manifests/lockfiles can never be touched.
//! - Patches are ONLY written into a forked `VirtualWorkspace` layer and materialized into
//!   a Lab slot under `<data_dir>`. The user's live repository is never written to.
//! - Builds run through `LabService::build_candidate` (macOS Seatbelt sandbox, no network,
//!   offline cargo). Bundles require `built` + `sandboxed` + matching BLAKE3 hashes.
//! - Evaluation samples come from `LabHarness` + `CommandIndependentEvaluator` on real runs
//!   of the compiled baseline and candidate binaries.

use super::*;
use crate::lab::{BuildSpec, LabService};
use crate::lab_harness::{SubjectExecution, SubjectKind, SubjectRequest, SubjectRuntime};
use forge_artifacts::{CaptureOptions, ObjectStore};
use forge_domain::LabCandidate;
use forge_evaluation::{load_independent_fixture, IndependentFixture};
use serde::{Deserialize, Serialize};
use similar::TextDiff;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const CODE_PATCH_KIND: &str = "code_patch";
pub const CODE_PATCH_TARGET_ID: &str = "forge";
const MAX_PATCH_FILES: usize = 24;
const MAX_FILE_BYTES: usize = 400_000;
const MAX_TOTAL_BYTES: usize = 1_200_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodePatchFile {
    pub path: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_blake3: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodePatchSpec {
    #[serde(default)]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge_repo: Option<String>,
    pub files: Vec<CodePatchFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileDiffSummary {
    pub path: String,
    pub is_new: bool,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub before_blake3: Option<String>,
    pub after_blake3: String,
    pub diff: String,
    pub security_sensitive: bool,
}

/// Strict relative-path validation: only Forge source trees, no traversal, no
/// migrations, .git, target, credentials or Cargo dependency manifests.
pub fn validate_patch_path(path: &str) -> Result<String, ForgeError> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.len() > 240 {
        return Err(ForgeError::InvalidInput("补丁路径为空或超长".into()));
    }
    if trimmed.starts_with('/')
        || trimmed.contains('\\')
        || trimmed.contains('~')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err(ForgeError::InvalidInput(format!(
            "补丁路径不是安全的相对路径：{trimmed}"
        )));
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    for part in &parts {
        if part.is_empty() || *part == "." || *part == ".." {
            return Err(ForgeError::InvalidInput(format!(
                "补丁路径包含非法路径段：{trimmed}"
            )));
        }
        if part.starts_with('.') {
            return Err(ForgeError::InvalidInput(format!(
                "禁止修改隐藏文件/目录（如 .git、.env）：{trimmed}"
            )));
        }
    }
    let forbidden = [
        "migrations",
        "target",
        "node_modules",
        "dist",
        "dist",
        ".nsh",
    ];
    for f in forbidden {
        if parts.iter().any(|p| *p == f) {
            return Err(ForgeError::InvalidInput(format!(
                "禁止修改目录 {f}（迁移/构建产物不可自举篡改）：{trimmed}"
            )));
        }
    }
    let allowed_prefixes = [
        "crates/",
        "apps/cli/",
        "apps/desktop/ui/src/",
        "apps/desktop/ui/ext/ui-native/src/",
        "runtime/pi/src/",
    ];
    if !allowed_prefixes.iter().any(|p| trimmed.starts_with(p)) {
        return Err(ForgeError::InvalidInput(format!(
            "路径不在允许修改的 Forge 源码目录内（仅允许 crates/、apps/cli/、runtime/pi/src/、apps/desktop/ui/src/ 与 ext/ui-native/src/）：{trimmed}"
        )));
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let allowed_ext = match trimmed.starts_with("runtime/pi/src/")
        || trimmed.starts_with("apps/desktop/ui/src/")
    {
        true => matches!(ext, "ts" | "tsx" | "js" | "json"),
        false => matches!(ext, "rs"),
    };
    if !allowed_ext {
        return Err(ForgeError::InvalidInput(format!(
            "仅允许修改源代码文件（.rs/.ts/.tsx），不允许改 Cargo.toml/锁文件/脚本：{trimmed}"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn is_security_sensitive_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    [
        "guard",
        "approval",
        "sandbox",
        "auth",
        "secret",
        "token",
        "policy",
        "mcp.rs",
        "forge-tools/src/lib.rs",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

pub fn parse_code_patch(change: &Value) -> Result<CodePatchSpec, ForgeError> {
    let raw = change.get("code_patch").ok_or_else(|| {
        ForgeError::InvalidInput("提案缺少 proposed_change.code_patch 代码补丁载荷".into())
    })?;
    let spec: CodePatchSpec = serde_json::from_value(raw.clone())
        .map_err(|e| ForgeError::InvalidInput(format!("code_patch 格式错误: {e}")))?;
    validate_code_patch_spec(&spec)?;
    Ok(spec)
}

pub fn validate_code_patch_spec(spec: &CodePatchSpec) -> Result<(), ForgeError> {
    if spec.files.is_empty() || spec.files.len() > MAX_PATCH_FILES {
        return Err(ForgeError::InvalidInput(format!(
            "code_patch.files 数量需在 1..={MAX_PATCH_FILES} 之间"
        )));
    }
    let mut total = 0usize;
    let mut seen = std::collections::BTreeSet::new();
    for f in &spec.files {
        let clean = validate_patch_path(&f.path)?;
        if !seen.insert(clean.clone()) {
            return Err(ForgeError::InvalidInput(format!("重复的补丁路径：{clean}")));
        }
        if f.content.trim().is_empty() || f.content.len() > MAX_FILE_BYTES {
            return Err(ForgeError::InvalidInput(format!(
                "文件 {} 内容为空或超过 {}KB 上限",
                f.path,
                MAX_FILE_BYTES / 1024
            )));
        }
        total += f.content.len();
    }
    if total > MAX_TOTAL_BYTES {
        return Err(ForgeError::InvalidInput("补丁总大小超过 1.2MB 上限".into()));
    }
    Ok(())
}

/// Locate the Forge source checkout root (has workspace Cargo.toml and crates/).
pub fn find_forge_repo_root(
    data_dir: &Path,
    override_path: Option<&str>,
) -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(env_root) = std::env::var("FORGE_SELF_REPO") {
        if !env_root.trim().is_empty() {
            candidates.push(PathBuf::from(env_root));
        }
    }
    // Compile-time workspace root of forge-application (<root>/crates/forge-application).
    if let Some(p) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
    {
        candidates.push(p.to_path_buf());
    }
    // Active projects in storage whose root is Forge itself.
    if let Ok(storage) = forge_store::Storage::open(data_dir.join("forge.db")) {
        if let Ok(projects) = storage.list_projects() {
            for proj in projects {
                if Path::new(&proj.root)
                    .join("crates/forge-application")
                    .is_dir()
                {
                    candidates.push(PathBuf::from(&proj.root));
                }
            }
        }
    }
    for c in candidates {
        if let Ok(canon) = c.canonicalize() {
            if canon.join("Cargo.toml").is_file() && canon.join("crates/forge-application").is_dir()
            {
                return Ok(canon);
            }
        }
    }
    Err("找不到 Forge 源码仓库根目录（需包含 Cargo.toml 与 crates/forge-application）；请在参数中指定 forgeRepo 路径".into())
}

pub fn sandbox_code_build_spec() -> BuildSpec {
    BuildSpec {
        program: "cargo".into(),
        args: vec![
            "build".into(),
            "-p".into(),
            "forge-cli".into(),
            "--offline".into(),
        ],
        env: BTreeMap::new(),
        timeout_secs: 2400,
        binary_rel: Some("target/debug/forge".into()),
        artifact_paths: Vec::new(),
        sandbox: true,
        allow_network: false,
    }
}

fn unified_diff(path: &str, before: &str, after: &str) -> (usize, usize, String) {
    let diff = TextDiff::from_lines(before, after);
    let mut added = 0usize;
    let mut removed = 0usize;
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => added += 1,
            similar::ChangeTag::Delete => removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    let unified = diff.unified_diff().context_radius(3).to_string();
    if unified.trim().is_empty() {
        out.push_str("(内容无变化)\n");
    } else {
        out.push_str(&unified);
    }
    (added, removed, out)
}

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

    fn persist_patch_state<F: FnOnce(&mut Value)>(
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

    fn persist_code_lab_meta(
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

        let now = now_millis();
        let project = match self
            .storage
            .find_project_by_root(&repo_root.to_string_lossy())?
        {
            Some(p) => p,
            None => {
                let p = Project {
                    id: forge_domain::ProjectId::new(),
                    name: repo_root
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("forge")
                        .to_string(),
                    root: repo_root.to_string_lossy().into_owned(),
                    created_at: now,
                    updated_at: now,
                };
                self.storage.upsert_project(&p)?;
                p
            }
        };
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

    pub fn code_candidate_binary_path(&self, proposal_id: &str) -> Result<PathBuf, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let patch = proposal
            .proposed_change
            .get("code_patch")
            .cloned()
            .unwrap_or(Value::Null);
        let candidate_id = patch
            .get("lab_candidate_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ForgeError::InvalidInput("提案尚未生成 Lab 候选".into()))?;
        let lab = LabService::new(self.storage.clone(), &self.data_dir);
        let candidate = lab.get_candidate(candidate_id)?;
        Ok(PathBuf::from(candidate.slot_path).join("target/debug/forge"))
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
    /// from the workspace) used to compare baseline vs candidate Forge binaries without LLM.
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
            "[fixture]\nid = \"forge-selftest\"\nversion = \"1.0.0\"\ncategory = \"self-bootstrap\"\ndescription = \"Run the compiled Forge binary on doctor/snapshot and validate JSON output\"\ntimeout_seconds = 120\n\n[repository]\nsource = \"source\"\nbaseline = \"pinned\"\n\n[request]\nfile = \"request.md\"\n\n[budget]\nmax_duration_seconds = 120\nmax_model_requests = 1\n\n[evaluation]\nindependent = true\nrequired_checks = [\"selftest\"]\n",
        )?;
        write(
            "source/README.md",
            "# Forge selftest sample workspace\nUsed to verify CLI startup and snapshot serialization.\n",
        )?;
        write("source/src/lib.rs", "pub fn answer() -> u32 { 42 }\n")?;
        write(
            "request.md",
            "Run the Forge binary self-checks (help, doctor, snapshot) in this workspace.",
        )?;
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
help_r = report.get("help", {})
snap_r = report.get("snapshot", {})
if help_r.get("exit_code") != 0 or help_r.get("timed_out"):
    raise SystemExit(f"forge --help failed: {help_r}")
if snap_r.get("exit_code") != 0 or snap_r.get("timed_out"):
    raise SystemExit(f"forge snapshot failed: exit={snap_r.get('exit_code')} stderr={str(snap_r.get('stderr_tail'))[:300]}")
try:
    snap = json.loads(snap_r.get("stdout", ""))
except Exception as e:
    raise SystemExit(f"snapshot stdout is not valid JSON: {e}")
if not isinstance(snap, dict) or "runs" not in snap or "sequence" not in snap:
    raise SystemExit(f"snapshot JSON missing required keys: {list(snap)[:8] if isinstance(snap, dict) else type(snap)}")
# Binary BLAKE3 / version evidence must be present so the report is bound to the tested binary.
if not report.get("binary_blake3"):
    raise SystemExit("report missing binary_blake3 binding")
print("forge selftest passed; snapshot sequence=", snap.get("sequence"))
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

    /// Build a candidate bundle only from a sandboxed `built` Lab candidate whose binary hash matches.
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

fn tail_chars(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(max);
    chars[start..].iter().collect()
}

fn sha_file(path: &Path) -> String {
    std::fs::read(path)
        .map(|b| blake3::hash(&b).to_hex().to_string())
        .unwrap_or_default()
}

async fn run_binary_capture(
    binary: &Path,
    args: &[String],
    cwd: &Path,
    timeout_secs: u64,
) -> (Option<i32>, bool, String, String, u64) {
    let bin = binary.to_path_buf();
    let a = args.to_vec();
    let dir = cwd.to_path_buf();
    let fut = tokio::process::Command::new(&bin)
        .args(&a)
        .current_dir(&dir)
        .env("FORGE_NO_BUNDLE_REEXEC", "1")
        .output();
    match tokio::time::timeout(Duration::from_secs(timeout_secs.max(5)), fut).await {
        Ok(Ok(out)) => {
            let code = out.status.code();
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            (code, false, stdout, stderr, 0)
        }
        Ok(Err(e)) => (None, false, String::new(), format!("spawn failed: {e}"), 0),
        Err(_) => (
            None,
            true,
            String::new(),
            "command timed out".into(),
            timeout_secs * 1000,
        ),
    }
}

/// Subject that runs the tested Forge binary's deterministic CLI commands inside the fixture
/// workspace and writes a BLAKE3-bound report for the external evaluator to judge.
pub struct BinaryContractSubject {
    pub binary_path: PathBuf,
    pub subject_id: String,
    pub kind: SubjectKind,
    pub pi_runtime_dir: PathBuf,
}

#[async_trait::async_trait]
impl SubjectRuntime for BinaryContractSubject {
    fn id(&self) -> &str {
        &self.subject_id
    }

    fn kind(&self) -> SubjectKind {
        self.kind
    }

    async fn run(&self, request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        let started = Instant::now();
        let ws = &request.workspace;
        let data_dir = ws.join(".forge-selftest-data");
        std::fs::create_dir_all(&data_dir)?;

        let help = run_binary_capture(&self.binary_path, &["--help".into()], ws, 30).await;
        let doctor_args = vec![
            "doctor".into(),
            "--data-dir".into(),
            data_dir.to_string_lossy().into_owned(),
            "--runtime-dir".into(),
            self.pi_runtime_dir.to_string_lossy().into_owned(),
        ];
        let doctor = run_binary_capture(&self.binary_path, &doctor_args, ws, 45).await;
        let snap_args = vec![
            "snapshot".into(),
            "--workspace".into(),
            ws.to_string_lossy().into_owned(),
            "--data-dir".into(),
            data_dir.to_string_lossy().into_owned(),
            "--json".into(),
        ];
        let snapshot = run_binary_capture(&self.binary_path, &snap_args, ws, 60).await;

        let entry = |r: &(Option<i32>, bool, String, String, u64)| {
            json!({
                "exit_code": r.0,
                "timed_out": r.1,
                "stdout": tail_chars(&r.2, 20_000),
                "stderr_tail": tail_chars(&r.3, 1200),
            })
        };
        let report = json!({
            "binary": self.binary_path.to_string_lossy(),
            "binary_blake3": sha_file(&self.binary_path),
            "help": entry(&help),
            "doctor": entry(&doctor),
            "snapshot": entry(&snapshot),
        });
        std::fs::write(
            ws.join("selftest-result.json"),
            serde_json::to_string_pretty(&report).unwrap_or_default(),
        )?;

        let completed_all =
            !help.1 && !doctor.1 && !snapshot.1 && help.0.is_some() && snapshot.0.is_some();
        let duration_ms = started.elapsed().as_millis() as u64;
        Ok(SubjectExecution {
            // Execution success means the binary ran without crashing to spawn/timeout;
            // acceptance (exit codes, valid JSON) is judged independently by check.py.
            success: completed_all,
            exit_code: if completed_all { Some(0) } else { snapshot.0 },
            duration_ms,
            stdout_tail: format!(
                "selftest report written (blake3={})",
                report["binary_blake3"]
            ),
            stderr_tail: tail_chars(&format!("{}{}", doctor.3, snapshot.3), 800),
            self_reported: BTreeMap::new(),
        })
    }
}

/// Subject that runs `forge run <prompt>` with the tested binary against the fixture copy.
/// Used for real LLM task replay comparisons (network used only by the agent's model API).
pub struct BinaryAgentReplaySubject {
    pub binary_path: PathBuf,
    pub subject_id: String,
    pub kind: SubjectKind,
    pub host_data_dir: PathBuf,
    pub pi_runtime_dir: PathBuf,
    pub model_override: Option<String>,
    pub timeout_secs: u64,
}

#[async_trait::async_trait]
impl SubjectRuntime for BinaryAgentReplaySubject {
    fn id(&self) -> &str {
        &self.subject_id
    }

    fn kind(&self) -> SubjectKind {
        self.kind
    }

    async fn run(&self, request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        let started = Instant::now();
        let isolated_data = request.workspace.join(".forge-agent-data");
        std::fs::create_dir_all(&isolated_data)?;
        // Copy only non-secret settings + model definitions so the run does not pollute user runs.
        let settings_src = self.host_data_dir.join("ui-settings.json");
        if settings_src.is_file() {
            let _ = std::fs::copy(&settings_src, isolated_data.join("ui-settings.json"));
        }
        for rel in ["models.json", "auth.json"] {
            let src = self.host_data_dir.join("pi").join(rel);
            if src.is_file() {
                let dst_dir = isolated_data.join("pi");
                std::fs::create_dir_all(&dst_dir)?;
                let _ = std::fs::copy(&src, dst_dir.join(rel));
            }
        }
        let mut args = vec![
            "run".to_string(),
            request.prompt.clone(),
            "--workspace".to_string(),
            request.workspace.to_string_lossy().into_owned(),
            "--data-dir".to_string(),
            isolated_data.to_string_lossy().into_owned(),
        ];
        if let Some(m) = &self.model_override {
            if let Some((prov, id)) = m.split_once("::") {
                args.push("--provider".into());
                args.push(prov.into());
                args.push("--model".into());
                args.push(id.into());
            }
        }
        let fut = tokio::process::Command::new(&self.binary_path)
            .args(&args)
            .current_dir(&request.workspace)
            .env("FORGE_NO_BUNDLE_REEXEC", "1")
            .env("FORGE_RUNTIME_DIR", &self.pi_runtime_dir)
            .output();
        let timeout_secs = self.timeout_secs.clamp(60, 900);
        let res = tokio::time::timeout(Duration::from_secs(timeout_secs), fut).await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match res {
            Ok(Ok(out)) => {
                let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                Ok(SubjectExecution {
                    success: out.status.success(),
                    exit_code: out.status.code(),
                    duration_ms,
                    stdout_tail: tail_chars(&stdout, 4000),
                    stderr_tail: tail_chars(&stderr, 2000),
                    self_reported: BTreeMap::new(),
                })
            }
            Ok(Err(e)) => Ok(SubjectExecution {
                success: false,
                exit_code: None,
                duration_ms,
                stdout_tail: String::new(),
                stderr_tail: format!("spawn forge failed: {e}"),
                self_reported: BTreeMap::new(),
            }),
            Err(_) => Ok(SubjectExecution {
                success: false,
                exit_code: None,
                duration_ms,
                stdout_tail: String::new(),
                stderr_tail: format!("forge run timed out after {timeout_secs}s"),
                self_reported: BTreeMap::new(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_path_validator_blocks_escape_and_sensitive_paths() {
        for ok in [
            "crates/forge-application/src/evolution/replay.rs",
            "apps/cli/src/main.rs",
            "runtime/pi/src/runtime.ts",
            "apps/desktop/ui/src/components/Sidebar.tsx",
            "apps/desktop/ui/ext/ui-native/src/engineering.rs",
        ] {
            assert!(validate_patch_path(ok).is_ok(), "should allow {ok}");
        }
        for bad in [
            "/etc/passwd",
            "../Cargo.toml",
            "crates/../../migrations/0001.sql",
            ".git/HEAD",
            "migrations/0028_evil.sql",
            ".env",
            ".env.production",
            "crates/foo/.secret",
            "Cargo.toml",
            "Cargo.lock",
            "crates/forge-tools/Cargo.toml",
            "scripts/build.sh",
            "target/debug/forge",
            "resources/skills/x/SKILL.md",
            "runtime/pi/../package.json",
        ] {
            assert!(validate_patch_path(bad).is_err(), "must reject {bad}");
        }
    }

    #[test]
    fn sandbox_build_spec_is_offline_and_sandboxed() {
        let spec = sandbox_code_build_spec();
        assert!(spec.sandbox);
        assert!(!spec.allow_network);
        assert!(spec.args.iter().any(|a| a == "--offline"));
        assert_eq!(spec.binary_rel.as_deref(), Some("target/debug/forge"));
    }

    #[test]
    fn create_code_patch_proposal_persists_and_rejects_bad_patch() {
        let dir =
            std::env::temp_dir().join(format!("forge-code-prop-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = crate::Forge::open(&dir).unwrap();
        let evo = forge.evolution();
        let bad = CodePatchSpec {
            summary: "x".into(),
            forge_repo: None,
            files: vec![CodePatchFile {
                path: "migrations/1.sql".into(),
                content: "drop".into(),
                expected_blake3: None,
            }],
        };
        assert!(evo
            .create_code_patch_proposal(None, None, "h", &bad, Path::new("/tmp"))
            .is_err());

        let good = CodePatchSpec {
            summary: "改进 doctor 输出".into(),
            forge_repo: None,
            files: vec![CodePatchFile {
                path: "apps/cli/src/main.rs".into(),
                content: "fn main() {}\n".into(),
                expected_blake3: None,
            }],
        };
        let p = evo
            .create_code_patch_proposal(None, None, "验证自举提案", &good, Path::new("/tmp"))
            .unwrap();
        assert_eq!(p.target_kind, EvolutionTargetKind::RuntimeComponent);
        assert_eq!(p.status, "candidate");
        assert_eq!(p.risk, "high");
        let parsed = parse_code_patch(&p.proposed_change).unwrap();
        assert_eq!(parsed.files[0].path, "apps/cli/src/main.rs");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn selftest_fixture_loads() {
        let dir = std::env::temp_dir().join(format!(
            "forge-selftest-fix-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = crate::Forge::open(&dir).unwrap();
        let fixture = forge.evolution().forge_selftest_fixture().unwrap();
        assert_eq!(fixture.id, "forge-selftest");
        assert!(fixture.evaluator_dir != fixture.source_dir);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Real Seatbelt-sandboxed offline cargo build of Forge CLI from an isolated slot.
    #[test]
    #[ignore = "runs a real multi-minute sandboxed cargo build"]
    fn real_sandbox_forge_build() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let dir = std::env::temp_dir()
                .join(format!("forge-real-sbx-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            let forge = crate::Forge::open(&dir).unwrap();
            let evo = forge.evolution();
            let repo_root = find_forge_repo_root(&dir, None).unwrap();
            eprintln!("[selftest] repo_root={}", repo_root.display());

            let rel = "apps/cli/src/self_boot.rs";
            let abs = repo_root.join(rel);
            let orig = std::fs::read_to_string(&abs).unwrap();
            let patched = orig.replace(
                "pub(crate) fn maybe_reexec_active_bundle() {",
                "// self-bootstrap e2e marker\npub(crate) fn maybe_reexec_active_bundle() {",
            );
            assert_ne!(patched, orig);
            let spec = CodePatchSpec {
                summary: "e2e marker".into(),
                forge_repo: Some(repo_root.to_string_lossy().into_owned()),
                files: vec![CodePatchFile {
                    path: rel.into(),
                    content: patched,
                    expected_blake3: Some(blake3::hash(orig.as_bytes()).to_hex().to_string()),
                }],
            };
            let p = evo
                .create_code_patch_proposal(
                    None,
                    Some("e2e sandbox build"),
                    "verify sandbox build",
                    &spec,
                    &repo_root,
                )
                .unwrap();
            let (cand, diffs, _) = evo
                .prepare_code_candidate(p.id.as_str(), None, "e2e")
                .unwrap();
            assert_eq!(diffs.len(), 1);
            assert_eq!(
                std::fs::read_to_string(&abs).unwrap(),
                orig,
                "live repo untouched"
            );
            let slot = PathBuf::from(&cand.slot_path);
            assert!(std::fs::read_to_string(slot.join(rel))
                .unwrap()
                .contains("self-bootstrap e2e marker"));

            let lab = LabService::new(forge.storage.clone(), &dir);
            let started = Instant::now();
            let built = lab
                .build_candidate(cand.id.as_str(), sandbox_code_build_spec())
                .await
                .unwrap();
            eprintln!(
                "[selftest] build status={} elapsed={:?} exit={:?}",
                built.status,
                started.elapsed(),
                built.manifest["build"]["exit_code"]
            );
            if built.status != "built" {
                eprintln!(
                    "[selftest] stderr_tail=\n{}",
                    built.manifest["build"]["stderr_tail"]
                );
                eprintln!(
                    "[selftest] stdout_tail=\n{}",
                    built.manifest["build"]["stdout_tail"]
                );
                panic!("sandbox build failed");
            }
            let bin = slot.join("target/debug/forge");
            assert!(bin.is_file());
            let fixture = evo.forge_selftest_fixture().unwrap();
            let ws = dir.join("ws-check");
            forge_evaluation::prepare_fixture_workspace(&fixture, &ws).unwrap();
            let subject = BinaryContractSubject {
                binary_path: bin,
                subject_id: "candidate".into(),
                kind: SubjectKind::Candidate,
                pi_runtime_dir: repo_root.join("runtime/pi"),
            };
            let eval = crate::LabHarness
                .evaluate(&subject, &fixture, &ws, "selftest")
                .await
                .unwrap();
            eprintln!(
                "[selftest] LabHarness task_success={} checks_passed={} checks={:?}",
                eval.outcome.task_success, eval.outcome.checks_passed, eval.outcome.checks
            );
            assert!(
                eval.outcome.checks_passed,
                "independent selftest checks must pass"
            );
            eprintln!("[selftest] ALL PASSED in {:?}", started.elapsed());
            let _ = std::fs::remove_dir_all(dir);
        });
    }
}
