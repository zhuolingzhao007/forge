//! Host-wide and workspace-scoped resource coordination for build/test commands.
//!
//! Resources are keyed by `(name, scope, identity)`. Capacity 1 resources are
//! additionally guarded by an advisory file lock under the shared lock directory so
//! separate Forge processes (or worktree workers) queue instead of contending for the
//! same Cargo target directory / NSH test host / simulator.
use crate::config::{arg_present, load, program_base, program_matches, CommandRule, ProjectConfig};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ResourceKey {
    pub name: String,
    pub scope: String,
    pub identity: String,
}

impl ResourceKey {
    pub fn host(name: impl Into<String>) -> Self {
        Self { name: name.into(), scope: "host".into(), identity: "host".into() }
    }
    pub fn workspace(name: impl Into<String>, root: &Path) -> Self {
        Self { name: name.into(), scope: "workspace".into(), identity: canonical_string(root) }
    }
    pub fn slot_key(&self) -> String {
        format!("{}|{}|{}", self.name, self.scope, self.identity)
    }
}

fn canonical_string(path: &Path) -> String {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}

struct Slot {
    capacity: usize,
    sem: Arc<Semaphore>,
}

fn slots() -> &'static Mutex<HashMap<String, Arc<Slot>>> {
    static SLOTS: OnceLock<Mutex<HashMap<String, Arc<Slot>>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub struct ResourceLease {
    keys: Vec<String>,
    wait_ms: u64,
    _permits: Vec<OwnedSemaphorePermit>,
    _files: Vec<File>,
}

impl ResourceLease {
    pub fn keys(&self) -> &[String] {
        &self.keys
    }
    pub fn wait_ms(&self) -> u64 {
        self.wait_ms
    }
}

#[derive(Debug, Clone)]
pub struct ResourceCoordinator {
    root: PathBuf,
    capacities: BTreeMap<String, usize>,
    rules: Vec<CommandRule>,
    lock_dir: PathBuf,
}

impl Default for ResourceCoordinator {
    fn default() -> Self {
        Self::new(PathBuf::from("."), BTreeMap::new())
    }
}

