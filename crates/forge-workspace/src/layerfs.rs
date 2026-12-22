//! LayerFS workspace backend (external `layerfs` CLI, v2.0.0 host mode).
//!
//! Team tasks run in their own LayerFS Branch mounted as a host Workspace
//! (loopback NFSv3 on macOS, FUSE on Linux). Task changes are committed to the
//! task Branch, merged into a per-run integration Branch, published to `main`
//! at the end, and copied back to the real workspace (`.git` stays in LayerFS).
//!
//! The binary is resolved from `FORGE_LAYERFS_BIN` or `PATH`; state lives under
//! `<data_dir>/layerfs` (`LAYERFS_ROOT`) and is isolated per Forge data dir.

use crate::backends::{
    capture_manifest, compute_diff, make_snapshot, manifest_fingerprint, BaseSnapshot, BaseSnapshotOptions,
    BackendCapabilities, WorkspaceBackend, WorkspaceDiff, WorkspaceHandle, WorkspaceSnapshot,
};
use async_trait::async_trait;
use forge_artifacts::{CaptureOptions, ObjectStore};
use forge_domain::{now_millis, ForgeError, ProjectId, SnapshotChange, SnapshotChangeKind};
use forge_store::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const STORE_NAME: &str = "forge";

#[derive(Debug, Clone)]
pub struct LayerFsConfig {
    pub bin: PathBuf,
    pub root: PathBuf,
    pub caller: String,
    pub store: String,
}

impl LayerFsConfig {
    pub fn for_data_dir(data_dir: &Path) -> Result<Self, ForgeError> {
        let bin = match std::env::var_os("FORGE_LAYERFS_BIN") {
            Some(v) if !v.is_empty() => PathBuf::from(v),
            _ => find_on_path("layerfs").ok_or_else(|| {
                ForgeError::Command(
                    "layerfs binary not found: build LayerFS v2.0.0, add it to PATH or set FORGE_LAYERFS_BIN"
                        .into(),
                )
            })?,
        };
        if !bin.is_file() {
            return Err(ForgeError::Command(format!("layerfs binary not found at {}", bin.display())));
        }
        let root = std::env::var_os("FORGE_LAYERFS_ROOT")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("layerfs"));
        let caller = std::env::var("FORGE_LAYERFS_CALLER")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("forge_{}", std::process::id()));
        Ok(Self { bin, root, caller, store: STORE_NAME.to_string() })
    }

    pub fn with_bin(data_dir: &Path, bin: impl Into<PathBuf>) -> Self {
        Self {
            bin: bin.into(),
            root: data_dir.join("layerfs"),
            caller: format!("forge_{}", std::process::id()),
            store: STORE_NAME.to_string(),
        }
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(name)).find(|p| p.is_file())
}

#[derive(Debug, Clone)]
pub struct LayerFsRefusal {
    pub code: String,
    pub message: String,
    pub conflicts: Vec<String>,
    pub raw: String,
}

impl LayerFsRefusal {
    pub fn to_error(&self, op: &str) -> ForgeError {
        let mut msg = format!("layerfs {op} failed: {} ({})", self.code, self.message);
        if !self.conflicts.is_empty() {
            msg.push_str(&format!("; conflicts: {}", self.conflicts.join(", ")));
        }
        ForgeError::Command(msg)
    }

    pub fn is_not_found(&self) -> bool {
        self.code == "NotFound"
    }

    pub fn is_conflict(&self) -> bool {
        self.code == "Conflict"
    }
}

