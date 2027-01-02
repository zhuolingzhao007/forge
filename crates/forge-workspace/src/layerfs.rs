//! LayerFS host-mode isolation for Mission write attempts.
//!
//! One LayerFS project per workspace root. Its `base` branch mirrors the user's
//! directory; each attempt gets its own branch, mounted at a fixed slot path so
//! path-keyed build caches stay warm. Results return to the user's directory
//! through the journaled merge in [`crate::merge`].

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use forge_domain::ForgeError;
use forge_domain::MergeVersion;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::merge::{file_version, merge_lock_path, open_lock, reject_symlinks};

/// Matches the largest `maxAgents` a mission may request.
const SLOTS: usize = 16;
/// Rebuildable output, left out of the workspace when git ignores it.
const BUILD_DIRS: &[&str] = &[
    "target",
    "dist",
    ".next",
    ".build",
    "DerivedData",
    ".nsh",
    ".codegraph",
    ".cache",
];
/// Tool state that never returns to the user's directory.
const STATE_DIRS: &[&str] = &[".git", ".forge", ".codegraph", ".nsh"];
const CALL: Duration = Duration::from_secs(120);
const IMPORT: Duration = Duration::from_secs(3600);

/// `FORGE_LAYERFS_BIN`, then `PATH`, then the default install location.
pub fn find_layerfs() -> Option<PathBuf> {
    let explicit = std::env::var_os("FORGE_LAYERFS_BIN")
        .map(PathBuf::from)
        .map(|p| if p.is_dir() { p.join("layerfs") } else { p });
    let path = std::env::var_os("PATH").unwrap_or_default();
    let installed = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin/layerfs"));
    explicit
        .into_iter()
        .chain(std::env::split_paths(&path).map(|dir| dir.join("layerfs")))
        .chain(installed)
        .find(|p| p.is_file())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Entry {
    Dir,
    Link(PathBuf),
    File { size: u64, mtime: u64, mode: u32 },
}

/// The LayerFS project of one workspace root and what its `base` branch holds.
#[derive(Serialize, Deserialize)]
struct State {
    project: String,
    files: BTreeMap<PathBuf, Entry>,
}

struct CliError {
    code: String,
    message: String,
    conflicts: Vec<String>,
}

impl From<CliError> for ForgeError {
    fn from(err: CliError) -> Self {
        ForgeError::Command(format!("layerfs {}: {}", err.code, err.message))
    }
}

#[derive(Debug, Clone)]
pub struct LayerFs {
    cli: PathBuf,
    /// `LAYERFS_ROOT`, private to Forge so user-managed LayerFS homes are untouched.
    home: PathBuf,
    dir: PathBuf,
    root: PathBuf,
    key: String,
    /// Held exclusively while a result is written back into `root`.
    merge_lock: PathBuf,
}

/// A mount that is discarded when dropped; callers commit whatever they keep.
#[derive(Debug)]
struct Mounted {
    fs: LayerFs,
    name: String,
    path: PathBuf,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.fs.unmount(&self.name);
    }
}

/// An attempt's private, writable copy of the workspace.
#[derive(Debug)]
pub struct LayerWorkspace {
    mount: Mounted,
    project: String,
    branch: String,
    fork: String,
    slot: usize,
    snapshot: bool,
    /// Paths the write tools reported; identical rewrites leave no content diff.
    written: Vec<PathBuf>,
    _lock: File,
}

/// An attempt's result combined with everything that landed since it forked.
/// Holds the project's integration lock until dropped.
#[derive(Debug)]
pub struct Integration {
    /// Tree holding the combined result.
    pub path: PathBuf,
    /// Other changes landed, so `path` was never verified by the attempt.
    pub rebased: bool,
    /// Changed files that belong in the user's directory, with their content before.
    pub files: Vec<(String, Option<MergeVersion>)>,
    pub root: PathBuf,
    candidate: Option<Mounted>,
    workspace: Option<LayerWorkspace>,
    _lock: File,
}

