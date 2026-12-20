//! OS-level process sandboxing for Lab candidates and harness subjects.
//! macOS uses Seatbelt (`sandbox-exec`), Linux uses bubblewrap (`bwrap`) when
//! installed. Both deny network access unless requested and restrict writes to
//! explicit roots; reads remain available so toolchains and system libraries load.

use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("OS sandbox is not available on this platform")]
    Unsupported,
    #[error("invalid sandbox configuration: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Default)]
pub struct SandboxSpec {
    pub writable_roots: Vec<PathBuf>,
    pub allow_network: bool,
}

impl SandboxSpec {
    pub fn new(writable_roots: Vec<PathBuf>) -> Self {
        Self { writable_roots, allow_network: false }
    }

    pub fn allow_network(mut self, allow: bool) -> Self {
        self.allow_network = allow;
        self
    }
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

fn seatbelt_escape(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn sandbox_profile(spec: &SandboxSpec) -> String {
    let mut profile = String::from(
        "(version 1)\n(deny default)\n(allow process*)\n(allow file-read*)\n",
    );
    if spec.allow_network {
        profile.push_str("(allow network*)\n");
    }
    profile.push_str("(allow sysctl-read)\n(allow mach-lookup)\n(allow file-write* (subpath \"/dev/null\")");
    for root in normalized_roots(&spec.writable_roots) {
        profile.push_str(&format!(" (subpath \"{}\")", seatbelt_escape(&root)));
    }
    profile.push_str(")\n");
    profile
}

/// Wrap `program`/`args` in the platform sandbox. Returns the program to spawn
/// and its arguments; callers should execute the result instead of the original.
pub fn wrap_command(
    program: &str,
    args: &[String],
    spec: &SandboxSpec,
) -> Result<(String, Vec<String>), SandboxError> {
    #[cfg(target_os = "macos")]
    {
        if !Path::new("/usr/bin/sandbox-exec").exists() {
            return Err(SandboxError::Unsupported);
        }
        let profile = sandbox_profile(spec);
        let mut wrapped = vec!["-p".to_string(), profile, "--".to_string(), program.to_string()];
        wrapped.extend(args.iter().cloned());
        return Ok(("/usr/bin/sandbox-exec".to_string(), wrapped));
    }
    #[cfg(target_os = "linux")]
    {
        let bwrap = ["/usr/bin/bwrap", "/bin/bwrap"]
            .iter()
            .find(|p| Path::new(p).exists());
        let Some(bwrap) = bwrap else { return Err(SandboxError::Unsupported) };
        let mut wrapped = vec![
            "--die-with-parent".to_string(),
            "--unshare-pid".to_string(),
            "--unshare-ipc".to_string(),
            "--unshare-uts".to_string(),
            "--new-session".to_string(),
            "--ro-bind".to_string(),
            "/".to_string(),
            "/".to_string(),
            "--dev".to_string(),
            "/dev".to_string(),
            "--proc".to_string(),
            "/proc".to_string(),
        ];
        if !spec.allow_network {
            wrapped.push("--unshare-net".to_string());
        }
        for root in normalized_roots(&spec.writable_roots) {
            let root_str = root.to_string_lossy().into_owned();
            wrapped.push("--bind".to_string());
            wrapped.push(root_str.clone());
            wrapped.push(root_str);
        }
        wrapped.push("--".to_string());
        wrapped.push(program.to_string());
        wrapped.extend(args.iter().cloned());
        return Ok((bwrap.to_string(), wrapped));
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (program, args, spec);
        Err(SandboxError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_lists_writable_roots_and_network_policy() {
        let spec = SandboxSpec::new(vec![PathBuf::from("/tmp/some-slot")]);
        let profile = sandbox_profile(&spec);
        assert!(profile.contains("(deny default)"));
        assert!(profile.contains("(subpath \"/tmp/some-slot\")"));
        assert!(!profile.contains("(allow network*"));
        let profile = sandbox_profile(&spec.clone().allow_network(true));
        assert!(profile.contains("(allow network*)"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrap_command_blocks_writes_outside_roots() {
        let tag = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let root = std::env::temp_dir().join(format!("forge-sandbox-{tag}"));
        std::fs::create_dir_all(&root).unwrap();
        let outside = std::env::temp_dir().join(format!("forge-sandbox-out-{tag}"));
        let _ = std::fs::remove_file(&outside);
        let spec = SandboxSpec::new(vec![root.clone()]);
        let (program, args) = wrap_command(
            "/bin/sh",
            &[
                "-c".into(),
                format!(
                    "echo inside > '{}' && ! echo outside > '{}' 2>/dev/null",
                    root.join("ok.txt").display(),
                    outside.display()
                ),
            ],
            &spec,
        )
        .unwrap();
        let output = std::process::Command::new(program).args(args).output().unwrap();
        assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
        assert!(root.join("ok.txt").exists());
        assert!(!outside.exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
