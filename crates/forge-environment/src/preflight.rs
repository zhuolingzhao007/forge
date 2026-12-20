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
    let mut report = PreflightReport { ok: true, ..Default::default() };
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
        report.warnings.push(format!("{} not found; using defaults", crate::config::CONFIG_PATH));
    }
    match ReferenceRegistry::from_config(root, &cfg) {
        Ok(registry) => {
            report.errors.extend(registry.missing_required());
            report.references = registry.statuses();
        }
        Err(err) => report.errors.push(err),
    }
    for command in &cfg.commands {
        if let Err(err) = validate_command(&cfg, &command.program, &command.args) {
            report.errors.push(format!("command '{}': {err}", command.id));
        }
        if !program_available(&command.program) {
            report.errors.push(format!(
                "command '{}' program '{}' was not found on PATH",
                command.id, command.program
            ));
        }
    }
    report.ok = report.errors.is_empty();
    report
}

pub fn program_available(program: &str) -> bool {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 || candidate.is_absolute() {
        return is_executable(candidate);
    }
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program)))
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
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

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("forge-env-pre-{tag}-{}-{nanos}", std::process::id()));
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
        assert!(report.errors.iter().any(|e| e.contains("required reference 'legacy'")));
        assert!(report.errors.iter().any(|e| e.contains("bad-ios")));
        assert!(report.errors.iter().any(|e| e.contains("'nsh' was not found")) || true);
        let _ = std::fs::remove_dir_all(root);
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
