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

fn safe_rel(rel: &str) -> Result<&str, ForgeError> {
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

    pub async fn build_candidate(
        &self,
        id: &str,
        spec: BuildSpec,
    ) -> Result<LabCandidate, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        if candidate.status != "materialized"
            && candidate.status != "built"
            && candidate.status != "failed"
        {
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
        // Keep the build's writable surface to the candidate slot (plus a
        // slot-local TMPDIR). Toolchain/cargo homes are read-only inputs.
        let tmp_dir = slot.join(".forge-tmp");
        std::fs::create_dir_all(&tmp_dir)?;
        let (program, args) = if spec.sandbox {
            let mut sandbox = forge_environment::SandboxSpec::new(vec![slot.clone()])
                .allow_network(spec.allow_network);
            for env_key in ["CARGO_HOME", "RUSTUP_HOME"] {
                if let Some(path) = std::env::var_os(env_key) {
                    sandbox.readable_roots.push(PathBuf::from(path));
                }
            }
            forge_environment::wrap_command(&spec.program, &spec.args, &sandbox)
                .map_err(|e| ForgeError::InvalidInput(e.to_string()))?
        } else {
            (spec.program.clone(), spec.args.clone())
        };
        let mut process = ProcessSpec::new(program, args, slot.clone(), spec.timeout_secs.max(1));
        process.env = spec.env.clone();
        process
            .env
            .entry("TMPDIR".to_string())
            .or_insert_with(|| tmp_dir.to_string_lossy().into_owned());
        // Cargo builds inside Seatbelt need a *writable* CARGO_HOME for `.package-cache`
        // locks while keeping the user's registry/git caches read-only (via symlinks),
        // and a slot-local CARGO_TARGET_DIR so the built binary stays inside the slot.
        // Disable external rustc wrappers (sccache remote sockets) for deterministic offline builds.
        if Path::new(&spec.program)
            .file_name()
            .map(|n| n == "cargo")
            .unwrap_or(false)
        {
            let user_cargo_home = std::env::var_os("CARGO_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")));
            let isolated_home = slot.join(".forge-cargo-home");
            std::fs::create_dir_all(&isolated_home)?;
            if let Some(user_home) = &user_cargo_home {
                for sub in ["registry", "git", "bin"] {
                    let src = user_home.join(sub);
                    let dst = isolated_home.join(sub);
                    if src.exists() && !dst.exists() {
                        #[cfg(unix)]
                        let _ = std::os::unix::fs::symlink(&src, &dst);
                    }
                }
                let cfg = user_home.join("config.toml");
                if cfg.is_file() {
                    let text = std::fs::read_to_string(&cfg).unwrap_or_default();
                    // Drop `target-dir`/`rustc-wrapper` lines so slot-local env always wins.
                    let filtered: String = text
                        .lines()
                        .filter(|l| {
                            let t = l.trim();
                            !t.starts_with("target-dir")
                                && !t.starts_with("rustc-wrapper")
                                && !t.starts_with("[env]")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let _ = std::fs::write(isolated_home.join("config.toml"), filtered);
                }
                let toolchain_bin = if let Ok(sysroot) =
                    std::process::Command::new(user_home.join("bin/rustc"))
                        .arg("--print")
                        .arg("sysroot")
                        .output()
                {
                    PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim().to_string())
                        .join("bin")
                } else {
                    PathBuf::new()
                };
                let mut path_entries: Vec<PathBuf> = Vec::new();
                if toolchain_bin.is_dir() {
                    path_entries.push(toolchain_bin);
                }
                path_entries.push(user_home.join("bin"));
                for p in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
                    path_entries.push(PathBuf::from(p));
                }
                let path_str = std::env::join_paths(path_entries)
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| "/usr/bin:/bin".into());
                process.env.insert("PATH".into(), path_str);
            }
            process.env.insert(
                "CARGO_HOME".into(),
                isolated_home.to_string_lossy().into_owned(),
            );
            process.env.insert(
                "CARGO_TARGET_DIR".into(),
                slot.join("target").to_string_lossy().into_owned(),
            );
            process
                .env
                .insert("CARGO_NET_OFFLINE".into(), "true".into());
            process.env.insert("RUSTC_WRAPPER".into(), String::new());
        }
        let supervisor = ProcessSupervisor::new(Some(self.data_dir.clone()));
        let started = std::time::Instant::now();
        let outcome = supervisor.run(process).await;
        let (mut success, exit_code, stdout, mut stderr, duration_ms, mut error_text) = match outcome {
            Ok(output) => (
                output.exit_code == Some(0),
                output.exit_code,
                output.stdout,
                output.stderr,
                output.duration_ms,
                None,
            ),
            Err(err) => (
                false,
                None,
                String::new(),
                String::new(),
                started.elapsed().as_millis() as u64,
                Some(err.to_string()),
            ),
        };
        let mut desktop_test = None;
        if success && spec.program == "cargo" && spec.args == BuildSpec::default().args {
            match desktop_test_artifact(&slot, &stdout) {
                Ok(artifact) => desktop_test = Some(artifact),
                Err(err) => {
                    success = false;
                    stderr.push_str(&err.to_string());
                    error_text = Some(err.to_string());
                }
            }
        }
        let full_log = format!(
            "$ {} {}\n--- stdout ---\n{}\n--- stderr ---\n{}\n{}",
            spec.program,
            spec.args.join(" "),
            stdout,
            stderr,
            error_text.clone().unwrap_or_default()
        );
        let log_blob = self.objects().put_blob_bytes(full_log.as_bytes())?;
        candidate.build_log_blob = Some(log_blob.to_hex());
        candidate.updated_at = now_millis();
        candidate.status = if success {
            "built".into()
        } else {
            "failed".into()
        };
        candidate.manifest["binary_rel"] = Value::Null;
        candidate.manifest["desktop_ui_build"] = Value::Null;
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
            "desktop_test": desktop_test,
            "sandboxed": spec.sandbox,
            "network_allowed": spec.allow_network && spec.sandbox,
            "built_at": now_millis(),
        });
        self.storage.update_lab_candidate(&candidate)?;
        Ok(candidate)
    }

    /// Build the candidate's desktop UI (TSX bundle) inside the macOS Seatbelt
    /// sandbox with `nsh build`, writing artifacts to `<slot>/.forge-desktop-ui-out`.
    /// Records the result in the candidate manifest (`desktop_ui_build`).
    pub async fn build_candidate_desktop_ui(&self, id: &str) -> Result<LabCandidate, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        if !matches!(
            candidate.status.as_str(),
            "built" | "materialized" | "failed"
        ) {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be materialized/built before desktop UI build (status={})",
                candidate.id, candidate.status
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        let app_dir = slot.join("apps/desktop/ui");
        if !app_dir.is_dir() {
            return Err(ForgeError::InvalidInput(format!(
                "candidate slot 缺少桌面 UI 目录：{}",
                app_dir.display()
            )));
        }
        let out_dir = slot.join(".forge-desktop-ui-out");
        let _ = std::fs::remove_dir_all(&out_dir);
        std::fs::create_dir_all(&out_dir)?;
        let nsh_bin = find_nsh_binary().ok_or_else(|| {
            ForgeError::InvalidInput("未找到 nsh 可执行文件（构建桌面 UI 需要 nsh）".into())
        })?;
        let tmp_dir = slot.join(".forge-tmp");
        std::fs::create_dir_all(&tmp_dir)?;
        let mut sandbox = forge_environment::SandboxSpec::new(vec![slot.clone()]);
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            for rel in [".nsh", "Library/Caches/nsh"] {
                let p = home.join(rel);
                if p.exists() {
                    sandbox.readable_roots.push(p);
                }
            }
        }
        for env_key in ["CARGO_HOME", "RUSTUP_HOME"] {
            if let Some(path) = std::env::var_os(env_key) {
                sandbox.readable_roots.push(PathBuf::from(path));
            }
        }
        let nsh_program = nsh_bin.to_string_lossy().into_owned();
        let args = vec![
            "build".to_string(),
            "-o".to_string(),
            out_dir.to_string_lossy().into_owned(),
            app_dir.to_string_lossy().into_owned(),
        ];
        let (program, wrapped_args) =
            forge_environment::wrap_command(&nsh_program, &args, &sandbox)
                .map_err(|e| ForgeError::InvalidInput(e.to_string()))?;
        let mut process = ProcessSpec::new(program, wrapped_args, slot.clone(), 300);
        process.env = nsh_build_env(&slot, &nsh_bin);
        process
            .env
            .entry("TMPDIR".to_string())
            .or_insert_with(|| tmp_dir.to_string_lossy().into_owned());
        let supervisor = ProcessSupervisor::new(Some(self.data_dir.clone()));
        let started = std::time::Instant::now();
        let outcome = supervisor.run(process).await;
        let (exit_code, stdout, stderr, duration_ms, error_text) = match outcome {
            Ok(output) => (
                output.exit_code,
                output.stdout,
                output.stderr,
                output.duration_ms,
                None,
            ),
            Err(err) => (
                None,
                String::new(),
                String::new(),
                started.elapsed().as_millis() as u64,
                Some(err.to_string()),
            ),
        };
        let mut artifacts = Vec::new();
        for name in ["bundle.nshc", "bundle.js", "app.json"] {
            let path = out_dir.join(name);
            if path.is_file() {
                let bytes = std::fs::read(&path)?;
                artifacts.push(json!({
                    "name": name,
                    "path": path.to_string_lossy(),
                    "bytes": bytes.len(),
                    "blake3": blake3::hash(&bytes).to_hex().to_string(),
                }));
            }
        }
        let assets_dir = out_dir.join("assets");
        let assets_count = if assets_dir.is_dir() {
            count_files(&assets_dir)
        } else {
            0
        };
        let success = exit_code == Some(0) && out_dir.join("bundle.nshc").is_file();
        let summary = json!({
            "success": success,
            "exit_code": exit_code,
            "duration_ms": duration_ms,
            "error": error_text,
            "stdout_tail": tail(&stdout, 4000),
            "stderr_tail": tail(&stderr, 4000),
            "out_dir": out_dir.to_string_lossy(),
            "artifacts": artifacts,
            "assets_count": assets_count,
            "sandboxed": true,
            "built_at": now_millis(),
        });
        if candidate.manifest["build"]["desktop_test"].is_null() {
            candidate.manifest["build"] = summary.clone();
        }
        candidate.manifest["binary_rel"] = Value::Null;
        candidate.status = if success { "built" } else { "failed" }.into();
        candidate.manifest["desktop_ui_build"] = summary;
        candidate.updated_at = now_millis();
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
        if !matches!(candidate.status.as_str(), "built" | "promoted") {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be built before creating a runtime bundle (status={})",
                candidate.id, candidate.status
            )));
        }
        if candidate.manifest["build"]["sandboxed"].as_bool() != Some(true) {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be built inside the macOS sandbox before creating a runtime bundle",
                candidate.id
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        let binary = if let Some(rel) = candidate.manifest["binary_rel"].as_str() {
            let meta = artifact_metadata(&slot, rel)?.ok_or_else(|| {
                ForgeError::InvalidInput(format!("candidate binary not found in slot: {rel}"))
            })?;
            if !candidate.manifest["build"]["artifacts"]
                .as_array()
                .is_some_and(|artifacts| artifacts.contains(&meta))
            {
                return Err(ForgeError::InvalidInput(format!(
                    "candidate binary {rel} changed after build; rebuild before creating a runtime bundle"
                )));
            }
            json!({
                "rel": rel,
                "path": slot.join(rel),
                "exists": true,
                "bytes": meta["bytes"],
                "blake3": meta["blake3"],
            })
        } else {
            let build = &candidate.manifest["desktop_ui_build"];
            if build["success"] != true || build["sandboxed"] != true {
                return Err(ForgeError::InvalidInput("请先在沙箱中构建桌面应用".into()));
            }
            Value::Null
        };
        let bundle_id = RuntimeBundleId::new();
        // Desktop UI payload: built artifacts (`nsh build`) plus the desktop-UI
        // source files modified by the patch, copied into the bundle's own dir
        // so promotion can hot-update the live desktop app without touching the
        // candidate slot.
        let mut desktop_ui = Value::Null;
        if let Some(ui_build) = candidate
            .manifest
            .get("desktop_ui_build")
            .filter(|b| b.get("success").and_then(Value::as_bool) == Some(true))
        {
            let bundle_ui_dir =
                crate::evolution::desktop_ui_bundle_dir(&self.data_dir, bundle_id.as_str());
            let files_dir = bundle_ui_dir.join("files");
            let out_bundle_dir = bundle_ui_dir.join("out");
            let mut ui_files: Vec<Value> = Vec::new();
            let modified: Vec<String> = candidate
                .manifest
                .get("modified_paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            for rel in modified {
                if !rel.starts_with(crate::evolution::DESKTOP_UI_APP_REL) {
                    continue;
                }
                let clean = crate::evolution::validate_patch_path(&rel)
                    .map_err(|e| ForgeError::InvalidInput(e.to_string()))?;
                let src = slot.join(&clean);
                if !src.is_file() {
                    continue;
                }
                let dst = files_dir.join(&clean);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&src, &dst)?;
                let bytes = std::fs::read(&dst)?;
                ui_files.push(json!({
                    "path": clean,
                    "blake3": blake3::hash(&bytes).to_hex().to_string(),
                    "bytes": bytes.len(),
                    "bundle_path": dst.to_string_lossy(),
                }));
            }
            let out_dir = slot.join(".forge-desktop-ui-out");
            let mut out_artifacts: Vec<Value> = Vec::new();
            let artifacts = ui_build["artifacts"].as_array().ok_or_else(|| {
                ForgeError::InvalidInput("缺少桌面构建产物清单".into())
            })?;
            for name in ["bundle.nshc", "bundle.js", "app.json"] {
                let expected = artifacts.iter().find(|item| item["name"] == name);
                if expected.is_none() && name != "bundle.nshc" {
                    continue;
                }
                let bytes = std::fs::read(out_dir.join(name))?;
                let hash = blake3::hash(&bytes).to_hex().to_string();
                if expected.and_then(|a| a["blake3"].as_str()) != Some(hash.as_str()) {
                    return Err(ForgeError::InvalidInput(format!(
                        "桌面构建产物 {name} 已变更，请重新构建"
                    )));
                }
                let dst = out_bundle_dir.join(name);
                std::fs::create_dir_all(&out_bundle_dir)?;
                std::fs::write(&dst, &bytes)?;
                out_artifacts.push(json!({
                    "name": name,
                    "path": dst.to_string_lossy(),
                    "bytes": bytes.len(),
                    "blake3": hash,
                }));
            }
            desktop_ui = json!({
                "app_dir_rel": crate::evolution::DESKTOP_UI_APP_REL,
                "built": true,
                "hot_update": true,
                "out_artifacts": out_artifacts,
                "files": ui_files,
                "assets_count": ui_build.get("assets_count"),
                "build": ui_build,
                "bundle_dir": bundle_ui_dir.to_string_lossy(),
            });
        }
        let mut pi_runtime = slot.join("runtime/pi/dist/main.js");
        let mut pi_runtime_source = "candidate-slot";
        if !pi_runtime.is_file() {
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Some(raw) = std::env::var_os("FORGE_PI_RUNTIME_DIST") {
                candidates.push(PathBuf::from(raw));
            }
            if let Ok(exe) = std::env::current_exe() {
                let mut dir = exe.parent().map(PathBuf::from);
                for _ in 0..4 {
                    let Some(current) = dir else { break };
                    candidates.push(current.join("runtime/pi/dist/main.js"));
                    dir = current.parent().map(PathBuf::from);
                }
            }
            candidates
                .push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/pi/dist/main.js"));
            if let Some(host_dist) = candidates.into_iter().find(|path| path.is_file()) {
                let dist_dir = host_dist.parent().unwrap_or(Path::new("."));
                let target_dir = slot.join("runtime/pi/dist");
                copy_dir_files(dist_dir, &target_dir)?;
                pi_runtime = target_dir.join("main.js");
                pi_runtime_source = "host-fallback";
            }
        }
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
            "binary": binary,
            "pi_runtime_dist": {
                "path": pi_runtime.to_string_lossy(),
                "exists": pi_runtime.is_file(),
                "source": pi_runtime_source,
                "node_modules": pi_runtime
                    .parent()
                    .and_then(Path::parent)
                    .map(|root| root.join("node_modules").is_dir())
                    .unwrap_or(false),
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
            "desktop_ui": desktop_ui,
            "created_at": now,
        });
        let manifest_hash = blake3::hash(serde_json::to_string(&manifest)?.as_bytes())
            .to_hex()
            .to_string();
        let revision = self.storage.max_runtime_bundle_revision(target_id)? + 1;
        let bundle = RuntimeBundle {
            id: bundle_id,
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

    pub fn list_bundles(
        &self,
        target_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RuntimeBundle>, ForgeError> {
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
        )?
        else {
            return Ok(None);
        };
        Ok(self
            .storage
            .get_runtime_bundle_by_revision(target_id, pointer.active_revision)?)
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
            .ok_or_else(|| {
                ForgeError::InvalidInput(
                    "runtime bundle promotion requires an approver".into(),
                )
            })?;
        let mut bundle = self.get_bundle(bundle_id)?;
        if bundle.status == "active" {
            return Err(ForgeError::InvalidInput(
                "runtime bundle is already active".into(),
            ));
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
                    self.storage.update_runtime_bundle_status(
                        previous_bundle.id.as_str(),
                        "retired",
                        now_millis(),
                    )?;
                }
            }
        }
        // Desktop UI hot update: write the bundle's desktop-UI files into the
        // live app dir (backed up for rollback); the running `nsh run` dev
        // server watches the dir and hot-reloads the UI.
        let desktop_ui_hot_update = crate::evolution::apply_bundle_desktop_ui_in(
            &self.data_dir,
            bundle.id.as_str(),
            bundle.revision,
            &bundle.manifest,
            self.desktop_ui_repo_root.as_deref(),
        )?;
        let now = now_millis();
        self.storage
            .update_runtime_bundle_status(bundle.id.as_str(), "active", now)?;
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
        let mut evidence = json!({"bundle_id": bundle.id.as_str(), "revision": bundle.revision});
        if let Some(ui) = &desktop_ui_hot_update {
            evidence["desktop_ui_hot_update"] = ui.clone();
        }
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
            override_reason: None,
            evidence_json: evidence,
        };
        self.storage.insert_promotion(&promotion)?;
        Ok((promotion, pointer))
    }

    /// Switch the active pointer back to the previous bundle revision, or to the
    /// original (baseline) Forge when this is the first promoted bundle.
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
            .ok_or_else(|| {
                ForgeError::InvalidInput("no active runtime bundle for target".into())
            })?;
        let now = now_millis();
        let previous_revision = pointer.previous_revision.unwrap_or(0);
        let previous_bundle = if previous_revision > 0 {
            Some(
                self.storage
                    .get_runtime_bundle_by_revision(target_id, previous_revision)?
                    .ok_or_else(|| {
                        ForgeError::InvalidInput(format!(
                            "previous runtime bundle revision {previous_revision} not found"
                        ))
                    })?,
            )
        } else {
            None
        };
        let current_bundle = self
            .storage
            .get_runtime_bundle_by_revision(target_id, pointer.active_revision)?;
        let desktop_ui_rollback = match &current_bundle {
            Some(current) => crate::evolution::rollback_bundle_desktop_ui(
                &self.data_dir,
                Some(current.id.as_str()),
            )?,
            None => None,
        };
        if let Some(current) = &current_bundle {
            self.storage
                .update_runtime_bundle_status(current.id.as_str(), "retired", now)?;
        }
        if let Some(previous_bundle) = &previous_bundle {
            self.storage.update_runtime_bundle_status(
                previous_bundle.id.as_str(),
                "active",
                now,
            )?;
        }
        self.storage.mark_latest_promotion_rolled_back(
            RUNTIME_BUNDLE_TARGET_KIND,
            target_id,
            now,
        )?;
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
        let mut evidence = json!({"previous_bundle_revision": previous_revision});
        if let Some(ui) = &desktop_ui_rollback {
            evidence["desktop_ui_rollback"] = ui.clone();
        }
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
            override_reason: None,
            evidence_json: evidence,
        };
        self.storage.insert_promotion(&record)?;
        Ok((record, new_pointer))
    }
}

