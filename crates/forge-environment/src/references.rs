//! Read-only reference sources declared in `.agent/project.toml` (`[[references]]`).
use crate::config::{load, safe_relative, ProjectConfig, ReferenceConfig};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReferenceStatus {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub required: bool,
    pub exists: bool,
}

#[derive(Debug, Clone)]
pub struct ReferenceRegistry {
    root: PathBuf,
    entries: Vec<ReferenceEntry>,
}

#[derive(Debug, Clone)]
struct ReferenceEntry {
    config: ReferenceConfig,
    resolved: PathBuf,
    exists: bool,
}

impl ReferenceRegistry {
    pub fn load(root: &Path) -> Result<Self, String> {
        let cfg = load(root)?;
        Self::from_config(root, &cfg)
    }

    pub fn from_config(root: &Path, cfg: &ProjectConfig) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let mut entries = Vec::new();
        for raw in &cfg.references {
            if raw.id.trim().is_empty() {
                return Err("[[references]] entry is missing an id".into());
            }
            if !raw.access.trim().is_empty() && raw.access != "read_only" && raw.access != "read-only" {
                return Err(format!("reference '{}' must use read_only access", raw.id));
            }
            let rel = safe_relative(&raw.path).map_err(|e| format!("reference '{}': {e}", raw.id))?;
            let candidate = root.join(&rel);
            let exists = candidate.exists();
            let resolved = candidate.canonicalize().unwrap_or(candidate);
            if !resolved.starts_with(&root) {
                return Err(format!("reference '{}' resolves outside the project root", raw.id));
            }
            entries.push(ReferenceEntry { config: raw.clone(), resolved, exists });
        }
        Ok(Self { root, entries })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn statuses(&self) -> Vec<ReferenceStatus> {
        self.entries
            .iter()
            .map(|e| ReferenceStatus {
                id: e.config.id.clone(),
                path: e.config.path.clone(),
                kind: e.config.kind.clone(),
                required: e.config.required,
                exists: e.exists,
            })
            .collect()
    }

    pub fn missing_required(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.config.required && !e.exists)
            .map(|e| format!("required reference '{}' is missing at {}", e.config.id, e.config.path))
            .collect()
    }

    pub fn resolve(&self, id: &str, relative: Option<&str>) -> Result<PathBuf, String> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.config.id == id)
            .ok_or_else(|| format!("unknown reference '{id}'"))?;
        if !entry.exists {
            return Err(format!("reference '{}' is not present at {}", id, entry.config.path));
        }
        let base = if entry.resolved.is_dir() { entry.resolved.clone() } else { entry.resolved.clone() };
        let Some(rel) = relative else {
            return Ok(base);
        };
        let rel = safe_relative(rel).map_err(|e| format!("reference path: {e}"))?;
        let candidate = base.join(rel);
        let resolved = candidate
            .canonicalize()
            .map_err(|e| format!("cannot resolve reference '{}' path: {e}", id))?;
        // Resolve the base after canonicalizing a single file reference's parent.
        let boundary = if base.is_dir() {
            base.canonicalize().unwrap_or(base)
        } else {
            base.parent().and_then(|p| p.canonicalize().ok()).unwrap_or_else(|| base.clone())
        };
        if !resolved.starts_with(&boundary) {
            return Err(format!("reference '{id}' path escapes its source"));
        }
        Ok(resolved)
    }

    /// True when `path` (absolute or project-relative) lies inside any declared reference.
    pub fn protects(&self, path: &Path) -> bool {
        let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.entries
            .iter()
            .any(|e| resolved == e.resolved || resolved.starts_with(&e.resolved))
    }
}

/// Make references available inside a worktree without copying ignored files: symlink
/// each declared source from the main project root when it does not already exist.
pub fn link_references(project_root: &Path, workspace_root: &Path, cfg: &ProjectConfig) -> Result<Vec<String>, String> {
    let registry = ReferenceRegistry::from_config(project_root, cfg)?;
    let mut linked = Vec::new();
    for entry in &registry.entries {
        if !entry.exists || entry.resolved == workspace_root {
            continue;
        }
        let rel = Path::new(&entry.config.path);
        let dst = workspace_root.join(rel);
        if dst.exists() || std::fs::symlink_metadata(&dst).is_ok() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("link reference '{}': {e}", entry.config.id))?;
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&entry.resolved, &dst)
                .map_err(|e| format!("link reference '{}' into workspace: {e}", entry.config.id))?;
        }
        #[cfg(not(unix))]
        {
            let _ = (&dst, &entry.resolved);
        }
        linked.push(entry.config.id.clone());
    }
    Ok(linked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-env-ref-{tag}-{}-{}", std::process::id(), uuid_like()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn uuid_like() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }

    #[test]
    fn resolves_reference_and_rejects_traversal() {
        let root = temp_root("resolve");
        fs::create_dir_all(root.join(".ref/legacy/src")).unwrap();
        fs::write(root.join(".ref/legacy/src/a.txt"), "hello").unwrap();
        fs::write(root.join(".agent.toml"), "").ok();
        fs::create_dir_all(root.join(".agent")).unwrap();
        fs::write(
            root.join(".agent/project.toml"),
            "[[references]]\nid = \"legacy\"\npath = \".ref/legacy\"\nkind = \"source\"\n",
        )
        .unwrap();
        let reg = ReferenceRegistry::load(&root).unwrap();
        let file = reg.resolve("legacy", Some("src/a.txt")).unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), "hello");
        assert!(reg.resolve("legacy", Some("../../outside")).is_err());
        assert!(reg.protects(&root.join(".ref/legacy/src/a.txt")));
        assert!(!reg.protects(&root.join("src/a.txt")));
        assert!(reg.missing_required().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_required_reference_is_reported() {
        let root = temp_root("missing");
        fs::create_dir_all(root.join(".agent")).unwrap();
        fs::write(
            root.join(".agent/project.toml"),
            "[[references]]\nid = \"legacy\"\npath = \".ref/missing\"\n",
        )
        .unwrap();
        let reg = ReferenceRegistry::load(&root).unwrap();
        assert_eq!(reg.missing_required().len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn links_references_into_worktree() {
        let root = temp_root("link");
        fs::create_dir_all(root.join(".ref/legacy")).unwrap();
        fs::write(root.join(".ref/legacy/a.txt"), "a").unwrap();
        let wt = root.join("wt");
        fs::create_dir_all(&wt).unwrap();
        let cfg: ProjectConfig = toml::from_str("[[references]]\nid=\"legacy\"\npath=\".ref/legacy\"\n").unwrap();
        let linked = link_references(&root, &wt, &cfg).unwrap();
        assert_eq!(linked, vec!["legacy"]);
        assert_eq!(fs::read_to_string(wt.join(".ref/legacy/a.txt")).unwrap(), "a");
        let _ = fs::remove_dir_all(root);
    }
}
