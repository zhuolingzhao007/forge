use forge_domain::{
    now_millis, ComponentRecord, IndexUpdate, IndexedFileRecord, ProjectIndexStore, SymbolRecord,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IndexReport {
    pub generation: i64,
    pub files_scanned: usize,
    pub files_indexed: usize,
    pub files_unchanged: usize,
    pub symbols: usize,
    pub components: usize,
    pub fingerprint: String,
}

const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "dist", ".nsh", ".forge"];
const MAX_FILE_BYTES: u64 = 512 * 1024;

fn language_for(path: &Path) -> Option<&'static str> {
    Some(match path.extension().and_then(|e| e.to_str())? {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" => "javascript",
        "py" => "python",
        "go" => "go",
        "swift" => "swift",
        "kt" => "kotlin",
        "java" => "java",
        "toml" => "toml",
        "json" => "json",
        "md" => "markdown",
        _ => return None,
    })
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut paths = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            walk(&path, out)?;
        } else if meta.is_file() && meta.len() <= MAX_FILE_BYTES {
            out.push(path);
        }
    }
    Ok(())
}

/// Extract cheap syntax-level symbols; replaceable later by tree-sitter/LSP providers.
pub fn extract_symbols(project_id: &str, rel: &str, lang: Option<&str>, text: &str) -> Vec<SymbolRecord> {
    let mut out = Vec::new();
    let rust = lang == Some("rust");
    let ts = matches!(lang, Some("typescript") | Some("javascript"));
    let py = lang == Some("python");
    let go = lang == Some("go");
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('*') {
            continue;
        }
        let mut rest = line;
        if rust {
            for prefix in ["pub(crate) ", "pub ", "async ", "unsafe ", "export "] {
                if let Some(r) = rest.strip_prefix(prefix) {
                    rest = r;
                }
            }
        }
        if ts {
            for prefix in ["export ", "default ", "async "] {
                if let Some(r) = rest.strip_prefix(prefix) {
                    rest = r;
                }
            }
        }
        let mut found: Option<(&str, String)> = None;
        let patterns: &[(&str, &str)] = if rust {
            &[("fn ", "function"), ("struct ", "struct"), ("enum ", "enum"), ("trait ", "trait"), ("impl ", "impl"), ("mod ", "module"), ("const ", "const"), ("type ", "type")]
        } else if ts {
            &[("function ", "function"), ("class ", "class"), ("interface ", "interface"), ("type ", "type"), ("enum ", "enum"), ("const ", "const")]
        } else if py {
            &[("def ", "function"), ("class ", "class")]
        } else if go {
            &[("func ", "function"), ("type ", "type")]
        } else {
            &[]
        };
        for (prefix, kind) in patterns {
            if let Some(r) = rest.strip_prefix(prefix) {
                let name: String = r
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    found = Some((kind, name));
                }
                break;
            }
        }
        if let Some((kind, name)) = found {
            out.push(SymbolRecord {
                project_id: project_id.to_string(),
                path: rel.to_string(),
                line: (idx + 1) as i64,
                name,
                kind: kind.to_string(),
                container: None,
            });
        }
    }
    out
}

pub fn discover_components(root: &Path) -> Vec<ComponentRecord> {
    let Ok(root) = root.canonicalize() else {
        return Vec::new();
    };
    let mut components = parse_cargo_components(&root);
    components.extend(parse_npm_components(&root));
    let mut seen = HashSet::new();
    components.retain(|c| seen.insert((c.root.clone(), c.manifest.clone())));
    components
}

fn manifest_text(path: &Path) -> Option<String> {
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn parse_cargo_components(root: &Path) -> Vec<ComponentRecord> {
    let mut components = Vec::new();
    let mut members: Vec<String> = Vec::new();
    let mut excluded = HashSet::new();
    if let Some(text) = manifest_text(&root.join("Cargo.toml")) {
        if let Ok(value) = toml::from_str::<toml::Value>(&text) {
            if let Some(pkg) = value
                .get("package")
                .and_then(|p| p.get("name"))
                .and_then(|n| n.as_str())
            {
                components.push(ComponentRecord {
                    project_id: String::new(),
                    id: pkg.to_string(),
                    name: pkg.to_string(),
                    root: ".".into(),
                    language: Some("rust".into()),
                    manifest: Some("Cargo.toml".into()),
                });
            }
            if let Some(ws) = value
                .get("workspace")
                .and_then(|w| w.get("members"))
                .and_then(|m| m.as_array())
            {
                for m in ws {
                    if let Some(s) = m.as_str() {
                        members.push(s.to_string());
                    }
                }
            }
            if let Some(exclude) = value
                .get("workspace")
                .and_then(|w| w.get("exclude"))
                .and_then(|v| v.as_array())
            {
                for pattern in exclude.iter().filter_map(|v| v.as_str()) {
                    excluded.extend(expand_member(root, pattern));
                }
            }
        }
    }
    for member in members {
        for dir in expand_member(root, &member) {
            if excluded.contains(&dir) {
                continue;
            }
            let Some(text) = manifest_text(&dir.join("Cargo.toml")) else {
                continue;
            };
            let name = toml::from_str::<toml::Value>(&text)
                .ok()
                .and_then(|v| {
                    v.get("package")
                        .and_then(|p| p.get("name"))
                        .and_then(|n| n.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let rel = dir
                .strip_prefix(root)
                .unwrap_or(&dir)
                .to_string_lossy()
                .replace('\\', "/");
            components.push(ComponentRecord {
                project_id: String::new(),
                id: name.clone(),
                name,
                root: if rel.is_empty() { ".".into() } else { rel },
                language: Some("rust".into()),
                manifest: Some("Cargo.toml".into()),
            });
        }
    }
    components
}

fn expand_member(root: &Path, member: &str) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_owned()];
    for component in Path::new(member).components() {
        use std::path::Component;
        let part = match component {
            Component::CurDir => continue,
            Component::Normal(part) => part,
            _ => return Vec::new(),
        };
        let mut next = Vec::new();
        for dir in dirs {
            if part == "*" {
                if let Ok(entries) = std::fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                            next.push(entry.path());
                        }
                    }
                }
            } else {
                let path = dir.join(part);
                if path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                    next.push(path);
                }
            }
        }
        dirs = next;
    }
    dirs.sort();
    dirs
}