impl LayerFs {
    pub fn new(cli: PathBuf, data_dir: &Path, project_root: &Path) -> Result<Self, ForgeError> {
        let root = project_root.canonicalize()?;
        let key = blake3::hash(root.to_string_lossy().as_bytes()).to_hex()[..12].to_string();
        let base = data_dir.join("layerfs");
        let dir = base.join("projects").join(&key);
        fs::create_dir_all(&dir)?;
        let merge_lock = merge_lock_path(data_dir, &root)?;
        Ok(Self {
            cli,
            home: base.join("root"),
            dir,
            root,
            key,
            merge_lock,
        })
    }

    /// Bring `base` up to date with the user's directory and mount a fresh branch of it.
    pub fn acquire(&self) -> Result<LayerWorkspace, ForgeError> {
        let (slot, lock) = self.lock_slot()?;
        let _base = self.lock("base.lock")?;
        let (state, head) = self.sync()?;
        let branch = unique("t");
        self.call(&["branch", "fork", &state.project, &branch, "base"], CALL)?;
        let mount = self.mount(&state.project, &branch, &format!("f{}-s{slot}", self.key))?;
        Ok(LayerWorkspace {
            mount,
            project: state.project,
            branch,
            fork: head,
            slot,
            snapshot: false,
            written: Vec::new(),
            _lock: lock,
        })
    }

    fn lock(&self, name: &str) -> Result<File, ForgeError> {
        let file = open_lock(self.dir.join(name))?;
        file.lock()?;
        Ok(file)
    }

    fn lock_slot(&self) -> Result<(usize, File), ForgeError> {
        loop {
            for slot in 0..SLOTS {
                let file = open_lock(self.dir.join(format!("slot-{slot}.lock")))?;
                match file.try_lock() {
                    Ok(()) => return Ok((slot, file)),
                    Err(TryLockError::WouldBlock) => {}
                    Err(TryLockError::Error(err)) => return Err(err.into()),
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// One CLI call. Never retried: a lost reply leaves the outcome unknown.
    fn call(&self, args: &[&str], timeout: Duration) -> Result<Value, CliError> {
        let failed = |message: String| CliError {
            code: "Unavailable".into(),
            message: format!("{}: {message}", args.join(" ")),
            conflicts: Vec::new(),
        };
        let mut command = Command::new(&self.cli);
        command
            .args(args)
            .arg("--json")
            .env("LAYERFS_ROOT", &self.home)
            .env("LAYERFS_CALLER", "forge")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // The daemon it starts must outlive a signal aimed at Forge's process group.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
        let drain = |mut pipe: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            })
        };
        let stdout = drain(Box::new(child.stdout.take().expect("piped stdout")));
        let stderr = drain(Box::new(child.stderr.take().expect("piped stderr")));
        let deadline = Instant::now() + timeout;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| failed(e.to_string()))? {
                break status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed("timed out".into()));
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        if status.success() {
            return serde_json::from_slice(&stdout).map_err(|e| failed(e.to_string()));
        }
        let Ok(body) = serde_json::from_slice::<Value>(&stderr) else {
            return Err(failed(String::from_utf8_lossy(&stderr).trim().to_string()));
        };
        let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
        Err(CliError {
            code: text("error"),
            message: text("message"),
            conflicts: body["conflicts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
        })
    }

    fn field(&self, args: &[&str], key: &str) -> Result<String, ForgeError> {
        let reply = self.call(args, CALL)?;
        reply[key]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| ForgeError::Command(format!("layerfs reply has no `{key}`: {reply}")))
    }

    fn mount(&self, project: &str, branch: &str, name: &str) -> Result<Mounted, ForgeError> {
        // A crashed process or daemon can leave this name behind.
        self.unmount(name);
        let path = self.field(
            &[
                "workspace",
                "mount",
                project,
                branch,
                "--host",
                "--name",
                name,
            ],
            "path",
        )?;
        Ok(Mounted {
            fs: self.clone(),
            name: name.to_string(),
            path: path.into(),
        })
    }