impl ResourceCoordinator {
    pub fn for_project(root: &Path) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let cfg = load(&root).unwrap_or_default();
        Self::from_config(root, &cfg)
    }

    pub fn from_config(root: PathBuf, cfg: &ProjectConfig) -> Self {
        let lock_dir = std::env::var_os("FORGE_LOCK_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("forge-resource-locks"));
        Self { root, capacities: cfg.resources.clone(), rules: cfg.command_rules.clone(), lock_dir }
    }

    pub fn new(root: PathBuf, capacities: BTreeMap<String, usize>) -> Self {
        let lock_dir = std::env::var_os("FORGE_LOCK_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("forge-resource-locks"));
        Self { root, capacities, rules: Vec::new(), lock_dir }
    }

    pub fn with_lock_dir(mut self, dir: PathBuf) -> Self {
        self.lock_dir = dir;
        self
    }

    pub fn capacity(&self, name: &str) -> usize {
        self.capacities.get(name).copied().filter(|c| *c > 0).unwrap_or(1)
    }

    /// Classify a command into resource keys using configured rules first, then
    /// built-in rules for common build/test tools. Returns an empty list for commands
    /// that do not contend for shared engineering resources.
    pub fn classify(&self, program: &str, args: &[String], cwd: &Path) -> Vec<ResourceKey> {
        let base = program_base(program);
        for rule in &self.rules {
            if !program_matches(&rule.program, program, &base) {
                continue;
            }
            if !rule.args_contain.iter().all(|needle| arg_present(args, needle)) {
                continue;
            }
            let identity = match rule.scope.as_str() {
                "workspace" | "project" | "attempt" => canonical_string(cwd),
                _ => "host".to_string(),
            };
            return rule
                .resources
                .iter()
                .map(|name| ResourceKey { name: name.clone(), scope: rule.scope.clone(), identity: identity.clone() })
                .collect();
        }
        let mut keys = Vec::new();
        let has = |needle: &str| args.iter().any(|a| a == needle || a == &format!("--target={needle}"));
        match base.as_str() {
            "nsh" => {
                if args.iter().any(|a| a == "test") {
                    keys.push(ResourceKey::host("nsh_test"));
                    if has("ios") {
                        keys.push(ResourceKey::host("ios_simulator"));
                    }
                } else if args.iter().any(|a| matches!(a.as_str(), "build" | "check" | "run" | "package")) {
                    keys.push(ResourceKey::host("nsh_build"));
                    if has("ios") {
                        keys.push(ResourceKey::host("ios_simulator"));
                    }
                }
            }
            "cargo" | "cargo-nextest" => {
                if args.iter().any(|a| matches!(a.as_str(), "build" | "test" | "check" | "clippy" | "run" | "bench" | "doc")) {
                    keys.push(ResourceKey::workspace("cargo_target", &self.cwd_for_target(cwd, args)));
                }
            }
            "swift" => {
                if args.iter().any(|a| matches!(a.as_str(), "build" | "test" | "package")) {
                    keys.push(ResourceKey::workspace("swift_build", cwd));
                }
            }
            "xcodebuild" => keys.push(ResourceKey::host("ios_simulator")),
            "pnpm" | "npm" | "yarn" => {
                if args.iter().any(|a| matches!(a.as_str(), "install" | "add" | "ci")) {
                    keys.push(ResourceKey::workspace("package_manager", cwd));
                }
            }
            _ => {}
        }
        // Configured resources for a known name override the built-in default capacity.
        let _ = &self.root;
        keys
    }

    fn cwd_for_target(&self, cwd: &Path, args: &[String]) -> PathBuf {
        if let Some(dir) = args.iter().position(|a| a == "--target-dir").and_then(|i| args.get(i + 1)) {
            let p = Path::new(dir);
            return if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
        }
        if let Some(env_dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(env_dir);
            return if p.is_absolute() { p } else { cwd.join(p) };
        }
        cwd.to_path_buf()
    }

    /// Acquire all keys in a deterministic order. Waiting is async and cancellation-safe:
    /// dropping the returned future releases any permits or file locks already held.
    pub async fn acquire(&self, keys: &[ResourceKey]) -> Result<ResourceLease, String> {
        let started = Instant::now();
        let mut ordered = keys.to_vec();
        ordered.sort_by(|a, b| a.slot_key().cmp(&b.slot_key()));
        ordered.dedup_by(|a, b| a.slot_key() == b.slot_key());

        let mut permits = Vec::new();
        let mut files = Vec::new();
        let mut labels = Vec::new();
        for key in &ordered {
            let slot_key = key.slot_key();
            let capacity = self.capacity(&key.name);
            let slot = {
                let mut map = slots().lock().map_err(|_| "resource slot registry poisoned".to_string())?;
                map.entry(slot_key.clone())
                    .or_insert_with(|| Arc::new(Slot { capacity, sem: Arc::new(Semaphore::new(capacity)) }))
                    .clone()
            };
            let permit = slot
                .sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| format!("resource slot {slot_key} closed"))?;
            if slot.capacity == 1 {
                let file = self.acquire_file_lock(&slot_key).await?;
                files.push(file);
            }
            permits.push(permit);
            labels.push(slot_key);
        }
        Ok(ResourceLease { keys: labels, wait_ms: started.elapsed().as_millis() as u64, _permits: permits, _files: files })
    }

    async fn acquire_file_lock(&self, slot_key: &str) -> Result<File, String> {
        std::fs::create_dir_all(&self.lock_dir)
            .map_err(|e| format!("cannot create lock dir {}: {e}", self.lock_dir.display()))?;
        let digest = blake3::hash(slot_key.as_bytes()).to_hex().to_string();
        let path = self.lock_dir.join(format!("{}.lock", &digest[..24]));
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("cannot open lock {}: {e}", path.display()))?;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) => {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(std::fs::TryLockError::Error(err)) => {
                    return Err(format!("cannot lock resource {slot_key}: {err}"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }
    fn unique_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("forge-env-res-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn classifies_builtin_nsh_and_cargo_commands() {
        let root = unique_root("classify");
        let coord = ResourceCoordinator::new(root.clone(), BTreeMap::new());
        let nsh = coord.classify("nsh", &args(&["test", "--target", "ios"]), &root);
        let names: Vec<_> = nsh.iter().map(|k| k.name.as_str()).collect();
        assert!(names.contains(&"nsh_test"));
        assert!(names.contains(&"ios_simulator"));
        let cargo = coord.classify("/Users/x/.cargo/bin/cargo", &args(&["test", "--workspace"]), &root);
        assert_eq!(cargo[0].name, "cargo_target");
        assert_eq!(cargo[0].scope, "workspace");
        assert!(coord.classify("echo", &args(&["hi"]), &root).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn configured_rules_take_precedence() {
        let root = unique_root("rules");
        let cfg: ProjectConfig = toml::from_str(
            r#"
[[command_resources]]
program = "make"
args_contain = ["test"]
resources = ["make_test"]
scope = "host"
"#,
        )
        .unwrap();
        let coord = ResourceCoordinator::from_config(root.clone(), &cfg);
        let keys = coord.classify("make", &args(&["test"]), &root);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].name, "make_test");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn capacity_one_serializes_waiters() {
        let root = unique_root("serial");
        let coord = ResourceCoordinator::new(root.clone(), BTreeMap::new()).with_lock_dir(root.join("locks"));
        let key = ResourceKey::host(format!("test_serial_{}", std::process::id()));
        let c1 = coord.clone();
        let k1 = key.clone();
        let first = tokio::spawn(async move {
            let lease = c1.acquire(&[k1]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(160)).await;
            drop(lease);
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let started = Instant::now();
        let lease = coord.acquire(&[key]).await.unwrap();
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(110), "second waiter should queue behind first: {waited:?}");
        assert!(lease.wait_ms() >= 100);
        drop(lease);
        first.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn capacity_two_allows_overlap() {
        let root = unique_root("parallel");
        let mut caps = BTreeMap::new();
        let name = format!("test_parallel_{}", std::process::id());
        caps.insert(name.clone(), 2);
        let coord = ResourceCoordinator::new(root.clone(), caps).with_lock_dir(root.join("locks"));
        let key = ResourceKey::host(name);
        let c1 = coord.clone();
        let k1 = key.clone();
        let first = tokio::spawn(async move {
            let lease = c1.acquire(&[k1]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(160)).await;
            drop(lease);
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let started = Instant::now();
        let lease = coord.acquire(&[key]).await.unwrap();
        assert!(started.elapsed() < Duration::from_millis(120));
        drop(lease);
        first.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
    }
}
