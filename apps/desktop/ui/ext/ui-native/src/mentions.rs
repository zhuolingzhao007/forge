//! `@file` / `@symbol` mention autocomplete and context injection, plus the
//! auto-generated repository map injected into chat/team prompts.

use crate::{files, project};
use crate::host_runtime::forge_for;
use forge_context::ContextItem;
use serde_json::{Value, json};
use std::path::Path;
use forge_codegraph::CodeGraphProvider;
use percent_encoding::percent_decode_str;
use std::collections::BTreeMap;
use forge_tools::workspace_files;

fn safe_rel(raw: &str) -> Option<String> {
    let rel = raw.trim().trim_start_matches("./").trim_end_matches('/');
    if rel.is_empty()
        || rel.contains('\0')
        || Path::new(rel).is_absolute()
        || rel.split('/').any(|c| c.is_empty() || c == "." || c == "..")
    {
        return None;
    }
    Some(rel.to_string())
}

fn read_capped(path: &Path, max_chars: usize) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(if text.chars().count() > max_chars {
        text.chars().take(max_chars).collect::<String>() + "\n…(truncated)"
    } else {
        text
    })
}

fn symbol_rank(name: &str, query: &str) -> u8 {
    if name == query {
        0
    } else if name.eq_ignore_ascii_case(query) {
        1
    } else if name.to_lowercase().starts_with(&query.to_lowercase()) {
        2
    } else {
        3
    }
}

/// `/mentions { workspace, query }` → candidate files and symbols for @ autocomplete.
pub(crate) fn mentions_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?;
    let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let forge = forge_for(data_dir)?;
    let root = files::project_root(&forge, workspace)?;
    let project = project::resolve(&forge, params.get("projectId").and_then(Value::as_str), Some(workspace))?;
    let graph = forge.workspace_graph(&project).map_err(|e|e.to_string())?;
    let needle = query.to_lowercase();
    let mut files: Vec<(u8, String)> = graph.workspace_files(&root).map_err(|e|e.to_string())?
        .into_iter()
        .filter(|path| !forge_tools::is_skipped_file(path))
        .filter_map(|path| {
            let lower = path.to_lowercase();
            if needle.is_empty() {
                return Some((if path.matches('/').count() <= 1 { 0 } else { 2 }, path));
            }
            let base = lower.rsplit('/').next().unwrap_or(&lower);
            if base.starts_with(&needle) {
                Some((0, path))
            } else if base.contains(&needle) {
                Some((1, path))
            } else if lower.contains(&needle) {
                Some((2, path))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.len().cmp(&b.1.len())).then_with(|| a.1.cmp(&b.1)));
    let file_list: Vec<Value> = files
        .into_iter()
        .take(8)
        .map(|(_, path)| json!({"path": path}))
        .collect();

    let mut symbols: Vec<Value> = Vec::new();
    if let Ok(found) = graph.search(&root, &query, 24) {
        let mut ranked = found;
        if !query.is_empty() {
            ranked.sort_by_key(|s| symbol_rank(&s.name, &query));
        }
        ranked.truncate(8);
        symbols = ranked
            .into_iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "path": s.path,
                    "line": s.line,
                    "kind": s.kind,
                    "signature": s.signature,
                })
            })
            .collect();
    }
    Ok(json!({"query": query, "files": file_list, "symbols": symbols}).to_string())
}