    fn unmount(&self, name: &str) {
        let target = format!("host:{name}");
        let _ = self.call(
            &["workspace", "unmount", &target, "--discard", "--force"],
            CALL,
        );
    }

    fn commit(&self, name: &str) -> Result<(), ForgeError> {
        let target = format!("host:{name}");
        self.call(&["workspace", "commit", &target, "-m", "forge"], CALL)?;
        Ok(())
    }

    fn head(&self, project: &str) -> Result<String, ForgeError> {
        self.field(&["branch", "get", project, "base"], "commit")
    }

    fn save(&self, state: &State) -> Result<(), ForgeError> {
        let staged = self.dir.join("state.json.tmp");
        File::create(&staged)?.write_all(&serde_json::to_vec(state)?)?;
        fs::rename(staged, self.dir.join("state.json"))?;
        Ok(())
    }

    fn load_or_import(&self) -> Result<State, ForgeError> {
        if let Ok(bytes) = fs::read(self.dir.join("state.json")) {
            if let Ok(state) = serde_json::from_slice::<State>(&bytes) {
                // Only a missing project warrants a new import; other failures surface.
                match self.call(&["branch", "get", &state.project, "base"], CALL) {
                    Ok(_) => return Ok(state),
                    Err(err) if err.code != "NotFound" => return Err(err.into()),
                    Err(_) => {}
                }
            }
        }
        self.import()
    }

