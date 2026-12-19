use forge_domain::now_millis;
use forge_store::{ComponentRecord, IndexedFileRecord, Storage, SymbolRecord};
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

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            walk(root, &path, out);
        } else if let Ok(meta) = path.metadata() {
            if meta.len() <= MAX_FILE_BYTES {
                out.push(path);
            }
        }
    }
    let _ = root;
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

fn parse_cargo_components(root: &Path) -> Vec<ComponentRecord> {
    let mut components = Vec::new();
    let mut members: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(root.join("Cargo.toml")) {
        if let Ok(value) = toml::from_str::<toml::Value>(&text) {
            if let Some(pkg) = value.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()) {
                components.push(ComponentRecord {
                    project_id: String::new(), id: pkg.to_string(), name: pkg.to_string(), root: ".".into(),
                    language: Some("rust".into()), manifest: Some("Cargo.toml".into()),
                });
            }
            if let Some(ws) = value.get("workspace").and_then(|w| w.get("members")).and_then(|m| m.as_array()) {
                for m in ws {
                    if let Some(s) = m.as_str() {
                        members.push(s.to_string());
                    }
                }
            }
        }
    }
    for member in members {
        for dir in expand_member(root, &member) {
            let manifest = dir.join("Cargo.toml");
            let name = std::fs::read_to_string(&manifest)
                .ok()
                .and_then(|t| toml::from_str::<toml::Value>(&t).ok())
                .and_then(|v| v.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let rel = dir.strip_prefix(root).unwrap_or(&dir).to_string_lossy().replace('\\', "/");
            components.push(ComponentRecord {
                project_id: String::new(), id: name.clone(), name, root: if rel.is_empty() { ".".into() } else { rel },
                language: Some("rust".into()), manifest: Some("Cargo.toml".into()),
            });
        }
    }
    components
}

fn expand_member(root: &Path, member: &str) -> Vec<PathBuf> {
    if !member.contains('*') {
        let p = root.join(member);
        return if p.is_dir() { vec![p] } else { Vec::new() };
    }
    let prefix = member.split('*').next().unwrap_or("").trim_end_matches('/');
    let base = root.join(prefix);
    let mut dirs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&base) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                dirs.push(entry.path());
            }
        }
    }
    dirs.sort();
    dirs
}

fn parse_npm_components(root: &Path) -> Vec<ComponentRecord> {
    let mut components = Vec::new();
    let Ok(text) = std::fs::read_to_string(root.join("package.json")) else { return components };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return components };
    if let Some(name) = value.get("name").and_then(|n| n.as_str()) {
        components.push(ComponentRecord {
            project_id: String::new(), id: name.to_string(), name: name.to_string(), root: ".".into(),
            language: Some("typescript".into()), manifest: Some("package.json".into()),
        });
    }
    let ws = value.get("workspaces");
    let patterns: Vec<String> = match ws {
        Some(serde_json::Value::Array(arr)) => arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
        Some(serde_json::Value::Object(obj)) => obj.get("packages").and_then(|p| p.as_array()).map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
        _ => Vec::new(),
    };
    for pattern in patterns {
        for dir in expand_member(root, &pattern) {
            if let Ok(pkg) = std::fs::read_to_string(dir.join("package.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&pkg) {
                    if let Some(name) = v.get("name").and_then(|n| n.as_str()) {
                        let rel = dir.strip_prefix(root).unwrap_or(&dir).to_string_lossy().replace('\\', "/");
                        components.push(ComponentRecord {
                            project_id: String::new(), id: name.to_string(), name: name.to_string(), root: rel,
                            language: Some("typescript".into()), manifest: Some("package.json".into()),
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
pub fn index_project(root: &Path, project_id: &str, storage: &Storage) -> Result<IndexReport, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    let existing: HashMap<String, IndexedFileRecord> = storage
        .list_indexed_files(project_id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|f| (f.relative_path.clone(), f))
        .collect();

    let mut components = parse_cargo_components(&root);
    components.extend(parse_npm_components(&root));
    if components.is_empty() {
        let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        components.push(ComponentRecord {
            project_id: String::new(), id: name.clone(), name, root: ".".into(), language: None, manifest: None,
        });
    }
    let mut seen_ids = HashSet::new();
    components.retain(|c| seen_ids.insert(c.id.clone()));
    for c in &mut components {
        c.project_id = project_id.to_string();
    }
    storage.replace_components(project_id, &components).map_err(|e| e.to_string())?;

    let mut report = IndexReport { generation: storage.index_generation(project_id).map_err(|e| e.to_string())? + 1, components: components.len(), ..Default::default() };
    let mut fingerprint = blake3::Hasher::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    for path in files {
        let rel = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        seen_paths.insert(rel.clone());
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let hash = blake3::hash(&bytes).to_hex().to_string();
        report.files_scanned += 1;
        fingerprint.update(rel.as_bytes());
        fingerprint.update(hash.as_bytes());
        if existing.get(&rel).map(|f| f.content_hash == hash).unwrap_or(false) {
            report.files_unchanged += 1;
            continue;
        }
        let lang = language_for(&path);
        let component = component_for(&rel, &components);
        storage
            .upsert_indexed_file(&IndexedFileRecord {
                project_id: project_id.to_string(),
                relative_path: rel.clone(),
                content_hash: hash,
                size_bytes: bytes.len() as i64,
                language: lang.map(|s| s.to_string()),
                component_id: component,
                indexed_at: now_millis(),
            })
            .map_err(|e| e.to_string())?;
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let symbols = extract_symbols(project_id, &rel, lang, text);
            report.symbols += symbols.len();
            storage.replace_symbols_for_path(project_id, &rel, &symbols).map_err(|e| e.to_string())?;
        } else {
            storage.replace_symbols_for_path(project_id, &rel, &[]).map_err(|e| e.to_string())?;
        }
        report.files_indexed += 1;
    }
    for old in existing.keys() {
        if !seen_paths.contains(old) {
            storage.remove_indexed_file(project_id, old).map_err(|e| e.to_string())?;
        }
    }
    let fp = fingerprint.finalize().to_hex().to_string();
    storage.set_index_meta(project_id, &root.to_string_lossy(), report.generation, &fp).map_err(|e| e.to_string())?;
    report.fingerprint = fp;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        std::fs::write(root.join("src/lib.rs"), "pub fn hello() {}\npub fn added() {}\n").unwrap();
        let second = index_project(&root, "p1", &storage).unwrap();
        assert_eq!(second.files_indexed, 1);
        assert_eq!(second.files_unchanged, 1);
        assert_eq!(storage.search_symbols("p1", "added", 10).unwrap().len(), 1);
        assert_eq!(storage.search_symbols("p1", "Thing", 10).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(root);
    }
}


/// Mark a file changed by an edit so the next index scan refreshes it promptly.
pub fn invalidate_path(storage: &Storage, root: &Path, relative_path: &str) -> Result<(), String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let root_str = root.to_string_lossy().into_owned();
    if let Some(project) = storage.find_project_by_root(&root_str).map_err(|e| e.to_string())? {
        storage.remove_indexed_file(project.id.as_str(), relative_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}