fn mention_tokens(prompt: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = prompt.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '@' {
            let start = i + 1;
            let mut j = start;
            while j < chars.len()
                && (chars[j].is_alphanumeric()
                    || matches!(chars[j], '_' | '-' | '.' | '/' | ':' | '#' | '%' | '$' | '!' | '~' | '*' | '\'' | '(' | ')'))
            {
                j += 1;
            }
            let mut end = j;
            while end > start && matches!(chars[end - 1], ',' | ';' | ':' | ')' | ']' | '}') {
                end -= 1;
            }
            let token: String = chars[start..end].iter().collect();
            if !token.is_empty() && !out.contains(&token) && out.len() < 8 {
                out.push(token);
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

fn symbol_snippet(root: &Path, path: &str, line: usize) -> Option<String> {
    let rel = safe_rel(path)?;
    let target = root.join(rel);
    if target.canonicalize().ok()? != target || target.metadata().ok()?.len() > 4 * 1024 * 1024 { return None; }
    let text = std::fs::read_to_string(target).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return None;
    }
    let idx = line.saturating_sub(1).min(lines.len() - 1);
    let start = idx.saturating_sub(2);
    let end = (idx + 12).min(lines.len());
    Some(lines[start..end].join("\n"))
}

/// Resolve `@file` and `@symbol` references in the prompt into one context item.
pub(crate) fn mention_items(graph: &dyn CodeGraphProvider, root: &Path, prompt: &str, priority: u32) -> Option<ContextItem> {
    let tokens = mention_tokens(prompt);
    if tokens.is_empty() {
        return None;
    }
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut sections: Vec<String> = Vec::new();
    for token in &tokens {
        if let Some((position, name)) = token.rsplit_once('#') {
            let selected = position.rsplit_once(':').and_then(|(raw, line)| {
                let path = safe_rel(&percent_decode_str(raw).decode_utf8().ok()?)?;
                let line: u32 = line.parse().ok()?;
                let found = graph.symbols_in_file(&root, &path).ok()?.into_iter()
                    .any(|s| s.path == path && s.line == line && s.name == name);
                if !found { return None; }
                let snippet = symbol_snippet(&root, &path, line as usize)?;
                Some(format!("Referenced symbol @{name} → {path}:{line}\n{snippet}"))
            });
            sections.push(selected.unwrap_or_else(|| format!("Referenced @{token}: symbol location changed, verify in this checkout")));
            continue;
        }
        let mut handled = false;
        let decoded = percent_decode_str(token).decode_utf8_lossy();
        if let Some(rel) = safe_rel(&decoded) {
            let target = root.join(&rel);
            if target.is_file() && target.canonicalize().is_ok_and(|p| p == target) && target.metadata().is_ok_and(|m|m.len() <= 4 * 1024 * 1024) {
                if let Some(text) = read_capped(&target, 4000) {
                    sections.push(format!("Referenced file @{rel}:\n{text}"));
                    handled = true;
                }
            }
        }
        if handled {
            continue;
        }
        if let Ok(mut symbols) = graph.search(&root, token, 6) {
            if !symbols.is_empty() {
                symbols.sort_by_key(|s| symbol_rank(&s.name, token));
                let sym = &symbols[0];
                if symbols.get(1).is_some_and(|s|symbol_rank(&s.name,token)==symbol_rank(&sym.name,token)) {
                    let locations: Vec<_> = symbols.iter().map(|s|format!("{}:{}#{}",s.path,s.line,s.name)).collect();
                    sections.push(format!("Ambiguous @{token}, verify definition: {}",locations.join(", ")));
                    continue;
                }
                let snippet = symbol_snippet(&root, &sym.path, sym.line as usize);
                let mut text = format!(
                    "Referenced symbol @{token} → {}:{} ({})",
                    sym.path, sym.line, sym.kind
                );
                if !sym.signature.trim().is_empty() {
                    text.push_str(&format!(" {}", sym.signature.trim()));
                }
                if let Some(snippet) = snippet {
                    text.push_str(&format!("\n{snippet}"));
                }
                sections.push(text);
                handled = true;
            }
        }
        if !handled {
            sections.push(format!("Referenced @{token} (not found as a file or symbol in this workspace)"));
        }
    }
    if sections.is_empty() {
        return None;
    }
    Some(ContextItem::new(
        "mentioned-references",
        "reference",
        sections.join("\n\n"),
        priority,
        0.95,
        true,
    ))
}

/// Compact auto-generated repository map: top-level dirs, child dirs and key files.
pub(crate) fn repository_map(root: &Path) -> Option<String> {
    let files = workspace_files(root, 3000);
    if files.is_empty() {
        return None;
    }
    let mut top: BTreeMap<String, usize> = BTreeMap::new();
    let mut children: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut top_files: Vec<String> = Vec::new();
    for path in &files {
        let mut parts = path.split('/');
        let first = parts.next().unwrap_or("");
        match parts.next() {
            None => top_files.push(path.clone()),
            Some(second) => {
                if parts.next().is_some() {
                    *children
                        .entry(first.to_string())
                        .or_default()
                        .entry(second.to_string())
                        .or_default() += 1;
                }
                *top.entry(first.to_string()).or_default() += 1;
            }
        }
    }
    let mut entries: Vec<(String, usize)> = top.into_iter().collect();
    entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut lines = vec![format!("Repository map (auto-generated, {} files):", files.len())];
    for (name, count) in entries.into_iter().take(8) {
        let mut kids: Vec<(String, usize)> = children
            .remove(&name)
            .map(|m| m.into_iter().collect())
            .unwrap_or_default();
        kids.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let kid_text = if kids.is_empty() {
            String::new()
        } else {
            let shown: Vec<String> = kids.into_iter().take(6).map(|(k, n)| format!("{k}({n})")).collect();
            format!(" — {}", shown.join(", "))
        };
        lines.push(format!("- {name}/ ({count} files){kid_text}"));
    }
    if !top_files.is_empty() {
        top_files.sort();
        top_files.truncate(12);
        lines.push(format!("Top-level files: {}", top_files.join(", ")));
    }
    let key = [
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "go.mod",
        "README.md",
        "CLAUDE.md",
        "AGENTS.md",
    ];
    let present: Vec<&str> = key.iter().copied().filter(|k| files.iter().any(|p| p == k)).collect();
    if !present.is_empty() {
        lines.push(format!("Key files: {}", present.join(", ")));
    }
    let mut text = lines.join("\n");
    if text.chars().count() > 1800 {
        text = text.chars().take(1800).collect::<String>() + "\n…";
    }
    Some(text)
}

pub(crate) fn repo_map_item(root: &Path, priority: u32) -> Option<ContextItem> {
    repository_map(root).map(|text| ContextItem::new("repository-map", "reference", text, priority, 0.8, false))
}

#[cfg(test)]
#[path = "mentions_tests.rs"]
mod tests;