    /// First use of a root: stage a filtered clone so secrets and build output
    /// never enter the LayerFS store.
    fn import(&self) -> Result<State, ForgeError> {
        self.call(&["home", "init"], CALL)?;
        if let Err(err) = self.call(&["store", "create", "forge"], CALL) {
            if err.code != "Exists" {
                return Err(err.into());
            }
        }
        let machine = if cfg!(target_os = "macos") {
            "macos-host"
        } else {
            "linux-host"
        };
        // Refused while a daemon is alive; by then an earlier import has set it.
        if let Err(err) = self.call(&["machine", "update", machine, "--workspaces", "64"], CALL) {
            if err.code != "InUse" {
                return Err(err.into());
            }
        }

        let files = scan(&self.root)?;
        let staging = self.dir.join("staging");
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging)?;
        for (rel, entry) in &files {
            ignore_vanished(materialize(&self.root.join(rel), &staging.join(rel), entry))?;
        }
        let project = format!("forge/{}", unique("p"));
        let folder = staging.to_string_lossy().into_owned();
        let init = ["project", "init", project.as_str(), folder.as_str()];
        // LayerFS 2.0.0 fails the first import into a new Store with ENOENT; nothing is kept.
        if self.call(&init, IMPORT).is_err() {
            self.call(&init, IMPORT)?;
        }
        let _ = fs::remove_dir_all(&staging);
        self.call(&["branch", "fork", &project, "base", "main"], CALL)?;
        let state = State { project, files };
        self.save(&state)?;
        Ok(state)
    }

    /// Apply what changed in the user's directory to `base`. Call under `base.lock`.
    fn sync(&self) -> Result<(State, String), ForgeError> {
        // Never read the user's tree halfway through a write-back.
        let merging = open_lock(self.merge_lock.clone())?;
        merging.lock_shared()?;
        let mut state = self.load_or_import()?;
        let files = scan(&self.root)?;
        if files != state.files {
            let base = self.mount(&state.project, "base", &format!("f{}-base", self.key))?;
            for rel in state
                .files
                .keys()
                .rev()
                .filter(|rel| !files.contains_key(*rel))
            {
                let path = base.path.join(rel);
                if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                    let _ = fs::remove_dir(path);
                } else {
                    ignore_vanished(fs::remove_file(path))?;
                }
            }
            for (rel, entry) in files
                .iter()
                .filter(|(rel, entry)| state.files.get(*rel) != Some(*entry))
            {
                let target = base.path.join(rel);
                ignore_vanished(materialize(&self.root.join(rel), &target, entry))?;
                if matches!(entry, Entry::File { .. }) {
                    // A new mtime, or mtime-based builds keep output of the old content.
                    ignore_vanished(
                        File::open(&target).and_then(|f| f.set_modified(SystemTime::now())),
                    )?;
                }
            }
            self.commit(&base.name)?;
            state.files = files;
            self.save(&state)?;
        }
        let head = self.head(&state.project)?;
        Ok((state, head))
    }

    /// Non-directory paths whose content or mode differs between `from` and `branch`.
    fn diff(
        &self,
        project: &str,
        branch: &str,
        from: &str,
    ) -> Result<Vec<(PathBuf, String)>, ForgeError> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut args = vec![
                "commit", "diff", project, branch, "--from", from, "--detail", "--limit", "1000",
            ];
            if let Some(cursor) = &cursor {
                args.extend(["--cursor", cursor]);
            }
            let reply = self.call(&args, CALL)?;
            for item in reply["items"].as_array().into_iter().flatten() {
                let (Some(path), Some(kind)) = (item["path"].as_str(), item["type"].as_str())
                else {
                    return Err(ForgeError::Command(format!(
                        "unreadable layerfs diff entry: {item}"
                    )));
                };
                if kind != "dir" && item["change"] != "mtime" {
                    out.push((
                        PathBuf::from(path.trim_start_matches('/')),
                        kind.to_string(),
                    ));
                }
            }
            cursor = reply["next_cursor"].as_str().map(str::to_string);
            if cursor.is_none() {
                return Ok(out);
            }
        }
    }

    /// Keep what the user's git would see: no tool state, secrets or ignored output.
    fn writeback(&self, changes: Vec<(PathBuf, String)>) -> Result<Vec<String>, ForgeError> {
        let git = self.root.join(".git").exists();
        let tracked = if git && changes.iter().any(|(rel, _)| is_secret_path(rel)) {
            git_paths(&self.root, &["ls-files", "-z"], Vec::new())?
        } else {
            HashSet::new()
        };
        let kept: Vec<(String, String)> = changes
            .into_iter()
            .filter(|(rel, _)| {
                !has_component(rel, STATE_DIRS)
                    && (!is_secret_path(rel) || tracked.contains(rel))
                    && (git || !has_component(rel, BUILD_DIRS))
            })
            .filter_map(|(rel, kind)| Some((rel.to_str()?.to_string(), kind)))
            .collect();
        let ignored = if git && !kept.is_empty() {
            let input: Vec<u8> = kept
                .iter()
                .flat_map(|(rel, _)| rel.bytes().chain([0]))
                .collect();
            git_paths(&self.root, &["check-ignore", "-z", "--stdin"], input)?
        } else {
            HashSet::new()
        };
        kept.into_iter()
            .filter(|(rel, _)| !ignored.contains(Path::new(rel)))
            .map(|(rel, kind)| match kind.as_str() {
                "file" => Ok(rel),
                _ => Err(ForgeError::InvalidInput(format!(
                    "cannot write back a {kind}: {rel}"
                ))),
            })
            .collect()
    }

    /// Content of `rel` in `base`: the user's file, provided it has not moved since the sync.
    fn base_version(&self, state: &State, rel: &Path) -> Result<Option<MergeVersion>, ForgeError> {
        reject_symlinks(&self.root, rel)?;
        let path = self.root.join(rel);
        let changed =
            || ForgeError::Other(format!("workspace changed during task: {}", rel.display()));
        let seen = state.files.get(rel).cloned();
        let present = read_entry(&path)?;
        if present != seen {
            // Excluded from the workspace (a secret, build output) or created meanwhile.
            return Err(if seen.is_none() {
                ForgeError::Other(format!("cannot overwrite a file the attempt never saw: {}", rel.display()))
            } else {
                changed()
            });
        }
        file_version(&path)
    }
}

