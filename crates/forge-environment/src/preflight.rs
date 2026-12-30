//! Project preflight: config validity, reference availability, command constraints,
//! and declared command programs before a run starts.
use crate::config::{load, validate_command, ProjectConfig};
use crate::references::{ReferenceRegistry, ReferenceStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PreflightReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub references: Vec<ReferenceStatus>,
    pub resources: BTreeMap<String, usize>,
    pub commands: usize,
}

pub fn preflight(root: &Path) -> PreflightReport {
    let mut report = PreflightReport {
        ok: true,
        ..Default::default()
    };
    let cfg = match load(root) {
        Ok(cfg) => cfg,
        Err(err) => {
            report.errors.push(err);
            report.ok = false;
            ProjectConfig::default()
        }
    };
    report.resources = cfg.resources.clone();
    report.commands = cfg.commands.len();
    if !root.join(crate::config::CONFIG_PATH).exists() {
        report.warnings.push(format!(
            "{} not found; using defaults",
            crate::config::CONFIG_PATH
        ));
    }
    match ReferenceRegistry::from_config(root, &cfg) {
        Ok(registry) => {
            report.errors.extend(registry.missing_required());
            report.references = registry.statuses();
        }
        Err(err) => report.errors.push(err),
    }
    let base = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    for command in &cfg.commands {
        if let Err(err) = validate_command(&cfg, &command.program, &command.args) {
            report
                .errors
                .push(format!("command '{}': {err}", command.id));
        }
        let cwd = crate::config::safe_relative(&command.cwd)
            .ok()
            .map(|dir| base.join(dir));
        let Some(cwd) =
            cwd.filter(|p| p.is_dir() && p.canonicalize().is_ok_and(|dir| dir.starts_with(&base)))
        else {
            report.errors.push(format!(
                "command '{}' has invalid working directory '{}'",
                command.id, command.cwd
            ));
            continue;
        };
        if !program_available_in(&cwd, &command.program) {
            report.errors.push(format!(
                "command '{}' program '{}' was not found on PATH",
                command.id, command.program
            ));
        }
    }
    report.ok = report.errors.is_empty();
    report
}

/// `PATH` for spawned tools. A Finder/Dock launch has no `~/.cargo/bin`; add it
/// so commands use the user's cargo ahead of any system-wide one.
pub fn tool_path() -> std::ffi::OsString {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    path_with_cargo(
        std::env::var_os("PATH").unwrap_or_default(),
        home.as_deref(),
    )
}

fn path_with_cargo(path: std::ffi::OsString, home: Option<&Path>) -> std::ffi::OsString {
    let Some(bin) = home
        .map(|h| h.join(".cargo/bin"))
        .filter(|bin| bin.join("cargo").is_file())
    else {
        return path;
    };
    let mut dirs: Vec<_> = std::env::split_paths(&path).collect();
    if dirs.contains(&bin) {
        return path;
    }
    dirs.insert(0, bin);
    std::env::join_paths(dirs).unwrap_or(path)
}

pub fn program_available(program: &str) -> bool {
    program_available_in(Path::new("."), program)
}

pub fn program_available_in(cwd: &Path, program: &str) -> bool {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 || candidate.is_absolute() {
        return is_executable(&cwd.join(candidate));
    }
    std::env::split_paths(&tool_path()).any(|dir| is_executable(&dir.join(program)))
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn cargo_bin_is_prepended_only_when_missing_and_present() {
        let home = temp_root("cargo-path");
        let system = std::ffi::OsString::from("/opt/homebrew/bin:/usr/bin");
        assert_eq!(path_with_cargo(system.clone(), Some(&home)), system);
        std::fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        std::fs::write(home.join(".cargo/bin/cargo"), "").unwrap();
        let added = path_with_cargo(system.clone(), Some(&home));
        assert_eq!(
            std::env::split_paths(&added).next(),
            Some(home.join(".cargo/bin"))
        );
        assert_eq!(path_with_cargo(added.clone(), Some(&home)), added);
        let _ = std::fs::remove_dir_all(home);
    }

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "forge-env-pre-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn preflight_reports_missing_required_reference_and_invalid_command() {
        let root = temp_root("bad");
        std::fs::create_dir_all(root.join(".agent")).unwrap();
        std::fs::write(
            root.join(".agent/project.toml"),
            r#"
[[commands]]
id = "ios"
capability = "test"
program = "sh"
args = ["-c", "true"]

[[commands]]
id = "bad-ios"
capability = "test"
program = "nsh"
args = ["test", "--target", "ios", "--width", "402"]

[[references]]
id = "legacy"
path = ".ref/missing"
"#,
        )
        .unwrap();
        let report = preflight(&root);
        assert!(!report.ok);
        assert!(report
            .errors
            .iter()
            .any(|e| e.contains("required reference 'legacy'")));
        assert!(report.errors.iter().any(|e| e.contains("bad-ios")));
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("'nsh' was not found"))
                || program_available("nsh")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn resolves_relative_programs_from_the_declared_working_directory() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("program");
        std::fs::create_dir(root.join(".agent")).unwrap();
        std::fs::create_dir(root.join("ui")).unwrap();
        let tool = root.join("ui/check");
        std::fs::write(&tool, "exit 1").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config = root.join(".agent/project.toml");
        let declaration = "[[commands]]\nid='ui'\nprogram='./check'\ncapability='test'\ncwd='ui'";
        std::fs::write(&config, declaration).unwrap();
        assert!(preflight(&root).ok);
        std::fs::write(&config, declaration.replace("cwd='ui'", "cwd='..'")).unwrap();
        assert!(preflight(&root).errors[0].contains("working directory"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn preflight_passes_for_minimal_valid_project() {
        let root = temp_root("good");
        std::fs::create_dir_all(root.join(".ref/legacy")).unwrap();
        std::fs::create_dir_all(root.join(".agent")).unwrap();
        std::fs::write(
            root.join(".agent/project.toml"),
            "[[references]]\nid=\"legacy\"\npath=\".ref/legacy\"\n[resources]\nnsh_test = 1\n",
        )
        .unwrap();
        let report = preflight(&root);
        assert!(report.ok, "{report:?}");
        assert_eq!(report.references.len(), 1);
        assert_eq!(report.resources.get("nsh_test"), Some(&1));
        let _ = std::fs::remove_dir_all(root);
    }
}