fn parse_npm_components(root: &Path) -> Vec<ComponentRecord> {
    let mut components = Vec::new();
    let Some(text) = manifest_text(&root.join("package.json")) else {
        return components;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return components;
    };
    if let Some(name) = value.get("name").and_then(|n| n.as_str()) {
        components.push(ComponentRecord {
            project_id: String::new(),
            id: name.to_string(),
            name: name.to_string(),
            root: ".".into(),
            language: Some("typescript".into()),
            manifest: Some("package.json".into()),
        });
    }
    let ws = value.get("workspaces");
    let patterns: Vec<String> = match ws {
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
        Some(serde_json::Value::Object(obj)) => obj
            .get("packages")
            .and_then(|p| p.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    for pattern in patterns {
        for dir in expand_member(root, &pattern) {
            if let Some(pkg) = manifest_text(&dir.join("package.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&pkg) {
                    if let Some(name) = v.get("name").and_then(|n| n.as_str()) {
                        let rel = dir
                            .strip_prefix(root)
                            .unwrap_or(&dir)
                            .to_string_lossy()
                            .replace('\\', "/");
                        let rel = if rel.is_empty() { ".".into() } else { rel };
                        components.push(ComponentRecord {
                            project_id: String::new(),
                            id: name.to_string(),
                            name: name.to_string(),
                            root: rel,
                            language: Some("typescript".into()),
                            manifest: Some("package.json".into()),
                        });
                    }
                }
            }
        }
    }
    components
}

fn component_for(rel: &str, components: &[ComponentRecord]) -> Option<String> {
    let mut best: Option<(&ComponentRecord, usize)> = None;
    for c in components {
        let root = c.root.trim_start_matches("./");
        if root == "." || root == "" {
            if best.map(|(_, len)| len == 0).unwrap_or(true) {
                best = Some((c, 0));
            }
        } else if rel.starts_with(&format!("{root}/")) || rel == root {
            let len = root.len();
            if best.map(|(_, l)| len > l).unwrap_or(true) {
                best = Some((c, len));
            }
        }
    }
    best.map(|(c, _)| c.id.clone())
}

/// Incremental scan: only files whose blake3 hash changed are re-indexed (symbols replaced per path).
pub fn index_project(
    root: &Path,
    project_id: &str,
    storage: &dyn ProjectIndexStore,
) -> Result<IndexReport, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let root_str = root.to_str().ok_or("project path is not valid UTF-8")?;
    let (generation, published) = storage
        .index_checkpoint(project_id, root_str)
        .map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    walk(&root, &mut files).map_err(|e| e.to_string())?;
    let mut existing: HashMap<String, IndexedFileRecord> = storage
        .list_indexed_files(project_id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|f| (f.relative_path.clone(), f))
        .collect();

    let mut components = discover_components(&root);
    if components.is_empty() {
        let name = root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        components.push(ComponentRecord {
            project_id: String::new(),
            id: name.clone(),
            name,
            root: ".".into(),
            language: None,
            manifest: None,
        });
    }
    let mut seen_ids = HashSet::new();
    components.retain(|c| seen_ids.insert(c.id.clone()));
    for c in &mut components {
        c.project_id = project_id.to_string();
    }
    let mut report = IndexReport {
        generation: generation + 1,
        components: components.len(),
        ..Default::default()
    };
    let mut fingerprint = blake3::Hasher::new();
    let mut changed = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let bytes = std::fs::read(&path).map_err(|e| format!("{rel}: {e}"))?;
        let hash = blake3::hash(&bytes).to_hex().to_string();
        report.files_scanned += 1;
        fingerprint.update(rel.as_bytes());
        fingerprint.update(hash.as_bytes());
        let component = component_for(&rel, &components);
        let old = existing.remove(&rel);
        if published && old.is_some_and(|f| f.content_hash == hash && f.component_id == component) {
            report.files_unchanged += 1;
            continue;
        }
        let lang = language_for(&path);
        let symbols = std::str::from_utf8(&bytes)
            .map(|text| extract_symbols(project_id, &rel, lang, text))
            .unwrap_or_default();
        report.symbols += symbols.len();
        let file = IndexedFileRecord {
            project_id: project_id.to_string(),
            relative_path: rel,
            content_hash: hash,
            size_bytes: bytes.len() as i64,
            language: lang.map(|s| s.to_string()),
            component_id: component,
            indexed_at: now_millis(),
        };
        changed.push((file, symbols));
        report.files_indexed += 1;
    }
    report.fingerprint = fingerprint.finalize().to_hex().to_string();
    storage
        .publish_index(&IndexUpdate {
            project_id: project_id.into(),
            root: root_str.into(),
            base_generation: generation,
            components,
            changed,
            removed: existing.into_keys().collect(),
            fingerprint: report.fingerprint.clone(),
        })
        .map_err(|e| e.to_string())?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::Storage;

    #[cfg(unix)]
    #[test]
    fn discovery_and_legacy_index_stay_inside_workspace() {
        use std::fs;
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("forge-members-{}", uuid::Uuid::new_v4()));
        let root = base.join("ws");
        for dir in [
            "crates/included",
            "crates/excluded",
            "modules/site",
            "modules/linked",
            "../outside",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers=['crates/*','../outside']\nexclude=['crates/excluded']",
        )
        .unwrap();
        for name in ["included", "excluded"] {
            fs::write(
                root.join(format!("crates/{name}/Cargo.toml")),
                format!("[package]\nname='{name}'"),
            )
            .unwrap();
        }
        fs::write(base.join("outside/Cargo.toml"), "[package]\nname='outside'").unwrap();
        fs::write(base.join("outside/leak.rs"), "fn outside() {}").unwrap();
        fs::write(base.join("outside/package.json"), r#"{"name":"outside"}"#).unwrap();
        fs::write(
            root.join("package.json"),
            r#"{"workspaces":["modules/*","../outside"]}"#,
        )
        .unwrap();
        fs::write(root.join("modules/site/package.json"), r#"{"name":"site"}"#).unwrap();
        symlink(base.join("outside"), root.join("crates/link")).unwrap();
        symlink(
            base.join("outside/package.json"),
            root.join("modules/linked/package.json"),
        )
        .unwrap();
        symlink(&root, root.join("loop")).unwrap();
        let components = discover_components(&root);
        assert_eq!(
            components.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["included", "site"]
        );
        let storage = Storage::open_in_memory().unwrap();
        index_project(&root, "p", &storage).unwrap();
        assert!(storage.search_symbols("p", "outside", 10).unwrap().is_empty());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn incremental_index_updates_only_changed_file_and_symbols() {
        let root = std::env::temp_dir().join(format!("forge-index-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn hello() {}\npub struct Thing;\n").unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let first = index_project(&root, "p1", &storage).unwrap();
        assert_eq!(first.files_indexed, 2);
        assert_eq!(first.components, 1);
        let symbols = storage.search_symbols("p1", "hello", 10).unwrap();
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].kind, "function");
        storage.replace_symbols_for_path("p1", "src/lib.rs", &[]).unwrap();
        let repaired = index_project(&root, "p1", &storage).unwrap();
        assert_eq!(repaired.files_indexed, 2);
        assert_eq!(storage.search_symbols("p1", "hello", 10).unwrap().len(), 1);
        std::fs::write(root.join("src/lib.rs"), "pub fn hello() {}\npub fn added() {}\n").unwrap();
        let second = index_project(&root, "p1", &storage).unwrap();
        assert_eq!(second.files_indexed, 1);
        assert_eq!(second.files_unchanged, 1);
        assert_eq!(storage.search_symbols("p1", "added", 10).unwrap().len(), 1);
        assert_eq!(storage.search_symbols("p1", "Thing", 10).unwrap().len(), 0);
        std::fs::remove_file(root.join("src/lib.rs")).unwrap();
        let third = index_project(&root, "p1", &storage).unwrap();
        assert_eq!(third.files_indexed, 0);
        assert_eq!(storage.list_indexed_files("p1").unwrap().len(), 1);
        assert!(storage.search_symbols("p1", "hello", 10).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}


/// Mark a file changed by an edit so the next index scan refreshes it promptly.
pub fn invalidate_path(
    storage: &dyn ProjectIndexStore,
    root: &Path,
    relative_path: &str,
) -> Result<(), String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let root_str = root.to_string_lossy().into_owned();
    if let Some(project) = storage.find_project_by_root(&root_str).map_err(|e| e.to_string())? {
        storage.remove_indexed_file(project.id.as_str(), relative_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}