impl LayerWorkspace {
    pub fn path(&self) -> &Path {
        &self.mount.path
    }

    pub fn slot(&self) -> usize {
        self.slot
    }

    /// Every file the attempt changed, whether through a write tool or a command.
    /// Also freezes the attempt: later writes, such as verification output, are discarded.
    pub fn changes(&mut self, written: &[String]) -> Result<Vec<String>, ForgeError> {
        self.mount.fs.commit(&self.mount.name)?;
        self.snapshot = true;
        // Write tools accept absolute paths inside the workspace; the diff is relative.
        let root = self.mount.path.canonicalize()?;
        self.written = written
            .iter()
            .map(Path::new)
            .filter_map(|path| match path.is_absolute() {
                true => path.strip_prefix(&self.mount.path).or_else(|_| path.strip_prefix(&root)).ok(),
                false => Some(path),
            })
            .map(|path| path.components().filter(|c| !matches!(c, std::path::Component::CurDir)).collect())
            .collect();
        self.collect(&self.branch, &self.fork)
    }

    fn collect(&self, tree: &str, from: &str) -> Result<Vec<String>, ForgeError> {
        let fs = &self.mount.fs;
        // Commands leave build output behind, so their changes follow git's ignore
        // rules. A write tool names its target on purpose, so that file is kept.
        let mut changes = fs.writeback(fs.diff(&self.project, tree, from)?)?;
        changes.extend(
            self.written
                .iter()
                .filter(|path| !has_component(path, STATE_DIRS))
                .filter_map(|path| path.to_str().map(str::to_string)),
        );
        changes.sort();
        changes.dedup();
        Ok(changes)
    }

    /// Combine the attempt with what landed since it forked. Waits for the
    /// project's previous integration to finish.
    pub fn integrate(self) -> Result<Integration, ForgeError> {
        let fs = self.mount.fs.clone();
        let lock = fs.lock("integrate.lock")?;
        let base = fs.lock("base.lock")?;
        let (state, head) = fs.sync()?;
        if !self.snapshot {
            fs.commit(&self.mount.name)?;
        }
        let rebased = head != self.fork;
        let (candidate, tree, from) = if rebased {
            let tree = unique("c");
            fs.call(
                &[
                    "branch",
                    "merge",
                    &self.project,
                    "base",
                    &self.branch,
                    "--into",
                    &tree,
                ],
                CALL,
            )
            .map_err(|err| match err.code.as_str() {
                "Conflict" => ForgeError::Other(format!(
                    "conflicts with changes merged meanwhile: {}",
                    err.conflicts.join(", ")
                )),
                _ => err.into(),
            })?;
            let mount = fs.mount(&self.project, &tree, &format!("f{}-merge", fs.key))?;
            (Some(mount), tree, head)
        } else {
            (None, self.branch.clone(), self.fork.clone())
        };
        let files = self
            .collect(&tree, &from)?
            .into_iter()
            .map(|rel| {
                let before = fs.base_version(&state, Path::new(&rel))?;
                Ok((rel, before))
            })
            .collect::<Result<Vec<_>, ForgeError>>()?;
        drop(base);
        Ok(Integration {
            path: candidate
                .as_ref()
                .map_or_else(|| self.mount.path.clone(), |m| m.path.clone()),
            rebased,
            files,
            root: fs.root.clone(),
            candidate,
            workspace: Some(self),
            _lock: lock,
        })
    }
}

impl Integration {
    /// Unmount once the merged contents are pinned elsewhere; the lock stays held.
    pub fn release_mounts(&mut self) {
        self.candidate = None;
        self.workspace = None;
    }
}

/// A LayerFS resource name; names stay taken after removal, so never reuse one.
fn unique(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..16]
    )
}

fn has_component(rel: &Path, names: &[&str]) -> bool {
    rel.components()
        .any(|c| c.as_os_str().to_str().is_some_and(|c| names.contains(&c)))
}

