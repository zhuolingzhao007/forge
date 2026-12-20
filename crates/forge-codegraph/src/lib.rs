//! Lightweight local CodeGraph provider (Forge 2.0 Batch 05 / section 26).
//!
//! It scans the workspace source tree on demand and extracts syntax-level symbols,
//! references, consumers, tests and impact neighborhoods. It implements the
//! `CodeGraphProvider` boundary so external providers (codegraph MCP, tree-sitter,
//! LSP, SCIP) can be substituted without changing the tool gateway contract.
//! Incremental indexing and semantic call resolution are intentionally out of
//! scope for this local provider.

use forge_domain::ForgeError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod edit;
mod overlay;
pub use edit::{replace_symbol_body_text, symbol_body_range};
pub use overlay::{
    ApiChange, GraphFileSnapshot, GraphFragment, GraphOverlay, InvalidatedConsumer,
};

const MAX_FILES: usize = 5000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_DEFINITION_LINES: usize = 80;
const MAX_REFERENCES: usize = 60;

const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", ".nsh", ".forge", ".ref", ".build", ".swiftpm",
    "DerivedData", "__pycache__", ".venv", "venv", ".pytest_cache", ".mypy_cache", ".gradle",
    ".dart_tool", ".next", ".nuxt", "Pods", ".cache", ".codegraph",
];

