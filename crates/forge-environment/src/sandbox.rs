//! macOS Seatbelt process sandboxing for Lab candidates and harness subjects.
//!
//! Uses `/usr/bin/sandbox-exec` with a generated deny-by-default profile:
//! - network is denied unless explicitly allowed;
//! - writes are limited to explicit writable roots (plus `/dev/null`);
//! - reads are limited to system/toolchain roots, explicit writable/readable
//!   roots and the executable's directory, so secrets like `~/.ssh` or `~/.aws`
//!   are not visible to the child process.
//!
//! This module targets macOS only; other platforms report `Unsupported`.

use std::path::{Path, PathBuf};
use thiserror::Error;

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("macOS Seatbelt sandbox (/usr/bin/sandbox-exec) is not available")]
    Unsupported,
    #[error("invalid sandbox configuration: {0}")]
    Invalid(String),
    #[error("sandbox preflight failed: {0}")]
    Preflight(String),
}

#[derive(Debug, Clone, Default)]
pub struct SandboxSpec {
    /// Directories the child may create/modify files under. They are also
    /// readable.
    pub writable_roots: Vec<PathBuf>,
    /// Extra read-only roots beyond the default system/toolchain roots.
    pub readable_roots: Vec<PathBuf>,
    pub allow_network: bool,
}

impl SandboxSpec {
    pub fn new(writable_roots: Vec<PathBuf>) -> Self {
        Self { writable_roots, readable_roots: Vec::new(), allow_network: false }
    }

    pub fn allow_network(mut self, allow: bool) -> Self {
        self.allow_network = allow;
        self
    }

    pub fn add_readable_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.readable_roots.push(root.into());
        self
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// System, SDK and toolchain roots that stay readable inside the sandbox.
/// User data directories (`~/.ssh`, `~/.aws`, `~/Documents`, ...) are
/// intentionally not included.
pub fn default_system_read_roots() -> Vec<PathBuf> {
    let mut roots: Vec<&str> = vec![
        "/usr",
        "/bin",
        "/sbin",
        "/System",
        "/Library",
        "/Applications/Xcode.app",
        "/private/etc",
        "/private/var/select",
        "/etc",
        "/opt/homebrew",
    ];
    // Keep the list deterministic and free of duplicates in the profile.
    roots.sort_unstable();
    roots.dedup();
    let mut out: Vec<PathBuf> = roots.into_iter().map(PathBuf::from).collect();
    // Installed Xcode versions are version-suffixed (e.g. Xcode-27.2.0.app).
    if let Ok(entries) = std::fs::read_dir("/Applications") {
        let mut xcodes: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(|name| name.starts_with("Xcode") && name.ends_with(".app"))
                    .unwrap_or(false)
            })
            .collect();
        xcodes.sort();
        out.extend(xcodes);
    }
    if let Some(home) = home_dir() {
        for rel in [".cargo", ".rustup", ".local", "Library/Developer"] {
            let path = home.join(rel);
            if path.exists() {
                out.push(path);
            }
        }
    }
    out
}

fn normalized_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        let mut add = |p: PathBuf| {
            if !p.as_os_str().is_empty() && !out.contains(&p) {
                out.push(p);
            }
        };
        add(root.clone());
        if let Ok(canonical) = root.canonicalize() {
            add(canonical);
        }
    }
    out
}