fn parse_refusal(stderr: &str, stdout: &str) -> LayerFsRefusal {
    let raw = if !stderr.trim().is_empty() { stderr.trim() } else { stdout.trim() };
    let json_text = raw
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .unwrap_or(raw);
    let parsed: Option<Value> = serde_json::from_str(json_text.trim()).ok();
    let code = parsed
        .as_ref()
        .and_then(|v| v.get("error"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();
    let message = parsed
        .as_ref()
        .and_then(|v| v.get("message"))
        .and_then(|v| v.as_str())
        .unwrap_or(raw)
        .to_string();
    let conflicts = parsed
        .as_ref()
        .and_then(|v| v.get("conflicts"))
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    LayerFsRefusal { code, message, conflicts, raw: raw.to_string() }
}

#[derive(Debug, Clone)]
struct LayerFsClient {
    cfg: LayerFsConfig,
}

impl LayerFsClient {
    fn new(cfg: LayerFsConfig) -> Self {
        Self { cfg }
    }

    async fn run(&self, args: &[&str]) -> Result<Value, LayerFsRefusal> {
        self.run_with_stdin(args, None).await
    }

    async fn run_with_stdin(&self, args: &[&str], stdin: Option<&[u8]>) -> Result<Value, LayerFsRefusal> {
        let mut cmd = Command::new(&self.cfg.bin);
        cmd.args(args)
            .env("LAYERFS_ROOT", &self.cfg.root)
            .env("LAYERFS_CALLER", &self.cfg.caller)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if stdin.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| LayerFsRefusal {
                code: "SpawnError".into(),
                message: format!("cannot run {}: {e}", self.cfg.bin.display()),
                conflicts: vec![],
                raw: e.to_string(),
            })?;
        if let Some(bytes) = stdin {
            if let Some(mut handle) = child.stdin.take() {
                let _ = handle.write_all(bytes).await;
            }
        }
        let output = child.wait_with_output().await.map_err(|e| LayerFsRefusal {
            code: "SpawnError".into(),
            message: format!("layerfs failed: {e}"),
            conflicts: vec![],
            raw: e.to_string(),
        })?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if output.status.success() {
            let trimmed = stdout.trim();
            if trimmed.is_empty() {
                return Ok(json!({}));
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(value) => Ok(value),
                Err(e) => {
                    let message = format!("layerfs returned non-JSON output: {e}: {trimmed}");
                    Err(LayerFsRefusal { code: "InvalidOutput".into(), message, conflicts: vec![], raw: stdout })
                }
            }
        } else {
            Err(parse_refusal(&stderr, &stdout))
        }
    }

    async fn home_init(&self) -> Result<(), ForgeError> {
        self.run(&["home", "init", "--json"]).await.map(|_| ()).map_err(|e| e.to_error("home init"))
    }

    async fn ensure_store(&self) -> Result<(), ForgeError> {
        match self.run(&["store", "get", &self.cfg.store, "--json"]).await {
            Ok(_) => Ok(()),
            Err(err) if err.is_not_found() => {
                self.run(&["store", "create", &self.cfg.store, "--json"])
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_error("store create"))
            }
            Err(err) => Err(err.to_error("store get")),
        }
    }
}

pub fn sanitize_name(raw: &str, max_len: usize) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '.');
    let mut name: String = trimmed.chars().take(max_len.max(1)).collect();
    while name.ends_with('-') || name.ends_with('.') {
        name.pop();
    }
    if name.is_empty() {
        "workspace".into()
    } else {
        name
    }
}