const BINARY_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "ico", "tiff", "tif", "heic", "mp3", "wav",
    "ogg", "flac", "mp4", "mov", "avi", "mkv", "webm", "pdf", "zip", "tar", "gz", "bz2", "xz",
    "7z", "rar", "jar", "bin", "dat", "class", "o", "a", "dylib", "so", "dll", "exe", "ttf",
    "otf", "woff", "woff2", "eot", "sqlite", "db", "lock",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphDescriptor {
    pub id: String,
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphCapabilities {
    pub symbols: bool,
    pub references: bool,
    pub callers: bool,
    pub tests: bool,
    pub impact: bool,
    pub incremental: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: u32,
    pub end_line: u32,
    pub signature: String,
    /// Line-independent identity (`path::kind::name`); survives insertions at the
    /// top of a file. File renames still change it (rename mapping deferred).
    #[serde(default)]
    pub stable_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphFreshness {
    Current,
    Updating,
    PartiallyStale,
    Stale,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QueryMetadata {
    #[serde(default)]
    pub source_snapshot: Option<String>,
    #[serde(default)]
    pub graph_revision: u64,
    #[serde(default)]
    pub providers: Vec<String>,
    pub freshness: GraphFreshness,
    #[serde(default)]
    pub incomplete_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EngineeringContextResult {
    pub metadata: QueryMetadata,
    #[serde(default)]
    pub results: Vec<GraphContext>,
    #[serde(default)]
    pub symbols_not_found: Vec<String>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EngineeringQuery {
    FindSymbol {
        query: String,
        #[serde(default)]
        limit: Option<usize>,
    },
    Definition {
        symbol: String,
    },
    References {
        symbol: String,
    },
    Impact {
        symbol: String,
        #[serde(default)]
        depth: Option<usize>,
    },
    RelatedTests {
        symbol: String,
    },
    Context {
        symbols: Vec<String>,
        #[serde(default)]
        include: Vec<String>,
        #[serde(default)]
        depth: Option<usize>,
        #[serde(default)]
        max_tokens: Option<usize>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum EngineeringQueryResult {
    Symbols {
        metadata: QueryMetadata,
        symbols: Vec<SymbolInfo>,
        truncated: bool,
    },
    Context {
        metadata: QueryMetadata,
        contexts: Vec<GraphContext>,
        missing: Vec<String>,
        truncated: bool,
    },
    References {
        metadata: QueryMetadata,
        symbol: SymbolInfo,
        consumers: Vec<ReferenceInfo>,
        truncated: bool,
    },
    Tests {
        metadata: QueryMetadata,
        symbol: SymbolInfo,
        tests: Vec<ReferenceInfo>,
        truncated: bool,
    },
    Impact {
        metadata: QueryMetadata,
        report: ImpactReport,
        truncated: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub struct ExploreRequest {
    pub symbols: Vec<String>,
    pub files: Vec<String>,
    pub include: Vec<String>,
    pub depth: usize,
    pub max_tokens: Option<usize>,
}

impl ExploreRequest {
    pub fn depth_or_default(&self) -> usize {
        if self.depth == 0 { 2 } else { self.depth }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReferenceInfo {
    pub path: String,
    pub line: u32,
    pub snippet: String,
    #[serde(default)]
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DependencyInfo {
    pub path: String,
    pub line: u32,
    pub snippet: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GraphContextRequest {
    pub symbol: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default = "default_depth")]
    pub depth: usize,
    #[serde(default)]
    pub max_tokens: Option<usize>,
}

fn default_depth() -> usize {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphContext {
    pub symbol: SymbolInfo,
    pub signature: String,
    pub definition: String,
    #[serde(default)]
    pub contracts: Vec<String>,
    #[serde(default)]
    pub related_symbols: Vec<String>,
    #[serde(default)]
    pub consumers: Vec<ReferenceInfo>,
    #[serde(default)]
    pub dependencies: Vec<DependencyInfo>,
    #[serde(default)]
    pub tests: Vec<ReferenceInfo>,
    pub freshness: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImpactedFile {
    pub path: String,
    pub distance: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImpactReport {
    pub symbol: SymbolInfo,
    pub affected_files: Vec<ImpactedFile>,
    #[serde(default)]
    pub tests: Vec<String>,
    pub total_files: usize,
    pub truncated: bool,
    pub freshness: String,
}

pub trait CodeGraphProvider: Send + Sync {
    fn descriptor(&self) -> GraphDescriptor;
    fn capabilities(&self) -> GraphCapabilities;
    fn search(&self, root: &Path, query: &str, limit: usize) -> Result<Vec<SymbolInfo>, ForgeError>;
    fn context(&self, root: &Path, request: &GraphContextRequest) -> Result<GraphContext, ForgeError>;
    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError>;
    /// Symbols defined in a single file (optional provider capability; default
    /// returns an empty list so older/external providers remain compatible).
    fn symbols_in_file(&self, _root: &Path, _path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        Ok(Vec::new())
    }
}

#[derive(Debug, Clone)]
struct SourceFile {
    path: String, // relative, forward slashes
    lang: &'static str,
    lines: Vec<String>,
}

#[derive(Default)]
pub struct LocalCodeGraphProvider;

impl LocalCodeGraphProvider {
    pub fn new() -> Self {
        Self
    }
}

fn language_for(path: &Path) -> Option<&'static str> {
    Some(match path.extension().and_then(|e| e.to_str())?.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "go" => "go",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" => "java",
        "c" | "h" | "cc" | "cpp" | "hpp" | "m" | "mm" => "c",
        "rb" => "ruby",
        "php" => "php",
        "sh" | "bash" | "zsh" => "shell",
        _ => return None,
    })
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    if out.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= MAX_FILES {
            return;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == ".DS_Store" || name.starts_with("._") {
            continue;
        }
        if path.is_dir() {
            if SKIP_DIRS.contains(&name) || name.starts_with("._") {
                continue;
            }
            walk(root, &path, out);
        } else if let Ok(meta) = path.metadata() {
            if !meta.is_file() || meta.len() > MAX_FILE_BYTES || meta.len() == 0 {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if BINARY_EXTS.contains(&ext.as_str()) {
                continue;
            }
            if language_for(&path).is_some() {
                out.push(path);
            }
        }
    }
}

fn load_files(root: &Path) -> Result<Vec<SourceFile>, ForgeError> {
    let mut paths = Vec::new();
    walk(root, root, &mut paths);
    let mut files = Vec::new();
    for path in paths {
        let Some(lang) = language_for(&path) else { continue };
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let lines = text.lines().map(|l| l.to_string()).collect::<Vec<_>>();
        files.push(SourceFile { path: rel, lang, lines });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn strip_modifiers<'a>(lang: &str, line: &'a str) -> &'a str {
    let mut rest = line.trim();
    if lang == "rust" {
        loop {
            let mut changed = false;
            for prefix in [
                "pub(crate) ", "pub(super) ", "pub ", "async ", "unsafe ", "extern ", "export ",
                "default ", "static ", "const ",
            ] {
                if let Some(r) = rest.strip_prefix(prefix) {
                    rest = r.trim_start();
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    } else if matches!(lang, "typescript" | "javascript") {
        loop {
            let mut changed = false;
            for prefix in ["export ", "default ", "async ", "declare ", "public ", "private ", "protected ", "readonly "] {
                if let Some(r) = rest.strip_prefix(prefix) {
                    rest = r.trim_start();
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    rest
}

fn symbol_from_line(lang: &str, line: &str) -> Option<(String, String)> {
    let rest = strip_modifiers(lang, line);
    let patterns: &[(&str, &str)] = match lang {
        "rust" => &[
            ("fn ", "function"), ("struct ", "struct"), ("enum ", "enum"), ("trait ", "trait"),
            ("impl ", "impl"), ("mod ", "module"), ("type ", "type"), ("const ", "const"),
            ("static ", "static"), ("macro_rules! ", "macro"),
        ],
        "typescript" | "javascript" => &[
            ("function ", "function"), ("class ", "class"), ("interface ", "interface"),
            ("type ", "type"), ("enum ", "enum"), ("const ", "const"), ("let ", "const"),
            ("namespace ", "module"), ("abstract class ", "class"),
        ],
        "python" => &[("async def ", "function"), ("def ", "function"), ("class ", "class")],
        "go" => &[("func ", "function"), ("type ", "type"), ("var ", "const"), ("const ", "const")],
        "swift" => &[
            ("func ", "function"), ("class ", "class"), ("struct ", "struct"), ("enum ", "enum"),
            ("protocol ", "protocol"), ("actor ", "class"), ("extension ", "extension"),
        ],
        "kotlin" | "java" => &[
            ("fun ", "function"), ("class ", "class"), ("interface ", "interface"),
            ("object ", "object"), ("enum ", "enum"), ("record ", "class"),
        ],
        "c" => &[("struct ", "struct"), ("enum ", "enum"), ("typedef ", "type")],
        "ruby" => &[("def ", "function"), ("class ", "class"), ("module ", "module")],
        "php" => &[("function ", "function"), ("class ", "class"), ("interface ", "interface"), ("trait ", "trait")],
        _ => &[],
    };
    for (prefix, kind) in patterns {
        let Some(after) = rest.strip_prefix(prefix) else { continue };
        let after = after.trim_start();
        let name: String = if *kind == "impl" {
            // `impl Foo` / `impl Trait for Foo` -> Foo
            let target = after.split(" for ").last().unwrap_or(after);
            let segment = target
                .trim_start()
                .trim_start_matches('&')
                .trim_start_matches("mut ")
                .trim_start_matches("dyn ");
            let raw: String = segment
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':' || *c == '$')
                .collect();
            raw.rsplit("::").next().unwrap_or(&raw).trim_start_matches('&').to_string()
        } else {
            after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                .collect()
        };
        if !name.is_empty() {
            return Some((name, (*kind).to_string()));
        }
    }
    None
}

fn python_block_end(lines: &[String], start: usize) -> usize {
    let base_indent = lines[start].chars().take_while(|c| *c == ' ' || *c == '\t').count();
    let mut last = start;
    for (idx, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        if indent <= base_indent {
            break;
        }
        last = idx;
    }
    last
}

fn brace_block_end(lines: &[String], start: usize) -> usize {
    let mut depth = 0i32;
    let mut saw_open = false;
    let mut last = start;
    for (idx, line) in lines.iter().enumerate().skip(start) {
        for ch in line.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    saw_open = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        last = idx;
        if saw_open && depth <= 0 {
            break;
        }
        if idx > start + 400 {
            break;
        }
    }
    if !saw_open {
        // Function/type declaration without an immediate body (trait method, arrow type, etc.)
        return (start + 1).min(lines.len().saturating_sub(1));
    }
    last
}

fn extract_symbols(file: &SourceFile) -> Vec<SymbolInfo> {
    let mut symbols = Vec::new();
    for (idx, line) in file.lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('*')
            || trimmed.starts_with("#[")
            || (matches!(file.lang, "python" | "shell") && trimmed.starts_with('#'))
        {
            continue;
        }
        let Some((name, kind)) = symbol_from_line(file.lang, line) else { continue };
        let end = match file.lang {
            "python" => python_block_end(&file.lines, idx),
            _ => brace_block_end(&file.lines, idx),
        };
        let stable_key = format!("{}::{}::{}", file.path, kind, name);
        symbols.push(SymbolInfo {
            name,
            kind,
            path: file.path.clone(),
            line: (idx + 1) as u32,
            end_line: (end + 1) as u32,
            signature: trimmed.chars().take(240).collect(),
            stable_key,
        });
    }
    symbols
}

fn all_symbols(files: &[SourceFile]) -> Vec<SymbolInfo> {
    let mut out = Vec::new();
    for file in files {
        out.extend(extract_symbols(file));
    }
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.name.cmp(&b.name)));
    out
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn contains_identifier(line: &str, symbol: &str) -> bool {
    if symbol.is_empty() {
        return false;
    }
    let bytes = line.as_bytes();
    let sym_bytes = symbol.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = line[start..].find(symbol) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_ident_char(line[..abs].chars().last().unwrap_or(' '));
        let after_idx = abs + symbol.len();
        let after_ok = after_idx >= line.len()
            || !is_ident_char(line[after_idx..].chars().next().unwrap_or(' '));
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
        if start >= bytes.len() || !line.is_char_boundary(start) {
            // advance to next char boundary
            let mut s = start;
            while s < bytes.len() && !line.is_char_boundary(s) {
                s += 1;
            }
            start = s;
        }
        if start >= line.len() || line.len() < sym_bytes.len() {
            break;
        }
    }
    false
}

fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    lower.contains("/tests/")
        || lower.contains("/__tests__/")
        || lower.contains(".test.")
        || lower.contains(".spec.")
        || file.starts_with("test_")
        || file.ends_with("_test.rs")
        || file.ends_with("_test.go")
        || file.ends_with("tests.swift")
        || file.ends_with("test.swift")
        || file.ends_with("test.tsx")
        || file.ends_with("test.ts")
}

fn find_references(
    files: &[SourceFile],
    symbol: &str,
    definition_locations: &HashSet<(String, u32)>,
    relation: &str,
) -> (Vec<ReferenceInfo>, Vec<String>, usize) {
    let mut refs = Vec::new();
    let mut tests = Vec::new();
    let mut total = 0usize;
    for file in files {
        for (idx, line) in file.lines.iter().enumerate() {
            let line_no = (idx + 1) as u32;
            if definition_locations.contains(&(file.path.clone(), line_no)) && (line.contains("fn ")
                || line.contains("function ")
                || line.contains("func ")
                || line.contains("class ")
                || line.contains("struct ")
                || line.contains("def ")
                || line.contains("type ")
                || line.contains("interface "))
            {
                continue;
            }
            if !contains_identifier(line, symbol) {
                continue;
            }
            total += 1;
            let trimmed = line.trim();
            let is_def_self = definition_locations.contains(&(file.path.clone(), line_no));
            let snippet: String = trimmed.chars().take(200).collect();
            let rel = if is_def_self { "definition".to_string() } else if line.contains(&format!("{symbol}(")) || line.contains(&format!("{symbol} (")) { "call".to_string() } else { relation.to_string() };
            if is_test_path(&file.path) {
                if !tests.contains(&file.path) {
                    tests.push(file.path.clone());
                }
            } else if refs.len() < MAX_REFERENCES {
                refs.push(ReferenceInfo { path: file.path.clone(), line: line_no, snippet, relation: rel });
            }
        }
    }
    (refs, tests, total)
}

fn find_dependencies(files: &[SourceFile], target_file: &str, related: &[String]) -> Vec<DependencyInfo> {
    let stem = Path::new(target_file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let mut out = Vec::new();
    for file in files {
        if file.path == target_file {
            continue;
        }
        for (idx, line) in file.lines.iter().enumerate() {
            let trimmed = line.trim();
            let is_import = trimmed.starts_with("use ")
                || trimmed.starts_with("import ")
                || trimmed.starts_with("from ")
                || trimmed.starts_with("#include")
                || trimmed.contains("require(")
                || trimmed.contains("require (")
                || trimmed.starts_with("@testable import");
            if !is_import {
                continue;
            }
            let mentions = (!stem.is_empty() && trimmed.contains(&stem))
                || related.iter().any(|sym| contains_identifier(trimmed, sym));
            if mentions {
                out.push(DependencyInfo {
                    path: file.path.clone(),
                    line: (idx + 1) as u32,
                    snippet: trimmed.chars().take(200).collect(),
                });
                if out.len() >= 30 {
                    return out;
                }
            }
        }
    }
    out
}

fn definition_excerpt(file: &SourceFile, symbol: &SymbolInfo) -> String {
    let start = symbol.line.saturating_sub(1) as usize;
    let end = (symbol.end_line as usize)
        .min(start + MAX_DEFINITION_LINES)
        .min(file.lines.len());
    if start >= file.lines.len() {
        return String::new();
    }
    file.lines[start..end].join("\n")
}

impl LocalCodeGraphProvider {
    fn files_and_symbols(&self, root: &Path) -> Result<(Vec<SourceFile>, Vec<SymbolInfo>), ForgeError> {
        let files = load_files(root)?;
        let symbols = all_symbols(&files);
        Ok((files, symbols))
    }

    fn select_symbol(&self, symbols: &[SymbolInfo], name: &str) -> Option<SymbolInfo> {
        symbols
            .iter()
            .find(|s| s.name == name)
            .or_else(|| symbols.iter().find(|s| s.name.eq_ignore_ascii_case(name)))
            .cloned()
    }
}

impl CodeGraphProvider for LocalCodeGraphProvider {
    fn descriptor(&self) -> GraphDescriptor {
        GraphDescriptor {
            id: "local".into(),
            name: "Local syntax-level CodeGraph".into(),
            version: "1.0.0".into(),
        }
    }

    fn capabilities(&self) -> GraphCapabilities {
        GraphCapabilities {
            symbols: true,
            references: true,
            callers: true,
            tests: true,
            impact: true,
            incremental: false,
        }
    }

    fn search(&self, root: &Path, query: &str, limit: usize) -> Result<Vec<SymbolInfo>, ForgeError> {
        let (_files, symbols) = self.files_and_symbols(root)?;
        let q = query.trim();
        let mut matches: Vec<SymbolInfo> = symbols
            .into_iter()
            .filter(|s| s.name == q || s.name.to_ascii_lowercase().contains(&q.to_ascii_lowercase()))
            .collect();
        matches.sort_by(|a, b| {
            (a.name != q)
                .cmp(&(b.name != q))
                .then_with(|| a.path.cmp(&b.path))
                .then(a.line.cmp(&b.line))
        });
        matches.truncate(limit.clamp(1, 100));
        Ok(matches)
    }

    fn context(&self, root: &Path, request: &GraphContextRequest) -> Result<GraphContext, ForgeError> {
        let (files, symbols) = self.files_and_symbols(root)?;
        let symbol = self
            .select_symbol(&symbols, request.symbol.trim())
            .ok_or_else(|| ForgeError::InvalidInput(format!("symbol not found: {}", request.symbol)))?;
        let file = files
            .iter()
            .find(|f| f.path == symbol.path)
            .ok_or_else(|| ForgeError::InvalidInput(format!("source file not found for symbol: {}", symbol.name)))?;
        let definition_locations: HashSet<(String, u32)> = symbols
            .iter()
            .filter(|s| s.name == symbol.name)
            .map(|s| (s.path.clone(), s.line))
            .collect();
        let (mut consumers, tests, _total) = find_references(&files, &symbol.name, &definition_locations, "reference");
        consumers.sort_by(|a, b| a.relation.cmp(&b.relation).then_with(|| a.path.cmp(&b.path)).then(a.line.cmp(&b.line)));
        let mut tests_sorted = tests.clone();
        tests_sorted.sort();
        let tests_refs: Vec<ReferenceInfo> = {
            let mut out = Vec::new();
            for path in &tests_sorted {
                if let Some(test_file) = files.iter().find(|f| &f.path == path) {
                    for (idx, line) in test_file.lines.iter().enumerate() {
                        if contains_identifier(line, &symbol.name) {
                            out.push(ReferenceInfo {
                                path: path.clone(),
                                line: (idx + 1) as u32,
                                snippet: line.trim().chars().take(200).collect(),
                                relation: "test".into(),
                            });
                            if out.len() >= 20 {
                                break;
                            }
                        }
                    }
                }
                if out.len() >= 20 {
                    break;
                }
            }
            out
        };
        let mut related: Vec<String> = symbols
            .iter()
            .filter(|s| s.path == symbol.path && s.name != symbol.name)
            .map(|s| s.name.clone())
            .collect();
        related.sort();
        related.dedup();
        related.truncate(12);
        let dependencies = find_dependencies(&files, &symbol.path, &related);
        let mut definition = definition_excerpt(file, &symbol);
        let mut truncated = false;
        if let Some(max_tokens) = request.max_tokens {
            let max_chars = max_tokens.saturating_mul(4).max(400);
            if definition.chars().count() > max_chars {
                definition = definition.chars().take(max_chars).collect();
                definition.push_str("\n…(definition truncated to max_tokens)");
                truncated = true;
            }
            if consumers.len() > 20 {
                consumers.truncate(20);
                truncated = true;
            }
        }
        Ok(GraphContext {
            signature: symbol.signature.clone(),
            symbol,
            definition,
            contracts: Vec::new(),
            related_symbols: related,
            consumers,
            dependencies,
            tests: tests_refs,
            freshness: "current".into(),
            truncated,
        })
    }

    fn impact(&self, root: &Path, symbol_name: &str, depth: usize) -> Result<ImpactReport, ForgeError> {
        let (files, symbols) = self.files_and_symbols(root)?;
        let seed = self
            .select_symbol(&symbols, symbol_name.trim())
            .ok_or_else(|| ForgeError::InvalidInput(format!("symbol not found: {symbol_name}")))?;
        let depth = depth.clamp(1, 4);
        let mut affected: BTreeMap<String, (usize, String)> = BTreeMap::new();
        let mut test_paths: BTreeSet<String> = BTreeSet::new();
        let mut frontier_symbols: Vec<String> = vec![seed.name.clone()];
        let mut frontier_files: Vec<String> = vec![seed.path.clone()];
        let mut visited_symbols: HashSet<String> = HashSet::new();
        let mut truncated = false;
        for distance in 1..=depth {
            if frontier_symbols.is_empty() || affected.len() >= 100 {
                truncated |= affected.len() >= 100;
                break;
            }
            let def_locations: HashSet<(String, u32)> = symbols
                .iter()
                .filter(|s| frontier_symbols.contains(&s.name))
                .map(|s| (s.path.clone(), s.line))
                .collect();
            let mut next_symbols: Vec<String> = Vec::new();
            let mut next_files: Vec<String> = Vec::new();
            for sym in &frontier_symbols {
                let (refs, tests, _) = find_references(&files, sym, &def_locations, "reference");
                for path in tests {
                    test_paths.insert(path);
                }
                for r in refs {
                    let entry = affected.entry(r.path.clone()).or_insert((distance, format!("references {sym}")));
                    if distance < entry.0 {
                        *entry = (distance, format!("references {sym}"));
                    }
                    if !frontier_files.contains(&r.path) && !next_files.contains(&r.path) {
                        next_files.push(r.path.clone());
                    }
                    for defined in symbols.iter().filter(|s| s.path == r.path) {
                        if !visited_symbols.contains(&defined.name) && !frontier_symbols.contains(&defined.name) {
                            if !next_symbols.contains(&defined.name) {
                                next_symbols.push(defined.name.clone());
                            }
                        }
                    }
                }
            }
            visited_symbols.extend(frontier_symbols.drain(..));
            frontier_symbols = next_symbols;
            frontier_files = next_files;
            if frontier_symbols.len() > 200 {
                frontier_symbols.truncate(200);
                truncated = true;
            }
        }
        let mut affected_files: Vec<ImpactedFile> = affected
            .into_iter()
            .map(|(path, (distance, reason))| ImpactedFile { path, distance, reason })
            .collect();
        affected_files.sort_by(|a, b| a.distance.cmp(&b.distance).then_with(|| a.path.cmp(&b.path)));
        let total_files = affected_files.len();
        if affected_files.len() > 100 {
            affected_files.truncate(100);
            truncated = true;
        }
        let mut tests: Vec<String> = test_paths.into_iter().collect();
        tests.sort();
        Ok(ImpactReport {
            symbol: seed,
            affected_files,
            tests,
            total_files,
            truncated,
            freshness: "current".into(),
        })
    }

    fn symbols_in_file(&self, root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        let files = load_files(root)?;
        let wanted = path.replace('\\', "/");
        let file = files
            .iter()
            .find(|f| f.path == wanted)
            .ok_or_else(|| ForgeError::InvalidInput(format!("file not found: {path}")))?;
        Ok(extract_symbols(file))
    }
}

/// High-level engineering graph queries built on a `CodeGraphProvider`.
pub struct EngineeringGraphService {
    provider: Arc<dyn CodeGraphProvider>,
}

impl EngineeringGraphService {
    pub fn new(provider: Arc<dyn CodeGraphProvider>) -> Self {
        Self { provider }
    }

    pub fn local() -> Self {
        Self::new(Arc::new(LocalCodeGraphProvider::new()))
    }

    pub fn provider(&self) -> &Arc<dyn CodeGraphProvider> {
        &self.provider
    }

    pub fn metadata(&self) -> QueryMetadata {
        let descriptor = self.provider.descriptor();
        let mut incomplete_reasons = Vec::new();
        if descriptor.id == "local" {
            incomplete_reasons.push(
                "local provider: syntax-level symbols and identifier references only; no compiler/LSP call resolution".to_string(),
            );
        }
        QueryMetadata {
            source_snapshot: None,
            graph_revision: 0,
            providers: vec![descriptor.id],
            freshness: GraphFreshness::Current,
            incomplete_reasons,
        }
    }

    /// Assemble bounded context for multiple symbols in one call. Unknown
    /// symbols are reported in `symbols_not_found` instead of failing the whole
    /// request.
    pub fn context(
        &self,
        root: &Path,
        symbols: &[String],
        depth: usize,
        max_tokens: Option<usize>,
    ) -> Result<EngineeringContextResult, ForgeError> {
        let wanted: Vec<String> = symbols
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if wanted.is_empty() {
            return Err(ForgeError::InvalidInput("engineering.context requires at least one symbol or file".into()));
        }
        let per_symbol_budget = max_tokens.map(|tokens| (tokens / wanted.len().max(1)).max(200));
        let mut results = Vec::new();
        let mut symbols_not_found = Vec::new();
        let mut truncated = false;
        for symbol in &wanted {
            let request = GraphContextRequest {
                symbol: symbol.clone(),
                include: Vec::new(),
                depth: depth.clamp(1, 4),
                max_tokens: per_symbol_budget,
            };
            match self.provider.context(root, &request) {
                Ok(ctx) => {
                    truncated |= ctx.truncated;
                    results.push(ctx);
                }
                Err(err) if err.to_string().contains("symbol not found") => {
                    symbols_not_found.push(symbol.clone());
                }
                Err(err) => return Err(err),
            }
        }
        Ok(EngineeringContextResult {
            metadata: self.metadata(),
            results,
            symbols_not_found,
            truncated,
        })
    }

    pub fn explore(&self, root: &Path, request: &ExploreRequest) -> Result<EngineeringContextResult, ForgeError> {
        let mut symbols: Vec<String> = Vec::new();
        for symbol in &request.symbols {
            let symbol = symbol.trim();
            if !symbol.is_empty() && !symbols.iter().any(|s| s == symbol) {
                symbols.push(symbol.to_string());
            }
        }
        for file in &request.files {
            let found = self.provider.symbols_in_file(root, file.trim())?;
            for symbol in found.into_iter().take(3) {
                if !symbols.iter().any(|s| s == &symbol.name) {
                    symbols.push(symbol.name);
                }
            }
        }
        self.context(root, &symbols, request.depth_or_default(), request.max_tokens)
    }

    pub fn query(&self, root: &Path, query: &EngineeringQuery) -> Result<EngineeringQueryResult, ForgeError> {
        match query {
            EngineeringQuery::FindSymbol { query, limit } => {
                let limit = limit.unwrap_or(20).clamp(1, 100);
                let symbols = self.provider.search(root, query, limit + 1)?;
                let truncated = symbols.len() > limit;
                let symbols = symbols.into_iter().take(limit).collect();
                Ok(EngineeringQueryResult::Symbols { metadata: self.metadata(), symbols, truncated })
            }
            EngineeringQuery::Definition { symbol } => {
                let ctx = self.provider.context(
                    root,
                    &GraphContextRequest { symbol: symbol.clone(), include: vec![], depth: 1, max_tokens: None },
                )?;
                let truncated = ctx.truncated;
                Ok(EngineeringQueryResult::Context {
                    metadata: self.metadata(),
                    contexts: vec![ctx],
                    missing: vec![],
                    truncated,
                })
            }
            EngineeringQuery::References { symbol } => {
                let ctx = self.provider.context(
                    root,
                    &GraphContextRequest { symbol: symbol.clone(), include: vec![], depth: 1, max_tokens: None },
                )?;
                let truncated = ctx.truncated;
                Ok(EngineeringQueryResult::References {
                    metadata: self.metadata(),
                    symbol: ctx.symbol,
                    consumers: ctx.consumers,
                    truncated,
                })
            }
            EngineeringQuery::RelatedTests { symbol } => {
                let ctx = self.provider.context(
                    root,
                    &GraphContextRequest { symbol: symbol.clone(), include: vec![], depth: 1, max_tokens: None },
                )?;
                let truncated = ctx.truncated;
                Ok(EngineeringQueryResult::Tests {
                    metadata: self.metadata(),
                    symbol: ctx.symbol,
                    tests: ctx.tests,
                    truncated,
                })
            }
            EngineeringQuery::Impact { symbol, depth } => {
                let report = self.provider.impact(root, symbol, depth.unwrap_or(2).clamp(1, 4))?;
                let truncated = report.truncated;
                Ok(EngineeringQueryResult::Impact { metadata: self.metadata(), report, truncated })
            }
            EngineeringQuery::Context { symbols, depth, max_tokens, .. } => {
                let result = self.context(root, symbols, depth.unwrap_or(2), *max_tokens)?;
                Ok(EngineeringQueryResult::Context {
                    metadata: result.metadata,
                    contexts: result.results,
                    missing: result.symbols_not_found,
                    truncated: result.truncated,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-codegraph-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn context_and_impact_find_definition_consumers_and_tests() {
        let root = temp_root("context");
        write(
            &root,
            "src/orders.ts",
            "export function OrdersSheet(props: Props) {\n  return render(props);\n}\n\nexport function loadOrders() {\n  return [];\n}\n",
        );
        write(
            &root,
            "src/screen.ts",
            "import { OrdersSheet } from './orders';\n\nexport function Screen() {\n  return OrdersSheet({});\n}\n",
        );
        write(
            &root,
            "src/orders.test.ts",
            "import { OrdersSheet } from './orders';\ntest('renders', () => {\n  OrdersSheet({});\n});\n",
        );
        let provider = LocalCodeGraphProvider::new();
        let found = provider.search(&root, "Orders", 10).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "OrdersSheet");
        assert_eq!(found[0].kind, "function");

        let context = provider
            .context(
                &root,
                &GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 2, max_tokens: None },
            )
            .unwrap();
        assert!(context.definition.contains("return render(props);"));
        assert!(context.signature.contains("OrdersSheet"));
        assert!(context.consumers.iter().any(|r| r.path == "src/screen.ts"));
        assert!(context.tests.iter().any(|r| r.path == "src/orders.test.ts"));
        assert!(context.related_symbols.contains(&"loadOrders".to_string()));

        let impact = provider.impact(&root, "OrdersSheet", 2).unwrap();
        assert!(impact.affected_files.iter().any(|f| f.path == "src/screen.ts" && f.distance == 1));
        assert!(impact.tests.contains(&"src/orders.test.ts".to_string()));

        let missing = provider
            .context(&root, &GraphContextRequest { symbol: "NoSuchSymbol".into(), include: vec![], depth: 1, max_tokens: None })
            .unwrap_err();
        assert!(missing.to_string().contains("symbol not found"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn multiline_block_and_max_tokens_truncation_are_bounded() {
        let root = temp_root("blocks");
        let body = (0..120)
            .map(|i| format!("    let value_{i} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        write(
            &root,
            "src/lib.rs",
            &format!("pub fn big() {{\n{body}\n}}\n\nfn caller() {{\n    big();\n}}\n"),
        );
        let provider = LocalCodeGraphProvider::new();
        let context = provider
            .context(
                &root,
                &GraphContextRequest { symbol: "big".into(), include: vec![], depth: 1, max_tokens: Some(50) },
            )
            .unwrap();
        assert!(context.symbol.end_line >= 122);
        assert!(context.truncated);
        assert!(context.definition.chars().count() < 500);
        assert!(context.consumers.iter().any(|r| r.path == "src/lib.rs" && r.snippet.contains("big()")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn provider_descriptor_and_capabilities_are_explicit() {
        let provider = LocalCodeGraphProvider::new();
        assert_eq!(provider.descriptor().id, "local");
        let caps = provider.capabilities();
        assert!(caps.symbols && caps.references && caps.impact && caps.tests);
        assert!(!caps.incremental, "local provider must not claim incremental indexing");
    }
}

#[cfg(test)]
mod service_tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-codegraph-svc-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn engineering_context_aggregates_symbols_and_reports_missing_and_metadata() {
        let root = temp_root("ctx");
        write(&root, "src/orders.ts", "export function OrdersSheet() {\n  return 1;\n}\n");
        write(&root, "src/screen.ts", "import { OrdersSheet } from './orders';\nexport function Screen() {\n  return OrdersSheet();\n}\n");
        let service = EngineeringGraphService::local();
        let result = service
            .context(&root, &["OrdersSheet".into(), "MissingThing".into()], 2, Some(400))
            .unwrap();
        assert_eq!(result.results.len(), 1);
        assert_eq!(result.results[0].symbol.name, "OrdersSheet");
        assert_eq!(result.symbols_not_found, vec!["MissingThing".to_string()]);
        assert_eq!(result.metadata.providers, vec!["local".to_string()]);
        assert_eq!(result.metadata.freshness, GraphFreshness::Current);
        assert!(!result.metadata.incomplete_reasons.is_empty());
        // stable_key is line-independent
        assert_eq!(result.results[0].symbol.stable_key, "src/orders.ts::function::OrdersSheet");

        let queries = [
            EngineeringQuery::FindSymbol { query: "Orders".into(), limit: Some(10) },
            EngineeringQuery::Definition { symbol: "OrdersSheet".into() },
            EngineeringQuery::References { symbol: "OrdersSheet".into() },
            EngineeringQuery::RelatedTests { symbol: "OrdersSheet".into() },
            EngineeringQuery::Impact { symbol: "OrdersSheet".into(), depth: Some(1) },
            EngineeringQuery::Context { symbols: vec!["OrdersSheet".into()], include: vec![], depth: Some(1), max_tokens: Some(600) },
        ];
        for query in queries {
            let result = service.query(&root, &query).unwrap();
            let json = serde_json::to_string(&result).unwrap();
            assert!(json.contains("\"freshness\":\"current\""), "{json}");
            assert!(json.contains("\"providers\":[\"local\"]"), "{json}");
        }
        let refs = service.query(&root, &EngineeringQuery::References { symbol: "OrdersSheet".into() }).unwrap();
        match refs {
            EngineeringQueryResult::References { consumers, .. } => {
                assert!(consumers.iter().any(|r| r.path == "src/screen.ts"));
            }
            other => panic!("unexpected {other:?}"),
        }

        let explore = service
            .explore(
                &root,
                &ExploreRequest { files: vec!["src/orders.ts".into()], symbols: vec![], include: vec![], depth: 1, max_tokens: Some(500) },
            )
            .unwrap();
        assert!(explore.results.iter().any(|c| c.symbol.name == "OrdersSheet"));
        let _ = std::fs::remove_dir_all(root);
    }
}