/// Looks like a credential. Committed files and vendored fixtures are part of the project.
fn is_secret_path(rel: &Path) -> bool {
    if has_component(rel, &["node_modules"]) {
        return false;
    }
    let Some(name) = rel.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    if let Some(suffix) = name.strip_prefix(".env.") {
        return !matches!(suffix, "example" | "sample" | "template");
    }
    name == ".env"
        || matches!(
            rel.extension().and_then(OsStr::to_str),
            Some("pem" | "key" | "p8" | "p12")
        )
}

fn git_paths(root: &Path, args: &[&str], input: Vec<u8>) -> Result<HashSet<PathBuf>, ForgeError> {
    let mut child = Command::new("git")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output()?;
    let _ = writer.join();
    // `check-ignore` exits 1 when nothing matches.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(ForgeError::Command(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(output
        .stdout
        .split(|b| *b == 0)
        .filter(|raw| !raw.is_empty())
        .map(|raw| PathBuf::from(String::from_utf8_lossy(raw).trim_end_matches('/')))
        .collect())
}

fn read_entry(path: &Path) -> Result<Option<Entry>, ForgeError> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let kind = meta.file_type();
    Ok(if kind.is_symlink() {
        Some(Entry::Link(fs::read_link(path)?))
    } else if kind.is_dir() {
        Some(Entry::Dir)
    } else if kind.is_file() {
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777;
        #[cfg(not(unix))]
        let mode = if meta.permissions().readonly() {
            0o444
        } else {
            0o644
        };
        let mtime = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Some(Entry::File {
            size: meta.len(),
            mtime,
            mode,
        })
    } else {
        None
    })
}

/// Everything an agent needs to build and test, keyed by relative path.
fn scan(root: &Path) -> Result<BTreeMap<PathBuf, Entry>, ForgeError> {
    let ignored = if root.join(".git").exists() {
        Some(git_paths(
            root,
            &[
                "ls-files",
                "-z",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
            ],
            Vec::new(),
        )?)
    } else {
        None
    };
    let tracked = match ignored {
        Some(_) => git_paths(root, &["ls-files", "-z"], Vec::new())?,
        None => HashSet::new(),
    };
    let mut out = BTreeMap::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(dir) = pending.pop() {
        let vendored = has_component(&dir, &["node_modules"]);
        let items = match fs::read_dir(root.join(&dir)) {
            Ok(items) => items,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err.into()),
        };
        for item in items {
            let item = item?;
            let rel = dir.join(item.file_name());
            if rel.to_str().is_none() {
                continue;
            }
            let Some(entry) = read_entry(&item.path())? else {
                continue;
            };
            if entry == Entry::Dir {
                let build = !vendored
                    && item
                        .file_name()
                        .to_str()
                        .is_some_and(|n| BUILD_DIRS.contains(&n));
                if build && ignored.as_ref().is_none_or(|set| set.contains(&rel)) {
                    continue;
                }
                pending.push(rel.clone());
            } else if is_secret_path(&rel) && !tracked.contains(&rel) {
                continue;
            }
            out.insert(rel, entry);
        }
    }
    Ok(out)
}

fn materialize(from: &Path, to: &Path, entry: &Entry) -> std::io::Result<()> {
    match to.symlink_metadata() {
        Ok(meta) if meta.is_dir() && *entry == Entry::Dir => return Ok(()),
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(to)?,
        Ok(_) => fs::remove_file(to)?,
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    match entry {
        Entry::Dir => fs::create_dir(to),
        #[cfg(unix)]
        Entry::Link(target) => std::os::unix::fs::symlink(target, to),
        #[cfg(not(unix))]
        Entry::Link(_) => Ok(()),
        Entry::File { .. } => fs::copy(from, to).map(drop),
    }
}

/// The user may delete a file between the scan and the copy; the next sync sees it.
fn ignore_vanished(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
#[path = "layerfs_tests.rs"]
mod tests;