fn env_read_roots() -> Vec<PathBuf> {
    std::env::var_os("FORGE_SANDBOX_READ_ROOTS")
        .map(|raw| {
            std::env::split_paths(&raw)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn effective_read_roots(spec: &SandboxSpec) -> Vec<PathBuf> {
    let mut roots = default_system_read_roots();
    roots.extend(spec.readable_roots.iter().cloned());
    roots.extend(spec.writable_roots.iter().cloned());
    roots.extend(env_read_roots());
    normalized_roots(&roots)
}

fn seatbelt_escape(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}

fn subpath_clause(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in normalized_roots(paths) {
        out.push_str(&format!(" (subpath \"{}\")", seatbelt_escape(&path)));
    }
    out
}

/// Build the Seatbelt profile string (exposed for tests and diagnostics).
///
/// The base skeleton follows the mature OSS pattern used by Codex and
/// Anthropic's sandbox-runtime: narrow process/fork rules, same-sandbox signal
/// and task-port targets, and a specific Mach service allowlist instead of a
/// wildcard `mach-lookup`.
pub fn sandbox_profile(spec: &SandboxSpec) -> String {
    let mut profile = String::from(
        "(version 1)\n(deny default (with message \"forge-sbx\"))\n(allow process-exec)\n(allow process-fork)\n(allow process-info* (target same-sandbox))\n(allow signal (target same-sandbox))\n(allow mach-priv-task-port (target same-sandbox))\n(allow user-preference-read)\n(allow sysctl-read)\n(allow mach-lookup\n  (global-name \"com.apple.audio.systemsoundserver\")\n  (global-name \"com.apple.distributed_notifications@Uv3\")\n  (global-name \"com.apple.FontObjectsServer\")\n  (global-name \"com.apple.fonts\")\n  (global-name \"com.apple.logd\")\n  (global-name \"com.apple.lsd.mapdb\")\n  (global-name \"com.apple.PowerManagement.control\")\n  (global-name \"com.apple.system.logger\")\n  (global-name \"com.apple.system.notification_center\")\n  (global-name \"com.apple.system.opendirectoryd.libinfo\")\n  (global-name \"com.apple.system.opendirectoryd.membership\")\n  (global-name \"com.apple.bsd.dirhelper\")\n  (global-name \"com.apple.securityd.xpc\")\n  (global-name \"com.apple.coreservices.launchservicesd\")\n)\n",
    );
    if spec.allow_network {
        profile.push_str("(allow network*)\n(allow mach-lookup (global-name \"com.apple.trustd.agent\"))\n");
    }
    // Metadata (directory traversal/getcwd/realpath) is broadly readable, while
    // file contents are restricted to the explicit roots below. `/dev` is
    // intentionally not a subpath: only the standard character devices are
    // readable.
    profile.push_str("(allow file-read-metadata)\n");
    profile.push_str(&format!(
        "(allow file-read-data (literal \"/\") (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/random\") (literal \"/dev/urandom\") (literal \"/dev/tty\"){})\n",
        subpath_clause(&effective_read_roots(spec))
    ));
    profile.push_str(&format!(
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\"){})\n",
        subpath_clause(&spec.writable_roots)
    ));
    profile
}

/// True when this host can run Seatbelt-sandboxed commands.
pub fn sandbox_available() -> bool {
    cfg!(target_os = "macos") && Path::new(SANDBOX_EXEC).is_file()
}

/// Quick health check that spawns a trivial sandboxed process. Intended for
/// `forge doctor`, Lab preflight and shift-left startup checks.
pub fn sandbox_preflight() -> Result<String, SandboxError> {
    #[cfg(target_os = "macos")]
    {
        if !Path::new(SANDBOX_EXEC).is_file() {
            return Err(SandboxError::Unsupported);
        }
        let profile = sandbox_profile(&SandboxSpec::new(Vec::new()));
        let output = std::process::Command::new(SANDBOX_EXEC)
            .args(["-p", &profile, "--", "/usr/bin/true"])
            .output()
            .map_err(|e| SandboxError::Preflight(e.to_string()))?;
        if output.status.success() {
            Ok(format!("macOS Seatbelt ({SANDBOX_EXEC})"))
        } else {
            Err(SandboxError::Preflight(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(SandboxError::Unsupported)
    }
}

/// Wrap `program`/`args` in the macOS Seatbelt sandbox. Returns the program to
/// spawn and its arguments; callers should execute the result instead of the
/// original.
pub fn wrap_command(
    program: &str,
    args: &[String],
    spec: &SandboxSpec,
) -> Result<(String, Vec<String>), SandboxError> {
    #[cfg(target_os = "macos")]
    {
        if !Path::new(SANDBOX_EXEC).is_file() {
            return Err(SandboxError::Unsupported);
        }
        let mut effective = spec.clone();
        let program_path = Path::new(program);
        if program_path.is_absolute() {
            if let Some(parent) = program_path.parent() {
                if !parent.as_os_str().is_empty() {
                    effective.readable_roots.push(parent.to_path_buf());
                }
            }
        }
        let profile = sandbox_profile(&effective);
        let mut wrapped = vec!["-p".to_string(), profile, "--".to_string(), program.to_string()];
        wrapped.extend(args.iter().cloned());
        Ok((SANDBOX_EXEC.to_string(), wrapped))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (program, args, spec);
        Err(SandboxError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-sandbox-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn profile_limits_reads_and_writes_and_network_policy() {
        let writable = PathBuf::from("/tmp/some-slot");
        let spec = SandboxSpec::new(vec![writable.clone()])
            .add_readable_root("/tmp/some-toolchain");
        let profile = sandbox_profile(&spec);
        assert!(profile.contains("(deny default (with message \"forge-sbx\"))"));
        assert!(profile.contains("(allow process-fork)"));
        assert!(profile.contains("(allow process-info* (target same-sandbox))"));
        assert!(profile.contains("(global-name \"com.apple.system.logger\")"));
        assert!(!profile.contains("(allow process*)"));
        assert!(!profile.contains("(allow mach-lookup)\n"));
        assert!(!profile.contains("(subpath \"/dev\")"));
        assert!(profile.contains("(literal \"/dev/null\")"));
        assert!(profile.contains("(subpath \"/tmp/some-slot\")"));
        assert!(profile.contains("(subpath \"/tmp/some-toolchain\")"));
        assert!(profile.contains("(allow file-write*"));
        assert!(profile.contains("(allow file-read-metadata)"));
        assert!(profile.contains("(allow file-read-data (literal \"/\")"));
        assert!(!profile.contains("(allow file-read*)"));
        assert!(!profile.contains("(allow network*"));
        let profile = sandbox_profile(&spec.clone().allow_network(true));
        assert!(profile.contains("(allow network*)"));
        // User secret directories are never in the default readable set.
        let defaults = default_system_read_roots();
        assert!(!defaults.iter().any(|p| p.ends_with(".ssh") || p.ends_with(".aws")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn preflight_succeeds_on_macos() {
        let status = sandbox_preflight().unwrap();
        assert!(status.contains("Seatbelt"));
        assert!(sandbox_available());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrap_command_blocks_writes_outside_roots_and_reads_of_secrets() {
        let root = temp_dir("write");
        let sibling_dir = temp_dir("secret");
        let outside = sibling_dir.join("private.txt");
        std::fs::write(&outside, "top-secret").unwrap();
        let spec = SandboxSpec::new(vec![root.clone()]);
        let (program, args) = wrap_command(
            "/bin/sh",
            &[
                "-c".into(),
                format!(
                    "echo inside > '{inside}' && ! echo outside > '{outside}' 2>/dev/null && ! cat '{outside}' >/dev/null 2>&1",
                    inside = root.join("ok.txt").display(),
                    outside = outside.display()
                ),
            ],
            &spec,
        )
        .unwrap();
        let output = std::process::Command::new(program).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(root.join("ok.txt").exists());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(sibling_dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrap_command_denies_network_by_default() {
        let root = temp_dir("network");
        let spec = SandboxSpec::new(vec![root.clone()]);
        let script = "out=$(python3 -c 'import socket; socket.create_connection((\"1.1.1.1\", 80), 2)' 2>&1) || true; printf '%s' \"$out\" | grep -q 'Operation not permitted'";
        let (program, args) = wrap_command("/bin/sh", &["-c".into(), script.into()], &spec).unwrap();
        let output = std::process::Command::new(program).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "network should be denied; stdout: {} stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
