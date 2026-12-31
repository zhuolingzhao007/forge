//! Offline node summary and package-name hints from manifests and READMEs (bounded, symlink-safe IO).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use forge_protocol::project::ProjectModule;

fn read_small_text(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    // symlink_metadata reports file_type().is_file() == false for symlinks: never follow them.
    if !meta.file_type().is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn readme_first_paragraph(abs_dir: &Path) -> Option<String> {
    for name in ["README.md", "README.zh-CN.md"] {
        let Some(text) = read_small_text(&abs_dir.join(name), 64 * 1024) else {
            continue;
        };
        let mut in_comment = false;
        for raw in text.lines() {
            let line = raw.trim();
            if in_comment {
                if line.contains("-->") {
                    in_comment = false;
                }
                continue;
            }
            if line.starts_with("<!--") {
                if !line.contains("-->") {
                    in_comment = true;
                }
                continue;
            }
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with('!')
                || line.starts_with("[!")
                || line.starts_with('<')
                || line.starts_with('>')
                || line.starts_with('|')
                || line.starts_with("---")
                || line.starts_with("***")
            {
                continue;
            }
            return Some(line.chars().take(160).collect());
        }
    }
    None
}

pub(super) fn collect_node_hints(
    root: &Path,
    files: &[String],
    modules: &[ProjectModule],
) -> (BTreeMap<String, (String, String)>, BTreeMap<String, String>) {
    let mut dirs = BTreeSet::new();
    for m in modules {
        dirs.insert(if m.path.is_empty() || m.path == "." {
            ".".to_string()
        } else {
            m.path.trim_matches('/').to_string()
        });
    }
    for f in files {
        let Some(name) = f.rsplit('/').next() else {
            continue;
        };
        if matches!(
            name,
            "Cargo.toml" | "package.json" | "README.md" | "README.zh-CN.md"
        ) {
            let parent = match f.rfind('/') {
                Some(idx) => f[..idx].to_string(),
                None => ".".to_string(),
            };
            if !parent.is_empty() {
                dirs.insert(parent);
            }
        }
    }

    let mut summaries = BTreeMap::new();
    let mut package_names = BTreeMap::new();
    for dir in dirs {
        let abs_dir: PathBuf = if dir == "." {
            root.to_path_buf()
        } else {
            root.join(&dir)
        };
        let mut description: Option<String> = None;
        if let Some(text) = read_small_text(&abs_dir.join("Cargo.toml"), 128 * 1024) {
            if let Ok(value) = toml::from_str::<toml::Value>(&text) {
                if let Some(pkg) = value.get("package") {
                    if let Some(name) = pkg.get("name").and_then(|n| n.as_str()) {
                        if !name.trim().is_empty() {
                            package_names.insert(dir.clone(), name.trim().to_string());
                        }
                    }
                    if let Some(desc) = pkg.get("description").and_then(|d| d.as_str()) {
                        if !desc.trim().is_empty() {
                            description = Some(desc.trim().chars().take(160).collect());
                        }
                    }
                }
            }
        } else if let Some(text) = read_small_text(&abs_dir.join("package.json"), 128 * 1024) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(name) = value.get("name").and_then(|n| n.as_str()) {
                    if !name.trim().is_empty() {
                        package_names.insert(dir.clone(), name.trim().to_string());
                    }
                }
                if let Some(desc) = value.get("description").and_then(|d| d.as_str()) {
                    if !desc.trim().is_empty() {
                        description = Some(desc.trim().chars().take(160).collect());
                    }
                }
            }
        }
        if let Some(desc) = description {
            summaries.insert(dir, (desc, "manifest".to_string()));
        } else if let Some(text) = readme_first_paragraph(&abs_dir) {
            summaries.insert(dir, (text, "readme".to_string()));
        }
    }
    (summaries, package_names)
}
