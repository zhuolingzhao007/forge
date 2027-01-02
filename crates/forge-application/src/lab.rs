//! Forge Lab service: isolated candidate source layers/build slots and versioned
//! runtime bundles with explicit approval and pointer-based rollback.

use forge_artifacts::ObjectStore;

use forge_domain::*;

use forge_environment::{ProcessSpec, ProcessSupervisor};

use forge_store::Storage;

use forge_workspace::{MaterializedWorkspace, Materializer, VirtualWorkspace, WorkspaceWrite};

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::collections::BTreeMap;

use std::path::{Path, PathBuf};

use std::sync::Arc;

mod builds;
#[allow(unused_imports)]
pub(crate) use builds::*;
mod bundles;
#[allow(unused_imports)]
pub(crate) use bundles::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildSpec {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default = "default_build_timeout")]
    pub timeout_secs: u64,
    /// Optional custom executable, relative to the slot. Desktop bundles use NSH artifacts.
    #[serde(default)]
    pub binary_rel: Option<String>,
    /// Additional artifact paths relative to the slot to record.
    #[serde(default)]
    pub artifact_paths: Vec<String>,
    /// Wrap the build command in the macOS Seatbelt sandbox (no network, writes
    /// limited to the slot, data dir, cargo home and temp dir). Defaults to on.
    #[serde(default = "default_sandbox_enabled")]
    pub sandbox: bool,
    /// Allow network access inside the sandbox (default false). Recorded in
    /// the candidate build manifest.
    #[serde(default)]
    pub allow_network: bool,
}

/// Resolves the Pi runtime directory recorded in a runtime bundle manifest,
/// only when the bundled runtime is actually runnable: `dist/main.js` exists and
/// `node_modules` is installed. Snapshots exclude gitignored `node_modules`, so
/// bundles built from a plain snapshot fall back to the built-in runtime.
pub fn bundle_pi_runtime_dir(manifest: &Value) -> Option<PathBuf> {
    let path = manifest.pointer("/pi_runtime_dist/path")?.as_str()?;
    let main_js = PathBuf::from(path);
    if !main_js.is_file() {
        return None;
    }
    let pi_root = main_js.parent()?.parent()?;
    if !pi_root.join("node_modules").is_dir() {
        return None;
    }
    Some(pi_root.to_path_buf())
}

fn default_build_timeout() -> u64 {
    1800
}

fn default_sandbox_enabled() -> bool {
    true
}

impl Default for BuildSpec {
    fn default() -> Self {
        Self {
            program: "cargo".into(),
            args: vec![
                "test".into(),
                "--manifest-path".into(),
                "apps/desktop/ui/ext/ui-native/Cargo.toml".into(),
                "--lib".into(),
                "--no-run".into(),
                "--offline".into(),
                "--locked".into(),
                "--message-format=json-render-diagnostics".into(),
            ],
            env: BTreeMap::new(),
            timeout_secs: default_build_timeout(),
            binary_rel: None,
            artifact_paths: Vec::new(),
            sandbox: default_sandbox_enabled(),
            allow_network: false,
        }
    }
}

#[derive(Clone)]
pub struct LabService {
    storage: Arc<Storage>,
    data_dir: PathBuf,
    /// Overrides the repo root used for desktop-UI hot updates (tests).
    desktop_ui_repo_root: Option<PathBuf>,
}

pub(crate) fn safe_rel(rel: &str) -> Result<&str, ForgeError> {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.split('/').any(|part| part == ".." || part == "")
    {
        return Err(ForgeError::InvalidInput(format!(
            "invalid relative path: {rel}"
        )));
    }
    Ok(trimmed)
}

pub(crate) fn artifact_metadata(slot: &Path, rel: &str) -> Result<Option<Value>, ForgeError> {
    let rel = safe_rel(rel)?;
    let path = slot.join(rel);
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path)?;
    let hash = blake3::hash(&bytes).to_hex().to_string();
    Ok(Some(json!({
        "path": rel,
        "bytes": bytes.len(),
        "blake3": hash,
    })))
}

// Cargo hashes test executable names. Only accept the ui-native output from this build.
fn desktop_test_artifact(slot: &Path, output: &str) -> Result<Value, ForgeError> {
    let target = slot.join("target").canonicalize()?;
    for line in output.lines().rev() {
        let Ok(row) = serde_json::from_str::<Value>(line) else { continue };
        if row["reason"] != "compiler-artifact" || row["target"]["name"] != "ui_native"
            || row["profile"]["test"] != true
        {
            continue;
        }
        let Some(exe) = row["executable"].as_str() else { continue };
        let path = Path::new(exe).canonicalize()?;
        if let Ok(suffix) = path.strip_prefix(&target) {
            let rel = Path::new("target").join(suffix);
            if let Some(meta) = artifact_metadata(slot, &rel.to_string_lossy())? {
                return Ok(meta);
            }
        }
    }
    Err(ForgeError::InvalidInput("未找到本次编译的桌面验证程序".into()))
}

