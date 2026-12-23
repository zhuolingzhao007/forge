//! Managed process execution and startup reconciliation.
//!
//! Every command launched through the supervisor gets its own process group and an
//! optional journal record (pid + process start identity) under
//! `<data_dir>/process-journal/`. Reconciliation only ever touches processes with a
//! matching journaled identity; it never scans or blanket-kills unrelated processes.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;

static JOURNAL_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub timeout_secs: u64,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

impl ProcessSpec {
    pub fn new(
        program: impl Into<String>,
        args: Vec<String>,
        cwd: PathBuf,
        timeout_secs: u64,
    ) -> Self {
        Self {
            program: program.into(),
            args,
            cwd,
            env: BTreeMap::new(),
            timeout_secs,
            run_id: None,
            task_id: None,
            session_id: None,
        }
    }
    pub fn with_run(
        mut self,
        run_id: Option<String>,
        task_id: Option<String>,
        session_id: Option<String>,
    ) -> Self {
        self.run_id = run_id;
        self.task_id = task_id;
        self.session_id = session_id;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProcessOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub wait_ms: u64,
    pub pid: Option<u32>,
}

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("failed to start {program}: {message}")]
    Spawn { program: String, message: String },
    #[error("command timed out after {seconds}s")]
    Timeout { pid: Option<u32>, seconds: u64 },
    #[error("process io error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessRecord {
    pub id: String,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub pid: u32,
    pub pgid: u32,
    pub start_token: String,
    pub started_at_ms: i64,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReconcileReport {
    pub checked: usize,
    pub terminated: usize,
    pub exited: usize,
    pub unknown: usize,
    pub entries: Vec<ReconcileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcileEntry {
    pub id: String,
    pub pid: u32,
    pub action: String,
    pub detail: String,
}

#[derive(Clone)]
pub struct ProcessSupervisor {
    journal_root: Option<Arc<PathBuf>>,
}

impl Default for ProcessSupervisor {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl ProcessSupervisor {
    /// A supervisor with no journal (still kills the whole process group on timeout).
    pub fn in_memory() -> Self {
        Self { journal_root: None }
    }

    /// Journal managed processes under `<data_dir>/process-journal/`.
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            journal_root: data_dir.map(|d| Arc::new(d.join("process-journal"))),
        }
    }

    pub fn with_journal_dir(dir: PathBuf) -> Self {
        Self {
            journal_root: Some(Arc::new(dir)),
        }
    }

    pub fn journal_root(&self) -> Option<&Path> {
        self.journal_root.as_deref().map(|p| p.as_path())
    }

    pub async fn run(&self, spec: ProcessSpec) -> Result<ProcessOutput, ProcessError> {
        let started = Instant::now();
        let mut command = tokio::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .kill_on_drop(true)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", std::env::var_os("HOME").unwrap_or_default())
            .env("CI", "1");
        for (k, v) in &spec.env {
            command.env(k, v);
        }
        #[cfg(unix)]
        command.process_group(0);
        let child = command.spawn().map_err(|err| ProcessError::Spawn {
            program: spec.program.clone(),
            message: err.to_string(),
        })?;
        let pid = child.id();
        let pgid = pid.unwrap_or(0);
        let start_token = match pid {
            Some(pid) => start_token_async(pid).await.unwrap_or_default(),
            None => String::new(),
        };

        let journal_path = if let (Some(root), Some(pid)) = (self.journal_root.as_ref(), pid) {
            Some(write_record(root, &spec, pid, pgid, &start_token))
        } else {
            None
        };

        let timeout = Duration::from_secs(spec.timeout_secs.max(1));
        let fut = child.wait_with_output();
        tokio::pin!(fut);
        match tokio::time::timeout(timeout, &mut fut).await {
            Ok(Ok(output)) => {
                let exit_code = output.status.code();
                let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                cleanup_journal(journal_path.as_deref());
                Ok(ProcessOutput {
                    exit_code,
                    stdout,
                    stderr,
                    duration_ms: started.elapsed().as_millis() as u64,
                    wait_ms: 0,
                    pid,
                })
            }
            Ok(Err(err)) => {
                cleanup_journal(journal_path.as_deref());
                Err(ProcessError::Io(err.to_string()))
            }
            Err(_) => {
                if let Some(pid) = pid {
                    kill_group(pid, "KILL").await;
                }
                // Reap the direct child so no zombie or orphan group survives.
                let reaped = tokio::time::timeout(Duration::from_secs(2), &mut fut)
                    .await
                    .is_ok();
                if reaped {
                    cleanup_journal(journal_path.as_deref());
                }
                Err(ProcessError::Timeout {
                    pid,
                    seconds: timeout.as_secs(),
                })
            }
        }
    }

    /// Fail-safe cleanup for managed processes left behind by a crashed/aborted run.
    /// Only journaled entries whose recorded pid + start identity still match are killed.
    pub fn reconcile(&self) -> ReconcileReport {
        let Some(root) = self.journal_root.as_deref() else {
            return ReconcileReport::default();
        };
        let mut report = ReconcileReport::default();
        let Ok(entries) = std::fs::read_dir(root) else {
            return report;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        paths.sort();
        let current_pid = std::process::id();
        for path in paths {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(record) = serde_json::from_str::<ProcessRecord>(&text) else {
                report.checked += 1;
                report.unknown += 1;
                report.entries.push(ReconcileEntry {
                    id: path.display().to_string(),
                    pid: 0,
                    action: "unknown".into(),
                    detail: "unreadable journal record".into(),
                });
                continue;
            };
            report.checked += 1;
            if record.pid == 0 || record.pid == current_pid {
                report.unknown += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "unknown".into(),
                    detail: "invalid or current pid".into(),
                });
                continue;
            }
            let observed = start_token_sync(record.pid);
            let Some(observed) = observed else {
                let _ = std::fs::remove_file(&path);
                report.exited += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "exited".into(),
                    detail: "process no longer exists".into(),
                });
                continue;
            };
            if record.start_token.is_empty() || observed != record.start_token {
                report.unknown += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "unknown".into(),
                    detail: "process identity mismatch; not touched".into(),
                });
                continue;
            }
            let pgid = if record.pgid == record.pid {
                record.pgid
            } else {
                record.pid
            };
            kill_group_sync(pgid, "TERM");
            for _ in 0..16 {
                if start_token_sync(record.pid).is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if start_token_sync(record.pid).is_some() {
                kill_group_sync(pgid, "KILL");
                for _ in 0..16 {
                    if start_token_sync(record.pid).is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let _ = std::fs::remove_file(&path);
            report.terminated += 1;
            report.entries.push(ReconcileEntry {
                id: record.id,
                pid: record.pid,
                action: "terminated".into(),
                detail: "journaled process tree stopped".into(),
            });
        }
        report
    }

    /// Cleanup only processes owned by `run_id` whose recorded cwd belongs to
    /// one of the run's known workspaces. Other runs' journals are untouched.
    pub fn reconcile_for_run(&self, run_id: &str, allowed_roots: &[PathBuf]) -> ReconcileReport {
        let Some(root) = self.journal_root.as_deref() else {
            return ReconcileReport::default();
        };
        let mut report = ReconcileReport::default();
        let Ok(entries) = std::fs::read_dir(root) else {
            return report;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        paths.sort();
        let current_pid = std::process::id();
        for path in paths {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(record) = serde_json::from_str::<ProcessRecord>(&text) else {
                continue;
            };
            if record.run_id.as_deref() != Some(run_id) {
                continue;
            }
            report.checked += 1;
            if !cwd_allowed(&record.cwd, allowed_roots) {
                report.unknown += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "unknown".into(),
                    detail: "cwd outside target run workspaces; not touched".into(),
                });
                continue;
            }
            if record.pid == 0 || record.pid == current_pid {
                report.unknown += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "unknown".into(),
                    detail: "invalid or current pid".into(),
                });
                continue;
            }
            let observed = start_token_sync(record.pid);
            let Some(observed) = observed else {
                let _ = std::fs::remove_file(&path);
                report.exited += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "exited".into(),
                    detail: "process no longer exists".into(),
                });
                continue;
            };
            if record.start_token.is_empty() || observed != record.start_token {
                report.unknown += 1;
                report.entries.push(ReconcileEntry {
                    id: record.id,
                    pid: record.pid,
                    action: "unknown".into(),
                    detail: "process identity mismatch; not touched".into(),
                });
                continue;
            }
            let pgid = if record.pgid == record.pid {
                record.pgid
            } else {
                record.pid
            };
            kill_group_sync(pgid, "TERM");
            for _ in 0..16 {
                if start_token_sync(record.pid).is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if start_token_sync(record.pid).is_some() {
                kill_group_sync(pgid, "KILL");
                for _ in 0..16 {
                    if start_token_sync(record.pid).is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let _ = std::fs::remove_file(&path);
            report.terminated += 1;
            report.entries.push(ReconcileEntry {
                id: record.id,
                pid: record.pid,
                action: "terminated".into(),
                detail: "journaled process tree stopped".into(),
            });
        }
        report
    }
}

