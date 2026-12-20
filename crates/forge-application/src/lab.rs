//! Forge Lab service: isolated candidate source layers/build slots and versioned
//! runtime bundles with explicit approval and pointer-based rollback.

use forge_artifacts::ObjectStore;
use forge_domain::*;
use forge_environment::{ProcessSpec, ProcessSupervisor};
use forge_store::Storage;
use forge_workspace::{Materializer, MaterializedWorkspace, VirtualWorkspace, WorkspaceWrite};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildSpec {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default = "default_build_timeout")]
    pub timeout_secs: u64,
    /// Path relative to the slot of the built binary (default target/debug/forge).
    #[serde(default)]
    pub binary_rel: Option<String>,
    /// Additional artifact paths relative to the slot to record.
    #[serde(default)]
    pub artifact_paths: Vec<String>,
}

fn default_build_timeout() -> u64 {
    1800
}

impl Default for BuildSpec {
    fn default() -> Self {
        Self {
            program: "cargo".into(),
            args: vec!["build".into(), "-p".into(), "forge-cli".into()],
            env: BTreeMap::new(),
            timeout_secs: default_build_timeout(),
            binary_rel: Some("target/debug/forge".into()),
            artifact_paths: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct LabService {
    storage: Arc<Storage>,
    data_dir: PathBuf,
}

fn safe_rel(rel: &str) -> Result<&str, ForgeError> {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.split('/').any(|part| part == ".." || part == "")
    {
        return Err(ForgeError::InvalidInput(format!("invalid relative path: {rel}")));
    }
    Ok(trimmed)
}

fn artifact_metadata(slot: &Path, rel: &str) -> Result<Option<Value>, ForgeError> {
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

impl LabService {
    pub fn new(storage: Arc<Storage>, data_dir: impl Into<PathBuf>) -> Self {
        Self { storage, data_dir: data_dir.into() }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn objects(&self) -> Arc<ObjectStore> {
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
        let workspace = VirtualWorkspace::fork(self.storage.clone(), &self.data_dir, base_snapshot_id, Some("forge-lab"))?;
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

    pub fn write_candidate_file(&self, id: &str, path: &str, content: &[u8]) -> Result<WorkspaceWrite, ForgeError> {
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

    pub async fn build_candidate(&self, id: &str, spec: BuildSpec) -> Result<LabCandidate, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        if candidate.status != "materialized" && candidate.status != "built" && candidate.status != "failed" {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be materialized before build (status={})",
                candidate.id, candidate.status
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        if !slot.is_dir() {
            return Err(ForgeError::InvalidInput(format!(
                "candidate slot does not exist: {}",
                slot.display()
            )));
        }
        let spec = spec;
        let mut process = ProcessSpec::new(spec.program.clone(), spec.args.clone(), slot.clone(), spec.timeout_secs.max(1));
        process.env = spec.env.clone();
        let supervisor = ProcessSupervisor::new(Some(self.data_dir.clone()));
        let started = std::time::Instant::now();
        let outcome = supervisor.run(process).await;
        let (success, exit_code, stdout, stderr, duration_ms, error_text) = match outcome {
            Ok(output) => (
                output.exit_code == Some(0),
                output.exit_code,
                output.stdout,
                output.stderr,
                output.duration_ms,
                None,
            ),
            Err(err) => (false, None, String::new(), String::new(), started.elapsed().as_millis() as u64, Some(err.to_string())),
        };
        let full_log = format!("$ {} {}\n--- stdout ---\n{}\n--- stderr ---\n{}\n{}", spec.program, spec.args.join(" "), stdout, stderr, error_text.clone().unwrap_or_default());
        let log_blob = self.objects().put_blob_bytes(full_log.as_bytes())?;
        candidate.build_log_blob = Some(log_blob.to_hex());
        candidate.updated_at = now_millis();
        candidate.status = if success { "built".into() } else { "failed".into() };
        let mut manifests = Vec::new();
        if success {
            if let Some(rel) = &spec.binary_rel {
                if let Some(meta) = artifact_metadata(&slot, rel)? {
                    candidate.manifest["binary_rel"] = json!(safe_rel(rel)?);
                    manifests.push(meta);
                } else {
                    candidate.manifest["binary_rel"] = json!(safe_rel(rel)?);
                    candidate.manifest["binary_missing_after_build"] = json!(true);
                }
            }
            for rel in &spec.artifact_paths {
                if let Some(meta) = artifact_metadata(&slot, rel)? {
                    manifests.push(meta);
                }
            }
        }
        candidate.manifest["build"] = json!({
            "program": spec.program,
            "args": spec.args,
            "success": success,
            "exit_code": exit_code,
            "duration_ms": duration_ms,
            "error": error_text,
            "stdout_tail": tail(&stdout, 4000),
            "stderr_tail": tail(&stderr, 4000),
            "log_blob": log_blob.to_hex(),
            "artifacts": manifests,
            "built_at": now_millis(),
        });
        self.storage.update_lab_candidate(&candidate)?;
        Ok(candidate)
    }

    pub fn create_runtime_bundle(
        &self,
        candidate_id: &str,
        target_id: &str,
        label: &str,
        version: &str,
    ) -> Result<RuntimeBundle, ForgeError> {
        let candidate = self.get_candidate(candidate_id)?;
        if candidate.status != "built" {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be built before creating a runtime bundle (status={})",
                candidate.id, candidate.status
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        let binary_rel = candidate
            .manifest
            .get("binary_rel")
            .and_then(|v| v.as_str())
            .unwrap_or("target/debug/forge");
        let binary_rel = safe_rel(binary_rel)?.to_string();
        let binary_abs = slot.join(&binary_rel);
        if !binary_abs.is_file() {
            return Err(ForgeError::InvalidInput(format!(
                "candidate binary not found in slot: {}",
                binary_abs.display()
            )));
        }
        let binary_meta = artifact_metadata(&slot, &binary_rel)?.unwrap_or(Value::Null);
        let pi_runtime = slot.join("runtime/pi/dist/main.js");
        let resources = slot.join("resources");
        let now = now_millis();
        let manifest = json!({
            "target_id": target_id,
            "label": label,
            "version": version,
            "candidate_id": candidate.id.as_str(),
            "source_snapshot": candidate.manifest.get("materialized_snapshot").cloned().unwrap_or(Value::Null),
            "base_snapshot": candidate.base_snapshot_id,
            "slot_path": candidate.slot_path,
            "binary": {
                "rel": binary_rel,
                "path": binary_abs.to_string_lossy(),
                "exists": true,
                "bytes": binary_meta.get("bytes"),
                "blake3": binary_meta.get("blake3"),
            },
            "pi_runtime_dist": {
                "path": pi_runtime.to_string_lossy(),
                "exists": pi_runtime.is_file(),
            },
            "resources_dir": {
                "path": resources.to_string_lossy(),
                "exists": resources.is_dir(),
            },
            "protocol": {
                "runtime_wire": "ndjson-jsonrpc-2.0",
                "schema_version": env!("CARGO_PKG_VERSION"),
            },
            "build": candidate.manifest.get("build").cloned().unwrap_or(Value::Null),
            "created_at": now,
        });
        let manifest_hash = blake3::hash(serde_json::to_string(&manifest)?.as_bytes()).to_hex().to_string();
        let revision = self.storage.max_runtime_bundle_revision(target_id)? + 1;
        let bundle = RuntimeBundle {
            id: RuntimeBundleId::new(),
            candidate_id: Some(candidate.id.to_string()),
            target_id: target_id.to_string(),
            revision,
            label: label.to_string(),
            version: version.to_string(),
            manifest,
            manifest_hash,
            status: "candidate".into(),
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_runtime_bundle(&bundle)?;
        Ok(bundle)
    }

    pub fn get_bundle(&self, id: &str) -> Result<RuntimeBundle, ForgeError> {
        self.storage
            .get_runtime_bundle(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("runtime bundle not found: {id}")))
    }

    pub fn list_bundles(&self, target_id: Option<&str>, limit: usize) -> Result<Vec<RuntimeBundle>, ForgeError> {
        Ok(self.storage.list_runtime_bundles(target_id, limit)?)
    }

    pub fn active_bundle(
        &self,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<Option<RuntimeBundle>, ForgeError> {
        let Some(pointer) = self.storage.get_active_revision(
            RUNTIME_BUNDLE_TARGET_KIND,
            target_id,
            scope_kind,
            scope_id,
        )? else {
            return Ok(None);
        };
        Ok(self.storage.get_runtime_bundle_by_revision(target_id, pointer.active_revision)?)
    }

    /// Explicit-approval promotion of a candidate bundle to the active pointer.
    pub fn promote_bundle(
        &self,
        bundle_id: &str,
        approved_by: Option<&str>,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let approver = approved_by
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ForgeError::InvalidInput("runtime bundle promotion requires --approved-by NAME".into()))?;
        let mut bundle = self.get_bundle(bundle_id)?;
        if bundle.status == "active" {
            return Err(ForgeError::InvalidInput("runtime bundle is already active".into()));
        }
        let previous_pointer = self.storage.get_active_revision(
            RUNTIME_BUNDLE_TARGET_KIND,
            &bundle.target_id,
            scope_kind,
            scope_id,
        )?;
        if let Some(pointer) = &previous_pointer {
            if let Some(previous_bundle) = self
                .storage
                .get_runtime_bundle_by_revision(&bundle.target_id, pointer.active_revision)?
            {
                if previous_bundle.id != bundle.id {
                    self.storage
                        .update_runtime_bundle_status(previous_bundle.id.as_str(), "retired", now_millis())?;
                }
            }
        }
        let now = now_millis();
        self.storage.update_runtime_bundle_status(bundle.id.as_str(), "active", now)?;
        bundle.status = "active".into();
        bundle.updated_at = now;
        if let Some(candidate_id) = &bundle.candidate_id {
            if let Ok(mut candidate) = self.get_candidate(candidate_id) {
                candidate.status = "promoted".into();
                candidate.updated_at = now;
                self.storage.update_lab_candidate(&candidate)?;
            }
        }
        let pointer = ActiveRevisionPointer {
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: bundle.target_id.clone(),
            scope_kind: scope_kind.to_string(),
            scope_id: scope_id.to_string(),
            active_revision: bundle.revision,
            previous_revision: previous_pointer.as_ref().map(|p| p.active_revision),
            generation: previous_pointer.map(|p| p.generation + 1).unwrap_or(1),
            updated_at: now,
        };
        self.storage.set_active_revision(&pointer)?;
        let promotion = PromotionRecord {
            id: PromotionId::new(),
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: bundle.target_id.clone(),
            old_revision: pointer.previous_revision,
            new_revision: Some(bundle.revision),
            decision: "promoted".into(),
            approved_by: Some(approver.to_string()),
            created_at: now,
            rolled_back_at: None,
        };
        self.storage.insert_promotion(&promotion)?;
        Ok((promotion, pointer))
    }

    /// Switch the active pointer back to the previous bundle revision.
    pub fn rollback_bundle(
        &self,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
        approved_by: Option<&str>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let pointer = self
            .storage
            .get_active_revision(RUNTIME_BUNDLE_TARGET_KIND, target_id, scope_kind, scope_id)?
            .ok_or_else(|| ForgeError::InvalidInput("no active runtime bundle for target".into()))?;
        let previous_revision = pointer
            .previous_revision
            .ok_or_else(|| ForgeError::InvalidInput("active runtime bundle has no previous revision".into()))?;
        let previous_bundle = self
            .storage
            .get_runtime_bundle_by_revision(target_id, previous_revision)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("previous runtime bundle revision {previous_revision} not found")))?;
        let now = now_millis();
        if let Some(current) = self.storage.get_runtime_bundle_by_revision(target_id, pointer.active_revision)? {
            self.storage.update_runtime_bundle_status(current.id.as_str(), "retired", now)?;
        }
        self.storage.update_runtime_bundle_status(previous_bundle.id.as_str(), "active", now)?;
        self.storage.mark_latest_promotion_rolled_back(RUNTIME_BUNDLE_TARGET_KIND, target_id, now)?;
        let new_pointer = ActiveRevisionPointer {
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: target_id.to_string(),
            scope_kind: scope_kind.to_string(),
            scope_id: scope_id.to_string(),
            active_revision: previous_revision,
            previous_revision: Some(pointer.active_revision),
            generation: pointer.generation + 1,
            updated_at: now,
        };
        self.storage.set_active_revision(&new_pointer)?;
        let record = PromotionRecord {
            id: PromotionId::new(),
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: target_id.to_string(),
            old_revision: Some(pointer.active_revision),
            new_revision: Some(previous_revision),
            decision: "rolled_back".into(),
            approved_by: approved_by.map(|s| s.to_string()),
            created_at: now,
            rolled_back_at: None,
        };
        self.storage.insert_promotion(&record)?;
        Ok((record, new_pointer))
    }
}

fn tail(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-lab-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed_snapshot(storage: Arc<Storage>, data_dir: &Path) -> ProjectSnapshot {
        let project_root = data_dir.join("project");
        std::fs::create_dir_all(project_root.join("src")).unwrap();
        std::fs::write(project_root.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
        let objects = ObjectStore::new(data_dir, storage);
        objects
            .capture_snapshot(&ProjectId::from("p1"), &project_root, &forge_artifacts::CaptureOptions::default())
            .unwrap()
    }

    #[tokio::test]
    async fn candidate_layer_materialize_build_bundle_and_promotion_rollback() {
        let dir = temp_dir("lifecycle");
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
        let snapshot = seed_snapshot(storage.clone(), &data_dir);
        let service = LabService::new(storage.clone(), &data_dir);

        let candidate = service.create_candidate(Some("p1"), snapshot.id.as_str(), None).unwrap();
        assert_eq!(candidate.status, "created");
        service
            .write_candidate_file(candidate.id.as_str(), "src/candidate.txt", b"candidate source\n")
            .unwrap();
        let materialized = service.materialize_candidate(candidate.id.as_str()).unwrap();
        assert_eq!(materialized.file_count, 2);
        let slot = PathBuf::from(&service.get_candidate(candidate.id.as_str()).unwrap().slot_path);
        assert_eq!(std::fs::read_to_string(slot.join("src/candidate.txt")).unwrap(), "candidate source\n");
        assert_eq!(std::fs::read_to_string(slot.join("src/lib.rs")).unwrap(), "pub fn a() {}\n");
        // original project directory is untouched
        assert!(!data_dir.join("project/src/candidate.txt").exists());

        let built = service
            .build_candidate(
                candidate.id.as_str(),
                BuildSpec {
                    program: "sh".into(),
                    args: vec![
                        "-c".into(),
                        "mkdir -p target/debug && printf '#!/bin/sh\\necho candidate-ok\\n' > target/debug/forge && chmod +x target/debug/forge".into(),
                    ],
                    binary_rel: Some("target/debug/forge".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(built.status, "built", "manifest: {}", built.manifest);
        assert!(built.manifest["build"]["artifacts"].as_array().unwrap().len() == 1);
        assert!(built.build_log_blob.is_some());

        let bundle1 = service
            .create_runtime_bundle(candidate.id.as_str(), "forge", "candidate-1", "0.1.1")
            .unwrap();
        assert_eq!(bundle1.revision, 1);
        assert_eq!(bundle1.manifest["binary"]["exists"], true);
        // approve required
        assert!(service.promote_bundle(bundle1.id.as_str(), None, GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).is_err());
        let (promotion, pointer) = service
            .promote_bundle(bundle1.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(promotion.new_revision, Some(1));
        assert_eq!(pointer.active_revision, 1);
        assert_eq!(service.active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap().unwrap().id, bundle1.id);

        // second candidate bundle -> promote -> rollback
        let candidate2 = service.create_candidate(Some("p1"), snapshot.id.as_str(), None).unwrap();
        service.write_candidate_file(candidate2.id.as_str(), "src/candidate.txt", b"v2\n").unwrap();
        service.materialize_candidate(candidate2.id.as_str()).unwrap();
        service
            .build_candidate(
                candidate2.id.as_str(),
                BuildSpec {
                    program: "sh".into(),
                    args: vec!["-c".into(), "mkdir -p target/debug && printf '#!/bin/sh\\necho v2\\n' > target/debug/forge".into()],
                    binary_rel: Some("target/debug/forge".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let bundle2 = service
            .create_runtime_bundle(candidate2.id.as_str(), "forge", "candidate-2", "0.1.2")
            .unwrap();
        assert_eq!(bundle2.revision, 2);
        service
            .promote_bundle(bundle2.id.as_str(), Some("tester"), GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap();
        assert_eq!(service.active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap().unwrap().revision, 2);
        assert_eq!(service.get_bundle(bundle1.id.as_str()).unwrap().status, "retired");
        let (rollback, pointer2) = service
            .rollback_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
            .unwrap();
        assert_eq!(rollback.decision, "rolled_back");
        assert_eq!(pointer2.active_revision, 1);
        assert_eq!(service.active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID).unwrap().unwrap().id, bundle1.id);
        let _ = std::fs::remove_dir_all(dir);
    }
}
