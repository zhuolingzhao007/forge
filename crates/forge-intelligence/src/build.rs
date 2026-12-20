//! Build fingerprints and single-flight (in-flight) deduplication for identical builds/tests.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{watch, Mutex};

const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", ".build", ".swiftpm", ".nsh", ".forge", ".codegraph"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildFingerprint {
    pub command: String,
    pub cwd: String,
    pub inputs_hash: String,
    pub env_hash: String,
    pub value: String,
}

/// Deterministic hash of a workspace tree (paths + file contents), excluding generated
/// directories. Used to decide whether a cached build/test result is still valid.
pub fn project_state_hash(root: &Path) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut hasher = blake3::Hasher::new();
    hash_tree(&mut hasher, &root, &root);
    hasher.finalize().to_hex().to_string()
}

fn hash_tree(hasher: &mut blake3::Hasher, root: &Path, dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            hash_tree(hasher, root, &path);
        } else if let Ok(rel) = path.strip_prefix(root) {
            hasher.update(rel.to_string_lossy().as_bytes());
            if let Ok(bytes) = std::fs::read(&path) {
                hasher.update(&bytes);
            }
        }
    }
}

/// Fingerprint a build/test command against the current workspace inputs and relevant env.
pub fn build_fingerprint(
    root: &Path,
    program: &str,
    args: &[String],
    cwd: &Path,
    extra_env: &[(&str, &str)],
) -> BuildFingerprint {
    let inputs_hash = project_state_hash(root);
    let canonical_cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let cwd_label = canonical_cwd.strip_prefix(&root.canonicalize().unwrap_or_else(|_| root.to_path_buf())).unwrap_or(&canonical_cwd).to_string_lossy().into_owned();
    let mut env_items: Vec<(String, String)> = ["PATH", "HOME", "RUSTFLAGS", "CARGO_TARGET_DIR", "NODE_ENV"]
        .iter()
        .map(|key| (key.to_string(), std::env::var(key).unwrap_or_default()))
        .collect();
    for (k, v) in extra_env {
        env_items.push((k.to_string(), v.to_string()));
    }
    env_items.sort();
    let env_hash = blake3::hash(format!("{env_items:?}").as_bytes()).to_hex().to_string()[..16].to_string();
    let command = format!("{program} {}", args.join(" "));
    let value = blake3::hash(format!("{cwd_label}|{command}|{inputs_hash}|{env_hash}").as_bytes()).to_hex().to_string();
    BuildFingerprint { command, cwd: cwd_label, inputs_hash, env_hash, value }
}

/// Coalesces identical in-flight builds/tests: the second caller waits for the first
/// result and receives it with `deduplicated=true` instead of starting another process.
#[derive(Clone, Default)]
pub struct BuildCoordinator {
    inflight: Arc<Mutex<HashMap<String, watch::Receiver<Option<String>>>>>,
}

impl BuildCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn run<F>(&self, key: &str, work: F) -> (String, bool)
    where
        F: Future<Output = String>,
    {
        let mut leader: Option<watch::Sender<Option<String>>> = None;
        {
            let mut map = self.inflight.lock().await;
            if let Some(mut rx) = map.get(key).cloned() {
                drop(map);
                loop {
                    if let Some(result) = rx.borrow().clone() {
                        return (result, true);
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
            } else {
                let (tx, _rx) = watch::channel(None);
                map.insert(key.to_string(), tx.subscribe());
                leader = Some(tx);
            }
        }
        if leader.is_none() {
            // leader disappeared without publishing (panic/cancel); run it ourselves
            let (tx, _rx) = watch::channel(None);
            let mut map = self.inflight.lock().await;
            if let Some(existing) = map.get(key).cloned() {
                drop(map);
                let mut rx = existing;
                loop {
                    if let Some(result) = rx.borrow().clone() {
                        return (result, true);
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
            } else {
                map.insert(key.to_string(), tx.subscribe());
                leader = Some(tx);
            }
        }
        let result = work.await;
        let tx = leader.expect("leader sender");
        let _ = tx.send(Some(result.clone()));
        self.inflight.lock().await.remove(key);
        (result, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn identical_inflight_builds_share_one_execution() {
        let coordinator = Arc::new(BuildCoordinator::new());
        let runs = Arc::new(AtomicUsize::new(0));
        let make = |coordinator: Arc<BuildCoordinator>, runs: Arc<AtomicUsize>| async move {
            coordinator
                .run("fp-1", async move {
                    runs.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    "ok".to_string()
                })
                .await
        };
        let (a, b) = tokio::join!(make(coordinator.clone(), runs.clone()), make(coordinator.clone(), runs.clone()));
        assert_eq!(a.0, "ok");
        assert_eq!(b.0, "ok");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(a.1 ^ b.1, "exactly one caller should be deduplicated: {a:?} {b:?}");
        let (c, dedup) = coordinator.run("fp-1", async { "run-2".to_string() }).await;
        assert_eq!(c, "run-2");
        assert!(!dedup);
    }

    #[test]
    fn fingerprint_changes_with_inputs_arguments_and_env() {
        let dir = std::env::temp_dir().join(format!(
            "forge-intel-build-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "one").unwrap();
        let args = vec!["test".to_string()];
        let first = build_fingerprint(&dir, "cargo", &args, &dir, &[]);
        std::fs::write(dir.join("a.txt"), "two").unwrap();
        let second = build_fingerprint(&dir, "cargo", &args, &dir, &[]);
        assert_ne!(first.value, second.value);
        assert_ne!(first.inputs_hash, second.inputs_hash);
        let other_args = vec!["build".to_string()];
        let third = build_fingerprint(&dir, "cargo", &other_args, &dir, &[]);
        assert_ne!(second.value, third.value);
        let env_changed = build_fingerprint(&dir, "cargo", &args, &dir, &[("RUSTFLAGS", "-C opt-level=2")]);
        assert_ne!(second.env_hash, env_changed.env_hash);
        assert_eq!(first.command, "cargo test");
        let _ = std::fs::remove_dir_all(dir);
    }
}
