//! Local syntax-level queries, persistent project indexes and isolated workspace views.
//! References are inferred from identifiers and are not compiler-resolved calls.

use forge_domain::ForgeError;
pub use forge_protocol::graph::{GraphFreshness, QueryMetadata, SymbolInfo};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod edit;
mod indexed;
mod overlay;
mod source;
pub use edit::{replace_symbol_body_text, symbol_body_range};
pub use indexed::{GraphProgress, GraphStatus, IndexedCodeGraphProvider};
pub use overlay::{
    ApiChange, GraphFileSnapshot, GraphFragment, GraphOverlay, InvalidatedConsumer,
};
pub use source::{excluded_path, file_symbols, workspace_files};

const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_DEFINITION_LINES: usize = 80;
const MAX_REFERENCES: usize = 60;

const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", ".nsh", ".forge", ".ref", ".build", ".swiftpm",
    "DerivedData", "__pycache__", ".venv", "venv", ".pytest_cache", ".mypy_cache", ".gradle",
    ".dart_tool", ".next", ".nuxt", "Pods", ".cache", ".codegraph",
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
    fn metadata(&self) -> QueryMetadata {
        QueryMetadata {
            source_snapshot: None,
            graph_revision: 0,
            providers: vec![self.descriptor().id],
            freshness: GraphFreshness::Unknown,
            incomplete_reasons: vec![],
        }
    }
    fn invalidate(&self, _paths: &[String]) {}
    fn workspace_files(&self, root: &Path) -> Result<Vec<String>, ForgeError> {
        workspace_files(root)
    }
    fn workspace_generation(&self, _root: &Path) -> Result<Option<u64>, ForgeError> {
        Ok(None)
    }
    fn search(&self, root: &Path, query: &str, limit: usize) -> Result<Vec<SymbolInfo>, ForgeError>;
    fn context(&self, root: &Path, request: &GraphContextRequest) -> Result<GraphContext, ForgeError>;
    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError>;
    fn context_at(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: &SymbolInfo,
    ) -> Result<GraphContext, ForgeError> {
        let context = self.context(root, request)?;
        provider::verify_location(&context.symbol, location)?;
        Ok(context)
    }
    fn impact_at(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        let impact = self.impact(root, &location.name, depth)?;
        provider::verify_location(&impact.symbol, location)?;
        Ok(impact)
    }
    fn impacts_at(
        &self,
        root: &Path,
        locations: &[SymbolInfo],
        depth: usize,
    ) -> Result<Vec<ImpactReport>, ForgeError> {
        locations.iter().map(|s| self.impact_at(root, s, depth)).collect()
    }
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

pub use provider::LocalCodeGraphProvider;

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
    // Keep the original key for unique definitions and qualify overloads by
    // their enclosing declaration and signature, so edits above them are safe.
    let mut keys = HashSet::new();
    let mut duplicates = HashSet::new();
    for symbol in &symbols {
        if !keys.insert(&symbol.stable_key) {
            duplicates.insert(symbol.stable_key.clone());
        }
    }
    for i in 0..symbols.len() {
        let symbol = &symbols[i];
        if !duplicates.contains(&symbol.stable_key) {
            continue;
        }
        let parent = symbols[..i].iter().rev().find(|s| s.end_line >= symbol.line);
        let scope = parent.map(|s| s.signature.as_str()).unwrap_or_default();
        let header = symbol.signature.split('{').next().unwrap_or_default().trim();
        let key = format!("{}::{scope}::{header}", symbol.stable_key);
        symbols[i].stable_key = key;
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

pub fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    lower.starts_with("tests/")
        || lower.starts_with("__tests__/")
        || lower.contains("/tests/")
        || file == "tests.rs"
        || file.ends_with("_tests.rs")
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
            if !contains_identifier(line, symbol) || definition_locations.contains(&(file.path.clone(), line_no)) {
                continue;
            }
            total += 1;
            let trimmed = line.trim();
            let snippet: String = trimmed.chars().take(200).collect();
            let rel = if line.contains(&format!("{symbol}(")) || line.contains(&format!("{symbol} (")) { "call".to_string() } else { relation.to_string() };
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

mod provider;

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
        self.provider.metadata()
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
        let wanted: Vec<_> = symbols
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|name| (name.to_string(), None))
            .collect();
        self.contexts(root, wanted, depth, max_tokens)
    }

    fn contexts(
        &self,
        root: &Path,
        wanted: Vec<(String, Option<SymbolInfo>)>,
        depth: usize,
        max_tokens: Option<usize>,
    ) -> Result<EngineeringContextResult, ForgeError> {
        if wanted.is_empty() {
            return Err(ForgeError::InvalidInput("engineering.context requires at least one symbol or file".into()));
        }
        let per_symbol_budget = max_tokens.map(|tokens| (tokens / wanted.len().max(1)).max(200));
        let mut results = Vec::new();
        let mut symbols_not_found = Vec::new();
        let mut truncated = false;
        for (symbol, selection) in wanted {
            let request = GraphContextRequest {
                symbol,
                include: Vec::new(),
                depth: depth.clamp(1, 4),
                max_tokens: per_symbol_budget,
            };
            let result = match selection {
                Some(location) => self.provider.context_at(root, &request, &location),
                None => self.provider.context(root, &request),
            };
            match result {
                Ok(ctx) => {
                    truncated |= ctx.truncated;
                    results.push(ctx);
                }
                Err(err) if err.to_string().contains("symbol not found") => {
                    symbols_not_found.push(request.symbol);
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
        let mut symbols = Vec::new();
        for symbol in &request.symbols {
            let symbol = symbol.trim();
            if !symbol.is_empty() && !symbols.iter().any(|(name, _)| name == symbol) {
                symbols.push((symbol.to_string(), None));
            }
        }
        for file in &request.files {
            let found = self.provider.symbols_in_file(root, file.trim())?;
            for symbol in found.into_iter().take(3) {
                if let Some((_, location)) = symbols.iter_mut().find(|(name, location)| name == &symbol.name && location.is_none()) {
                    *location = Some(symbol);
                } else if !symbols.iter().any(|(_, location)| location.as_ref() == Some(&symbol)) {
                    symbols.push((symbol.name.clone(), Some(symbol)));
                }
            }
        }
        self.contexts(root, symbols, request.depth_or_default(), request.max_tokens)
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
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;