fn cwd_allowed(cwd: &str, roots: &[PathBuf]) -> bool {
    if roots.is_empty() {
        return false;
    }
    let cwd_path = Path::new(cwd);
    let cwd_canon = cwd_path
        .canonicalize()
        .unwrap_or_else(|_| cwd_path.to_path_buf());
    roots.iter().any(|root| {
        let root_canon = root.canonicalize().unwrap_or_else(|_| root.clone());
        cwd_canon == root_canon || cwd_canon.starts_with(&root_canon)
    })
}

fn write_record(
    root: &Path,
    spec: &ProcessSpec,
    pid: u32,
    pgid: u32,
    start_token: &str,
) -> PathBuf {
    let _ = std::fs::create_dir_all(root);
    let seq = JOURNAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let id = format!("{}-{}-{}", std::process::id(), now, seq);
    let run = spec
        .run_id
        .as_deref()
        .map(sanitize)
        .unwrap_or_else(|| "run".into());
    let path = root.join(format!("{}-{}.json", run, id));
    let record = ProcessRecord {
        id,
        run_id: spec.run_id.clone(),
        task_id: spec.task_id.clone(),
        session_id: spec.session_id.clone(),
        program: spec.program.clone(),
        args: spec.args.clone(),
        cwd: spec.cwd.to_string_lossy().into_owned(),
        pid,
        pgid,
        start_token: start_token.to_string(),
        started_at_ms: forge_now_millis(),
        state: "running".into(),
    };
    if let Ok(json) = serde_json::to_string(&record) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    path
}