fn find_nsh_binary() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("FORGE_NSH_BIN") {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [".nsh/bin/nsh", ".local/bin/nsh"] {
            let p = home.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join("nsh");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Environment for sandboxed `nsh build`: toolchain PATH, isolated writable
/// CARGO_HOME (registry/git caches symlinked read-only), offline cargo.
fn nsh_build_env(slot: &Path, nsh_bin: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let user_cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")));
    let isolated_home = slot.join(".forge-cargo-home");
    let _ = std::fs::create_dir_all(&isolated_home);
    let mut path_entries: Vec<PathBuf> = Vec::new();
    if let Some(dir) = nsh_bin.parent() {
        path_entries.push(dir.to_path_buf());
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        path_entries.push(home.join(".local/bin"));
    }
    if let Some(user_home) = &user_cargo_home {
        for sub in ["registry", "git", "bin"] {
            let src = user_home.join(sub);
            let dst = isolated_home.join(sub);
            if src.exists() && !dst.exists() {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(&src, &dst);
            }
        }
        let cfg = user_home.join("config.toml");
        if cfg.is_file() {
            let text = std::fs::read_to_string(&cfg).unwrap_or_default();
            let filtered: String = text
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.starts_with("target-dir")
                        && !t.starts_with("rustc-wrapper")
                        && !t.starts_with("[env]")
                })
                .collect::<Vec<_>>()
                .join("\n");
            let _ = std::fs::write(isolated_home.join("config.toml"), filtered);
        }
        let toolchain_bin = if let Ok(sysroot) =
            std::process::Command::new(user_home.join("bin/rustc"))
                .arg("--print")
                .arg("sysroot")
                .output()
        {
            PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim().to_string()).join("bin")
        } else {
            PathBuf::new()
        };
        if toolchain_bin.is_dir() {
            path_entries.push(toolchain_bin);
        }
        path_entries.push(user_home.join("bin"));
    }
    for p in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        path_entries.push(PathBuf::from(p));
    }
    if let Ok(path_str) = std::env::join_paths(path_entries) {
        env.insert("PATH".into(), path_str.to_string_lossy().into_owned());
    }
    env.insert(
        "CARGO_HOME".into(),
        isolated_home.to_string_lossy().into_owned(),
    );
    env.insert("CARGO_NET_OFFLINE".into(), "true".into());
    env.insert("RUSTC_WRAPPER".into(), String::new());
    env
}

fn count_files(dir: &Path) -> usize {
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += count_files(&path);
            } else if path.is_file() {
                count += 1;
            }
        }
    }
    count
}

fn copy_dir_files(src: &Path, dst: &Path) -> Result<(), ForgeError> {
    if !src.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_files(&path, &target)?;
        } else if path.is_file() {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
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
#[path = "lab_tests.rs"]
mod tests;