pub fn desktop_test_path(candidate: &LabCandidate) -> Result<PathBuf, ForgeError> {
    let meta = &candidate.manifest["build"]["desktop_test"];
    let rel = meta["path"].as_str().ok_or_else(|| {
        ForgeError::InvalidInput("请先运行桌面隔离构建与评测".into())
    })?;
    let slot = Path::new(&candidate.slot_path);
    if candidate.manifest["build"]["sandboxed"] != true
        || candidate.manifest["build"]["success"] != true
        || artifact_metadata(slot, rel)?.as_ref() != Some(meta)
    {
        return Err(ForgeError::InvalidInput("桌面验证程序已变更，请重新构建".into()));
    }
    Ok(slot.join(rel))
}

impl LabService {
    pub fn new(storage: Arc<Storage>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            storage,
            data_dir: data_dir.into(),
            desktop_ui_repo_root: None,
        }
    }

    /// Overrides the live Forge repo root used to apply desktop-UI hot updates.
    pub fn with_desktop_ui_repo_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.desktop_ui_repo_root = Some(root.into());
        self
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn objects(&self) -> Arc<ObjectStore> {
        Arc::new(ObjectStore::new(&self.data_dir, self.storage.clone()))
    }

    pub fn create_candidate(
        &self,
        project_id: Option<&str>,
        base_snapshot_id: &str,
        slot_path: Option<&Path>,
    ) -> Result<LabCandidate, ForgeError> {
        // Validate base snapshot exists before forking.
        self.objects().get_snapshot(base_snapshot_id)?;
        let workspace = VirtualWorkspace::fork(
            self.storage.clone(),
            &self.data_dir,
            base_snapshot_id,
            Some("forge-lab"),
        )?;
        let id = LabCandidateId::new();
        let slot = slot_path
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| self.data_dir.join("lab/slots").join(id.as_str()));
        let now = now_millis();
        let candidate = LabCandidate {
            id,
            project_id: project_id.map(|s| s.to_string()),
            base_snapshot_id: base_snapshot_id.to_string(),
            layer_id: Some(workspace.layer().id.as_str().to_string()),
            slot_path: slot.to_string_lossy().into_owned(),
            status: "created".into(),
            manifest: json!({
                "base_snapshot": base_snapshot_id,
                "layer_id": workspace.layer().id.as_str(),
                "layer_revision": workspace.layer().revision,
            }),
            build_log_blob: None,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_lab_candidate(&candidate)?;
        Ok(candidate)
    }

    pub fn get_candidate(&self, id: &str) -> Result<LabCandidate, ForgeError> {
        self.storage
            .get_lab_candidate(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("lab candidate not found: {id}")))
    }

    pub fn list_candidates(&self, limit: usize) -> Result<Vec<LabCandidate>, ForgeError> {
        Ok(self.storage.list_lab_candidates(limit)?)
    }

    pub fn candidate_workspace(&self, id: &str) -> Result<VirtualWorkspace, ForgeError> {
        let candidate = self.get_candidate(id)?;
        let layer_id = candidate
            .layer_id
            .ok_or_else(|| ForgeError::InvalidInput("lab candidate has no source layer".into()))?;
        VirtualWorkspace::open(self.storage.clone(), &self.data_dir, &layer_id)
    }

    pub fn write_candidate_file(
        &self,
        id: &str,
        path: &str,
        content: &[u8],
    ) -> Result<WorkspaceWrite, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        if matches!(candidate.status.as_str(), "promoted" | "rejected") {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} is {}, cannot edit",
                candidate.id, candidate.status
            )));
        }
        let mut workspace = self.candidate_workspace(id)?;
        let expected = match workspace.effective_leaves().get(path) {
            Some(TreeEntry::File { content, .. }) => Some(*content),
            _ => None,
        };
        let written = workspace.write_file(path, content, expected, None)?;
        candidate.status = "created".into();
        candidate.updated_at = now_millis();
        candidate.manifest["layer_revision"] = json!(written.revision);
        candidate.manifest["modified_paths"] = json!(workspace.modified_paths());
        self.storage.update_lab_candidate(&candidate)?;
        Ok(written)
    }

    /// Checkpoint the candidate layer into an immutable snapshot and sync it to
    /// the candidate's isolated build slot.
    pub fn materialize_candidate(&self, id: &str) -> Result<MaterializedWorkspace, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        let workspace = self.candidate_workspace(id)?;
        let snapshot = workspace.checkpoint_snapshot()?;
        let materializer = Materializer::new(workspace.objects().clone());
        let slot = PathBuf::from(&candidate.slot_path);
        let materialized = materializer.materialize_snapshot(snapshot.id.as_str(), &slot)?;
        candidate.status = "materialized".into();
        candidate.updated_at = now_millis();
        candidate.manifest["materialized_snapshot"] = json!(snapshot.id.as_str());
        candidate.manifest["materialized_files"] = json!(materialized.file_count);
        candidate.manifest["slot"] = json!(slot.to_string_lossy());
        self.storage.update_lab_candidate(&candidate)?;
        Ok(materialized)
    }
}

#[cfg(test)]
#[path = "lab_tests.rs"]
mod tests;
