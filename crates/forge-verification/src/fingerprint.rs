use crate::{VerificationCheck, VerificationPlan};
use std::path::{Path, PathBuf};

pub(crate) fn project_fingerprint_with_state(state_fp: &str, plan: &VerificationPlan) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(plan.revision.as_bytes());
    hasher.update(plan.level.as_str().as_bytes());
    hasher.update(state_fp.as_bytes());
    hasher.finalize().to_hex().to_string()
}

pub(crate) fn check_cache_key(check: &VerificationCheck, state_fp: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(serde_json::to_string(check).unwrap_or_default().as_bytes());
    hasher.update(state_fp.as_bytes());
    format!("check:{}", hasher.finalize().to_hex())
}

pub(crate) fn workspace_state_hash(root: &Path) -> String {
    let mut hasher = blake3::Hasher::new();
    // Without HEAD, repeated edits to a staged file have identical porcelain status.
    let head = git_output(root, &["rev-parse", "--is-inside-work-tree"])
        .filter(|out| String::from_utf8_lossy(out).trim() == "true")
        .and_then(|_| git_output(root, &["rev-parse", "--verify", "HEAD"]));
    if let Some(head) = head {
        hasher.update(b"git\0");
        hasher.update(b"head\0");
        hasher.update(&head);
        if let Some(diff) = git_output(root, &["diff", "HEAD"]) {
            hasher.update(b"diff\0");
            hasher.update(&diff);
        }
        if let Some(status) = git_output(root, &["status", "--porcelain"]) {
            hasher.update(b"status\0");
            hasher.update(&status);
        }
        if let Some(list) = git_output(root, &["ls-files", "--others", "--exclude-standard", "-z"]) {
            let mut files: Vec<Vec<u8>> = list
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_vec())
                .collect();
            files.sort();
            for file in files {
                hasher.update(b"untracked\0");
                hasher.update(&file);
                let path = root.join(String::from_utf8_lossy(&file).as_ref());
                if path.is_symlink() {
                    if let Ok(link) = path.read_link() { hasher.update(link.as_os_str().as_encoded_bytes()); }
                } else if let Ok(bytes) = std::fs::read(&path) {
                    hasher.update(&bytes);
                }
            }
        }
    } else {
        hasher.update(b"tree\0");
        hash_workspace_tree(&mut hasher, root, root);
    }
    if let Ok(config) = std::fs::read(root.join(".agent/project.toml")) {
        hasher.update(&config);
    }
    hasher.finalize().to_hex().to_string()
}

pub(crate) fn detected_sccache() -> Option<&'static str> {
    static SCCACHE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    SCCACHE
        .get_or_init(|| {
            if std::env::var_os("FORGE_DISABLE_SCCACHE").is_some() {
                return None;
            }
            for candidate in ["sccache", "/opt/homebrew/bin/sccache", "/usr/local/bin/sccache"] {
                if let Ok(out) = std::process::Command::new(candidate)
                    .arg("--version")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                {
                    if out.success() {
                        return Some(candidate.to_string());
                    }
                }
            }
            None
        })
        .as_deref()
}

/// Maps `changed` file paths to 1..=3 Cargo workspace member crate names when the root is a
/// Cargo workspace and no root manifest/lockfile was edited. Returns `None` to fall back to
/// full-workspace verification when scope is broad or ambiguous.
pub(crate) fn affected_cargo_workspace_crates(root: &Path, changed: &[String]) -> Option<Vec<String>> {
    if changed.is_empty() {
        return None;
    }
    let root_toml = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    if !root_toml.contains("[workspace]") {
        return None;
    }
    let mut crates = std::collections::BTreeSet::new();
    for raw in changed {
        let rel = raw.trim().trim_start_matches("./");
        if rel.is_empty() || rel == "Cargo.toml" || rel == "Cargo.lock" {
            return None;
        }
        // Only scope when every changed file belongs to a workspace member crate.
        let mut dir = root.join(rel);
        if dir.is_file() || !dir.is_dir() {
            dir = dir.parent()?.to_path_buf();
        }
        let mut found = None;
        while dir.starts_with(root) && dir != root {
            let candidate = dir.join("Cargo.toml");
            if candidate.is_file() {
                if let Ok(text) = std::fs::read_to_string(&candidate) {
                    if let Ok(val) = toml::from_str::<toml::Value>(&text) {
                        if let Some(name) = val
                            .get("package")
                            .and_then(|p| p.get("name"))
                            .and_then(|n| n.as_str())
                        {
                            found = Some(name.to_string());
                            break;
                        }
                    }
                }
            }
            if !dir.pop() {
                break;
            }
        }
        let pkg = found?;
        crates.insert(pkg);
        if crates.len() > 3 {
            return None;
        }
    }
    if crates.is_empty() {
        None
    } else {
        Some(crates.into_iter().collect())
    }
}

/// Drops redundant `cargo check` when `cargo test` is already planned for the exact same
/// working directory and `-p` package selector (`cargo test` already type-checks).
pub(crate) fn deduplicate_subsumed_cargo_checks(checks: &mut Vec<VerificationCheck>) {
    let test_targets: Vec<(String, Vec<String>)> = checks
        .iter()
        .filter(|c| c.program == "cargo" && c.args.first().map(String::as_str) == Some("test"))
        .map(|c| (c.cwd.clone(), c.args[1..].to_vec()))
        .collect();
    if test_targets.is_empty() {
        return;
    }
    checks.retain(|c| {
        if c.program == "cargo" && c.args.first().map(String::as_str) == Some("check") {
            let rest = &c.args[1..];
            !test_targets.iter().any(|(cwd, t_rest)| cwd == &c.cwd && t_rest.as_slice() == rest)
        } else {
            true
        }
    });
}

pub(crate) fn git_output(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| output.stdout)
}

pub(crate) fn hash_workspace_tree(hasher: &mut blake3::Hasher, root: &Path, dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_symlink() {
            hasher.update(path.as_os_str().as_encoded_bytes());
            if let Ok(link) = path.read_link() { hasher.update(link.as_os_str().as_encoded_bytes()); }
        } else if path.is_dir() {
            if matches!(
                name,
                ".git" | "node_modules" | "target" | "dist" | ".forge" | ".nsh" | ".codegraph" | ".build" | "DerivedData" | ".venv" | ".cache"
            ) {
                continue;
            }
            hash_workspace_tree(hasher, root, &path);
        } else if let Ok(rel) = path.strip_prefix(root) {
            hasher.update(rel.to_string_lossy().as_bytes());
            if let Ok(bytes) = std::fs::read(&path) {
                hasher.update(&bytes);
            }
        }
    }
}