/// Deterministic LayerFS project name for a workspace root (1-63 chars, a-z0-9_.-).
pub fn project_name(root: &Path) -> String {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let base = sanitize_name(
        canonical.file_name().and_then(|n| n.to_str()).unwrap_or("workspace"),
        24,
    );
    let hash = blake3::hash(canonical.to_string_lossy().as_bytes()).to_hex().to_string();
    let mut name = format!("forge-{}-{}", base, &hash[..8]);
    if name.len() > 63 {
        name.truncate(63);
        while name.ends_with('-') || name.ends_with('.') {
            name.pop();
        }
    }
    name
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerFsDiffEntry {
    pub path: String,
    pub change: String,
}

pub fn filter_diff_items(items: &[Value]) -> Vec<LayerFsDiffEntry> {
    let mut out: Vec<LayerFsDiffEntry> = Vec::new();
    for item in items {
        let path = item.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let change = item.get("change").and_then(|v| v.as_str()).unwrap_or("");
        if path.is_empty() || change == "mtime" || path == "/.git" || path.starts_with("/.git/") {
            continue;
        }
        let rel = path.trim_start_matches('/').to_string();
        if rel.is_empty() {
            continue;
        }
        if !out.iter().any(|e| e.path == rel) {
            out.push(LayerFsDiffEntry { path: rel, change: change.to_string() });
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct SyncPlan {
    pub ops: Vec<Value>,
    pub binaries: Vec<(String, Vec<u8>)>,
    pub deletes: Vec<String>,
}

/// Builds LayerFS `file apply` write ops plus binary writes/deletes from a
/// workspace snapshot diff. `.git` paths are never synced.
pub fn sync_plan_for_changes(root: &Path, changes: &[SnapshotChange]) -> Result<SyncPlan, ForgeError> {
    let mut plan = SyncPlan::default();
    for change in changes {
        let rel = change.path.trim_start_matches('/');
        if rel.is_empty() || rel == ".git" || rel.starts_with(".git/") {
            continue;
        }
        let lfs_path = format!("/{rel}");
        match change.kind {
            SnapshotChangeKind::Deleted => plan.deletes.push(lfs_path),
            SnapshotChangeKind::Created | SnapshotChangeKind::Modified => {
                let full = root.join(rel);
                let Ok(bytes) = std::fs::read(&full) else { continue };
                match String::from_utf8(bytes) {
                    Ok(text) => plan.ops.push(json!({"op": "write", "path": lfs_path, "content": text})),
                    Err(err) => plan.binaries.push((lfs_path, err.into_bytes())),
                }
            }
        }
    }
    Ok(plan)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectSyncState {
    root: String,
    last_snapshot: String,
}

fn state_path(root: &Path, project_key: &str) -> PathBuf {
    root.join("forge-state").join(format!("{project_key}.json"))
}

fn load_state(root: &Path, project_key: &str) -> Option<ProjectSyncState> {
    std::fs::read_to_string(state_path(root, project_key))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn save_state(root: &Path, project_key: &str, state: &ProjectSyncState) -> Result<(), ForgeError> {
    let path = state_path(root, project_key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(state)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct LayerFsTaskWorkspace {
    pub task_id: String,
    pub branch: String,
    pub workspace: String,
    pub path: PathBuf,
    pub base_commit: String,
}

#[derive(Debug, Clone)]
pub struct LayerFsCommit {
    pub commit: Option<String>,
    pub unchanged: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LayerFsRunSummary {
    pub published_commit: Option<String>,
    pub changed_paths: Vec<String>,
    pub copied: usize,
}

pub struct LayerFsRun {
    cfg: LayerFsConfig,
    client: LayerFsClient,
    storage: Arc<Storage>,
    data_dir: PathBuf,
    project_id: String,
    project: String,
    project_key: String,
    workspace_root: PathBuf,
    run_id: String,
    integration_branch: String,
    base_commit: String,
    merge_lock: tokio::sync::Mutex<()>,
}

impl LayerFsRun {
    pub async fn start(
        cfg: LayerFsConfig,
        storage: Arc<Storage>,
        data_dir: &Path,
        project_id: &str,
        workspace_root: &Path,
        run_id: &str,
    ) -> Result<Self, ForgeError> {
        let client = LayerFsClient::new(cfg.clone());
        client.home_init().await?;
        client.ensure_store().await?;
        let root = workspace_root.canonicalize()?;
        let project_key = project_name(&root);
        let project = format!("{}/{}", cfg.store, project_key);
        let base_commit =
            ensure_project_synced(&client, &cfg, &storage, data_dir, project_id, &project, &project_key, &root)
                .await?;
        let run_prefix: String = run_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
        let integration_branch = format!("forge-run-{}", sanitize_name(&run_prefix, 16));
        if branch_head(&client, &project, &integration_branch).await?.is_empty() {
            client
                .run(&["branch", "fork", &project, &integration_branch, "main", "--json"])
                .await
                .map_err(|e| e.to_error("branch fork integration"))?;
        }
        Ok(Self {
            cfg,
            client,
            storage,
            data_dir: data_dir.to_path_buf(),
            project_id: project_id.to_string(),
            project,
            project_key,
            workspace_root: root,
            run_id: run_id.to_string(),
            integration_branch,
            base_commit,
            merge_lock: tokio::sync::Mutex::new(()),
        })
    }

    pub fn integration_branch(&self) -> &str {
        &self.integration_branch
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    pub async fn fork_task(&self, task_id: &str, local_id: &str) -> Result<LayerFsTaskWorkspace, ForgeError> {
        let suffix: String = uuid::Uuid::new_v4().to_string().chars().take(8).collect();
        let run_prefix: String = self.run_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
        let slug = sanitize_name(&format!("t-{}-{}", run_prefix, local_id), 38);
        let branch = format!("{}-{}", slug, suffix);
        let fork = self
            .client
            .run(&["branch", "fork", &self.project, &branch, &self.integration_branch, "--json"])
            .await
            .map_err(|e| e.to_error("branch fork task"))?;
        let base_commit = fork
            .get("commit")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.base_commit.clone());
        let ws_name = sanitize_name(&format!("w-{}-{}", local_id, suffix), 50);
        let mounted = match self
            .client
            .run(&[
                "workspace", "mount", &self.project, &branch, "--host", "--name", &ws_name, "--json",
            ])
            .await
        {
            Ok(v) => v,
            Err(err) => {
                let _ = self.client.run(&["branch", "remove", &self.project, &branch, "--json"]).await;
                return Err(err.to_error("workspace mount"));
            }
        };
        let workspace = mounted
            .get("workspace")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let path = PathBuf::from(mounted.get("path").and_then(|v| v.as_str()).unwrap_or(""));
        if workspace.is_empty() || path.as_os_str().is_empty() || !path.exists() {
            let _ = self.client.run(&["branch", "remove", &self.project, &branch, "--json"]).await;
            return Err(ForgeError::Command(format!(
                "layerfs workspace mount returned no usable path: {mounted}"
            )));
        }
        Ok(LayerFsTaskWorkspace {
            task_id: task_id.to_string(),
            branch,
            workspace,
            path,
            base_commit,
        })
    }

    pub async fn commit_task(&self, ws: &LayerFsTaskWorkspace, message: &str) -> Result<LayerFsCommit, ForgeError> {
        let res = self
            .client
            .run(&["workspace", "commit", &ws.workspace, "-m", message, "--json"])
            .await
            .map_err(|e| e.to_error("workspace commit"))?;
        Ok(LayerFsCommit {
            commit: res.get("commit").and_then(|v| v.as_str()).map(str::to_string),
            unchanged: res.get("unchanged").and_then(|v| v.as_bool()).unwrap_or(false),
        })
    }

    pub async fn task_diff_entries(&self, ws: &LayerFsTaskWorkspace) -> Result<Vec<LayerFsDiffEntry>, ForgeError> {
        commit_diff_entries(&self.client, &self.project, &ws.branch, &ws.base_commit).await
    }

    pub async fn task_changed_paths(&self, ws: &LayerFsTaskWorkspace) -> Result<Vec<String>, ForgeError> {
        Ok(self.task_diff_entries(ws).await?.into_iter().map(|e| e.path).collect())
    }

    pub async fn merge_task(&self, ws: &LayerFsTaskWorkspace, message: &str) -> Result<(), ForgeError> {
        let _ = self.client.run(&["workspace", "unmount", &ws.workspace, "--json"]).await;
        let _guard = self.merge_lock.lock().await;
        let integration_head = branch_head(&self.client, &self.project, &self.integration_branch).await?;
        let task_head = branch_head(&self.client, &self.project, &ws.branch).await?;
        if !task_head.is_empty() && task_head == integration_head {
            let _ = self.client.run(&["branch", "remove", &self.project, &ws.branch, "--json"]).await;
            return Ok(());
        }
        let result = self
            .client
            .run(&[
                "branch",
                "merge",
                &self.project,
                &self.integration_branch,
                &ws.branch,
                "-m",
                message,
                "--json",
            ])
            .await;
        let _ = self.client.run(&["branch", "remove", &self.project, &ws.branch, "--json"]).await;
        result.map(|_| ()).map_err(|e| e.to_error("branch merge task"))
    }

    pub async fn abort_task(&self, ws: &LayerFsTaskWorkspace) {
        let _ = self
            .client
            .run(&["workspace", "unmount", &ws.workspace, "--discard", "--json"])
            .await;
        let _ = self.client.run(&["branch", "remove", &self.project, &ws.branch, "--json"]).await;
    }

    /// Single-run worktree replacement: unmount, export the task branch to a folder
    /// and keep changes isolated from the real workspace.
    pub async fn export_kept(&self, ws: &LayerFsTaskWorkspace, destination: &Path) -> Result<PathBuf, ForgeError> {
        let _ = self.client.run(&["workspace", "unmount", &ws.workspace, "--json"]).await;
        if destination.exists() {
            let _ = std::fs::remove_dir_all(destination);
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        self.client
            .run(&[
                "project",
                "export",
                &self.project,
                destination.to_string_lossy().as_ref(),
                "--branch",
                &ws.branch,
                "--json",
            ])
            .await
            .map_err(|e| e.to_error("project export"))?;
        let _ = self.client.run(&["branch", "remove", &self.project, &ws.branch, "--json"]).await;
        let _ = self
            .client
            .run(&["branch", "remove", &self.project, &self.integration_branch, "--json"])
            .await;
        Ok(destination.to_path_buf())
    }

    pub async fn finish(&self) -> Result<LayerFsRunSummary, ForgeError> {
        let head = branch_head(&self.client, &self.project, &self.integration_branch).await?;
        if head.is_empty() || head == self.base_commit {
            let _ = self.client.run(&["branch", "remove", &self.project, &self.integration_branch, "--json"]).await;
            return Ok(LayerFsRunSummary::default());
        }
        let entries = commit_diff_entries(&self.client, &self.project, &self.integration_branch, &self.base_commit).await?;
        let changed_paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        let copied = self.copy_entries_back(&self.integration_branch, &entries).await?;
        let published = self
            .client
            .run(&["branch", "publish", &self.project, &self.integration_branch, "--json"])
            .await
            .map_err(|e| e.to_error("branch publish"))?;
        let published_commit = published.get("commit").and_then(|v| v.as_str()).map(str::to_string);
        let objects = ObjectStore::new(&self.data_dir, self.storage.clone());
        let snapshot = objects
            .capture_snapshot(&ProjectId::from(self.project_id.as_str()), &self.workspace_root, &CaptureOptions::default())
            .map_err(|e| ForgeError::Command(format!("layerfs finish snapshot failed: {e}")))?;
        save_state(
            &self.cfg.root,
            &self.project_key,
            &ProjectSyncState {
                root: self.workspace_root.to_string_lossy().into_owned(),
                last_snapshot: snapshot.id.to_string(),
            },
        )?;
        let _ = self.client.run(&["branch", "remove", &self.project, &self.integration_branch, "--json"]).await;
        Ok(LayerFsRunSummary { published_commit, changed_paths, copied })
    }

    async fn copy_entries_back(&self, branch: &str, entries: &[LayerFsDiffEntry]) -> Result<usize, ForgeError> {
        let tmp_dir = std::env::temp_dir().join(format!("forge-lfs-export-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir)?;
        let mut copied = 0usize;
        for entry in entries {
            let dest = self.workspace_root.join(&entry.path);
            if entry.change == "deleted" {
                if dest.is_file() || dest.is_symlink() {
                    std::fs::remove_file(&dest)?;
                    copied += 1;
                }
                continue;
            }
            let tmp_file = tmp_dir.join(uuid::Uuid::new_v4().to_string());
            let lfs_path = format!("/{}", entry.path);
            let export = self
                .client
                .run(&[
                    "project", "export", &self.project, tmp_file.to_string_lossy().as_ref(), "--branch", branch,
                    "--path", &lfs_path, "--json",
                ])
                .await;
            if let Err(err) = export {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(err.to_error("project export"));
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if let Ok(meta) = std::fs::symlink_metadata(&dest) {
                if meta.file_type().is_symlink() || meta.is_dir() {
                    let _ = if meta.is_dir() { std::fs::remove_dir_all(&dest) } else { std::fs::remove_file(&dest) };
                }
            }
            std::fs::copy(&tmp_file, &dest)?;
            let _ = std::fs::remove_file(&tmp_file);
            copied += 1;
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
        Ok(copied)
    }
}

async fn branch_head(client: &LayerFsClient, project: &str, branch: &str) -> Result<String, ForgeError> {
    match client.run(&["branch", "get", project, branch, "--json"]).await {
        Ok(v) => Ok(v.get("commit").and_then(|x| x.as_str()).unwrap_or("").to_string()),
        Err(err) if err.is_not_found() => Ok(String::new()),
        Err(err) => Err(err.to_error("branch get")),
    }
}

async fn commit_diff_entries(
    client: &LayerFsClient,
    project: &str,
    ref_name: &str,
    from: &str,
) -> Result<Vec<LayerFsDiffEntry>, ForgeError> {
    let mut entries: Vec<LayerFsDiffEntry> = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args: Vec<&str> = vec!["commit", "diff", project, ref_name, "--from", from, "--limit", "1000", "--json"];
        if let Some(c) = &cursor {
            args.push("--cursor");
            args.push(c);
        }
        let res = client.run(&args).await.map_err(|e| e.to_error("commit diff"))?;
        let items = res.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        for entry in filter_diff_items(&items) {
            if !entries.iter().any(|e| e.path == entry.path) {
                entries.push(entry);
            }
        }
        cursor = res
            .get("next_cursor")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    Ok(entries)
}

async fn ensure_project_synced(
    client: &LayerFsClient,
    cfg: &LayerFsConfig,
    storage: &Arc<Storage>,
    data_dir: &Path,
    project_id: &str,
    project: &str,
    project_key: &str,
    root: &Path,
) -> Result<String, ForgeError> {
    let state = load_state(&cfg.root, project_key);
    let root_text = root.to_string_lossy().into_owned();
    let existing = client.run(&["project", "get", project, "--json"]).await;
    let mut reinit = false;
    match &existing {
        Ok(_) => match &state {
            Some(entry) if entry.root == root_text => {
                let objects = ObjectStore::new(data_dir, storage.clone());
                if objects.get_snapshot(&entry.last_snapshot).is_err() {
                    reinit = true;
                }
            }
            _ => reinit = true,
        },
        Err(err) if err.is_not_found() => reinit = true,
        Err(err) => return Err(err.to_error("project get")),
    }
    let objects = ObjectStore::new(data_dir, storage.clone());
    let pid = ProjectId::from(project_id);
    if reinit {
        if existing.is_ok() {
            let _ = client.run(&["project", "delete", project, "--json"]).await;
        }
        client
            .run(&["project", "init", project, root_text.as_str(), "--json"])
            .await
            .map_err(|e| e.to_error("project init"))?;
        let snapshot = objects
            .capture_snapshot(&pid, root, &CaptureOptions::default())
            .map_err(|e| ForgeError::Command(format!("layerfs project snapshot failed: {e}")))?;
        save_state(
            &cfg.root,
            project_key,
            &ProjectSyncState { root: root_text.clone(), last_snapshot: snapshot.id.to_string() },
        )?;
    } else if let Some(entry) = state.clone() {
        let snapshot = objects
            .capture_snapshot(&pid, root, &CaptureOptions::default())
            .map_err(|e| ForgeError::Command(format!("layerfs sync snapshot failed: {e}")))?;
        if entry.last_snapshot != snapshot.id.to_string() {
            let diff = objects
                .diff_snapshots(&entry.last_snapshot, snapshot.id.as_str())
                .map_err(|e| ForgeError::Command(format!("layerfs sync diff failed: {e}")))?;
            if !diff.changes.is_empty() {
                apply_workspace_sync(client, project, root, &diff.changes).await?;
            }
            save_state(
                &cfg.root,
                project_key,
                &ProjectSyncState { root: root_text.clone(), last_snapshot: snapshot.id.to_string() },
            )?;
        }
    }
    // LayerFS host NFS workspaces with a live .git directory stall model requests
    // and leave unmount EBUSY on macOS; keep git history in the real workspace only.
    let _ = client.run(&["project", "hide-path", project, "/.git", "--json"]).await;
    let info = client.run(&["project", "get", project, "--json"]).await.map_err(|e| e.to_error("project get"))?;
    Ok(info.get("commit").and_then(|v| v.as_str()).unwrap_or("").to_string())
}

async fn apply_workspace_sync(
    client: &LayerFsClient,
    project: &str,
    root: &Path,
    changes: &[SnapshotChange],
) -> Result<(), ForgeError> {
    let plan = sync_plan_for_changes(root, changes)?;
    if plan.ops.is_empty() && plan.binaries.is_empty() && plan.deletes.is_empty() {
        return Ok(());
    }
    let suffix: String = uuid::Uuid::new_v4().to_string().chars().take(8).collect();
    let branch = format!("forge-sync-{}", suffix);
    client
        .run(&["branch", "fork", project, &branch, "main", "--json"])
        .await
        .map_err(|e| e.to_error("sync branch fork"))?;
    let mut ops = plan.ops;
    for path in plan.deletes {
        if client.run(&["file", "stat", project, &branch, &path, "--json"]).await.is_ok() {
            ops.push(json!({"op": "rm", "path": path}));
        }
    }
    let mut changed = false;
    if !ops.is_empty() {
        let tmp = std::env::temp_dir().join(format!("forge-lfs-sync-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, serde_json::to_vec(&ops)?)?;
        let res = client
            .run(&["file", "apply", project, &branch, "--from", tmp.to_string_lossy().as_ref(), "-m", "forge sync", "--json"])
            .await;
        let _ = std::fs::remove_file(&tmp);
        res.map_err(|e| e.to_error("file apply sync"))?;
        changed = true;
    }
    for (path, bytes) in plan.binaries {
        let tmp = std::env::temp_dir().join(format!("forge-lfs-bin-{}", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, &bytes)?;
        let res = client
            .run(&["file", "write", project, &branch, &path, "--from", tmp.to_string_lossy().as_ref(), "-m", "forge sync binary", "--json"])
            .await;
        let _ = std::fs::remove_file(&tmp);
        res.map_err(|e| e.to_error("file write sync"))?;
        changed = true;
    }
    if changed {
        client
            .run(&["branch", "publish", project, &branch, "--json"])
            .await
            .map_err(|e| e.to_error("sync branch publish"))?;
    }
    let _ = client.run(&["branch", "remove", project, &branch, "--json"]).await;
    Ok(())
}

/// `WorkspaceBackend` adapter over the external LayerFS CLI.
pub struct LayerFsBackend {
    cfg: Result<LayerFsConfig, String>,
    data_dir: PathBuf,
    storage: Option<Arc<Storage>>,
}

impl LayerFsBackend {
    pub fn from_env() -> Self {
        let data_dir = std::env::var_os("FORGE_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".forge")))
            .unwrap_or_else(|| PathBuf::from(".forge"));
        let cfg = LayerFsConfig::for_data_dir(&data_dir).map_err(|e| e.to_string());
        Self { cfg, data_dir, storage: None }
    }

    pub fn new(cfg: LayerFsConfig, data_dir: PathBuf, storage: Option<Arc<Storage>>) -> Self {
        Self { cfg: Ok(cfg), data_dir, storage }
    }

    fn cfg(&self) -> Result<&LayerFsConfig, ForgeError> {
        self.cfg.as_ref().map_err(|e| ForgeError::Command(e.clone()))
    }
}

#[async_trait]
impl WorkspaceBackend for LayerFsBackend {
    fn id(&self) -> &'static str {
        "layerfs"
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            id: self.id().into(),
            independent_file_view: true,
            independent_git: true,
            copy_on_write: true,
            requires_git: false,
        }
    }

    async fn probe(&self, _root: &Path) -> Result<BackendCapabilities, ForgeError> {
        let cfg = self.cfg()?;
        let client = LayerFsClient::new(cfg.clone());
        client.home_init().await?;
        Ok(self.capabilities())
    }

    async fn create_base(&self, root: &Path, options: &BaseSnapshotOptions) -> Result<BaseSnapshot, ForgeError> {
        let cfg = self.cfg()?;
        let client = LayerFsClient::new(cfg.clone());
        client.home_init().await?;
        client.ensure_store().await?;
        let root = root.canonicalize()?;
        let key = project_name(&root);
        let project = format!("{}/{}", cfg.store, key);
        let commit = match &self.storage {
            Some(storage) => {
                ensure_project_synced(
                    &client,
                    cfg,
                    storage,
                    &self.data_dir,
                    "layerfs-backend",
                    &project,
                    &key,
                    &root,
                )
                .await?
            }
            None => {
                if client.run(&["project", "get", &project, "--json"]).await.is_err() {
                    client
                        .run(&["project", "init", &project, root.to_string_lossy().as_ref(), "--json"])
                        .await
                        .map_err(|e| e.to_error("project init"))?;
                }
                let _ = client.run(&["project", "hide-path", &project, "/.git", "--json"]).await;
                let info =
                    client.run(&["project", "get", &project, "--json"]).await.map_err(|e| e.to_error("project get"))?;
                info.get("commit").and_then(|v| v.as_str()).unwrap_or("").to_string()
            }
        };
        let manifest = capture_manifest(&root, options.include_ignored).await?;
        let fingerprint = manifest_fingerprint(&manifest);
        let git_head = crate::WorkspaceManager::head(&root).await.ok().flatten();
        Ok(BaseSnapshot {
            id: commit,
            root,
            manifest,
            git_head,
            fingerprint,
            created_at: now_millis(),
        })
    }

    async fn fork(&self, base: &BaseSnapshot, dest: &Path) -> Result<WorkspaceHandle, ForgeError> {
        let cfg = self.cfg()?;
        let client = LayerFsClient::new(cfg.clone());
        client.home_init().await?;
        client.ensure_store().await?;
        let key = project_name(&base.root);
        let project = format!("{}/{}", cfg.store, key);
        let suffix: String = uuid::Uuid::new_v4().to_string().chars().take(8).collect();
        let branch = format!("forge-{}-{}", sanitize_name(&key, 30), suffix);
        let mut args: Vec<&str> = vec!["branch", "fork", &project, &branch];
        if base.id.len() >= 8 {
            args.push("--at");
            args.push(&base.id);
        } else {
            args.push("main");
        }
        args.push("--json");
        client.run(&args).await.map_err(|e| e.to_error("branch fork"))?;
        let ws_name = format!("ws-{}", suffix);
        let mounted = match client
            .run(&["workspace", "mount", &project, &branch, "--host", "--name", &ws_name, "--json"])
            .await
        {
            Ok(v) => v,
            Err(err) => {
                let _ = client.run(&["branch", "remove", &project, &branch, "--json"]).await;
                return Err(err.to_error("workspace mount"));
            }
        };
        let workspace = mounted.get("workspace").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let root = PathBuf::from(mounted.get("path").and_then(|v| v.as_str()).unwrap_or(""));
        if root.as_os_str().is_empty() || !root.exists() {
            let _ = client.run(&["workspace", "unmount", &workspace, "--discard", "--json"]).await;
            let _ = client.run(&["branch", "remove", &project, &branch, "--json"]).await;
            return Err(ForgeError::Command(format!("layerfs mount returned no path: {mounted}")));
        }
        let _ = dest;
        Ok(WorkspaceHandle {
            id: workspace,
            backend: self.id().into(),
            root,
            base_root: base.root.clone(),
            base_snapshot: base.clone(),
            created_at: now_millis(),
        })
    }

    async fn checkpoint(&self, handle: &WorkspaceHandle) -> Result<WorkspaceSnapshot, ForgeError> {
        let cfg = self.cfg()?;
        let client = LayerFsClient::new(cfg.clone());
        let _ = client
            .run(&["workspace", "commit", &handle.id, "-m", "checkpoint", "--json"])
            .await
            .map_err(|e| e.to_error("workspace commit"))?;
        make_snapshot(handle, false).await
    }

    async fn diff(&self, handle: &WorkspaceHandle) -> Result<WorkspaceDiff, ForgeError> {
        let current = capture_manifest(&handle.root, false).await?;
        Ok(compute_diff(&handle.base_snapshot.manifest, &current))
    }

    async fn release(&self, handle: WorkspaceHandle) -> Result<(), ForgeError> {
        let cfg = self.cfg()?;
        let client = LayerFsClient::new(cfg.clone());
        let _ = client.run(&["workspace", "unmount", &handle.id, "--discard", "--json"]).await;
        Ok(())
    }
}

#[cfg(test)]
#[path = "layerfs_tests.rs"]
mod tests;