fn cleanup_journal(path: Option<&Path>) {
    if let Some(path) = path {
        let _ = std::fs::remove_file(path);
    }
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn forge_now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn read_start_token(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm may contain spaces/parens; fields after the last ')' are fixed from field 3.
    let tail = stat.rsplit_once(')')?.1.trim_start();
    let mut fields = tail.split_whitespace();
    // state is field 3; zombies no longer hold a live process group.
    if fields.next()? == "Z" {
        return None;
    }
    let field22 = fields.nth(18)?;
    Some(field22.to_string())
}

#[cfg(not(target_os = "linux"))]
fn parse_ps_identity(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let stat = tokens[tokens.len() - 1];
    if stat.starts_with('Z') {
        return None;
    }
    let value = tokens[..tokens.len() - 1].join(" ");
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

#[cfg(not(target_os = "linux"))]
fn read_start_token(pid: u32) -> Option<String> {
    let output = std::process::Command::new("ps")
        .args(["-o", "lstart=,stat=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ps_identity(&output.stdout)
}

#[cfg(target_os = "linux")]
async fn start_token_async(pid: u32) -> Option<String> {
    read_start_token(pid)
}

#[cfg(not(target_os = "linux"))]
async fn start_token_async(pid: u32) -> Option<String> {
    let output = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::process::Command::new("ps")
            .args(["-o", "lstart=,stat=", "-p", &pid.to_string()])
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ps_identity(&output.stdout)
}

fn start_token_sync(pid: u32) -> Option<String> {
    read_start_token(pid)
}

#[cfg(unix)]
async fn kill_group(pid: u32, signal: &str) {
    let _ = tokio::process::Command::new("kill")
        .args([&format!("-{signal}"), &format!("-{pid}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
}

#[cfg(unix)]
fn kill_group_sync(pgid: u32, signal: &str) {
    let _ = std::process::Command::new("kill")
        .args([&format!("-{signal}"), &format!("-{pgid}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(unix))]
async fn kill_group(pid: u32, _signal: &str) {
    let _ = tokio::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .status()
        .await;
}

#[cfg(not(unix))]
fn kill_group_sync(pgid: u32, _signal: &str) {
    let _ = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pgid.to_string()])
        .status();
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
