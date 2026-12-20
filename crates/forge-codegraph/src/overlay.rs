//! Incremental graph overlay over an immutable base snapshot (Phase B06).
//!
//! The local provider is syntax-level, so overlay queries assemble a merged
//! source view (base + modified/added - deleted) for correct results. In
//! addition we compute per-file fragments, public API fingerprints, and
//! invalidated consumers when exported signatures change or files disappear.

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GraphFileSnapshot {
    pub files: BTreeMap<String, String>,
    pub content_hashes: BTreeMap<String, String>,
}

impl GraphFileSnapshot {
    pub fn from_texts(files: BTreeMap<String, String>) -> Self {
        let mut content_hashes = BTreeMap::new();
        for (path, text) in &files {
            content_hashes.insert(path.clone(), blake3::hash(text.as_bytes()).to_hex().to_string());
        }
        Self { files, content_hashes }
    }

    pub fn from_files(files: BTreeMap<String, Vec<u8>>) -> Self {
        let mut out = BTreeMap::new();
        for (path, bytes) in files {
            if language_for(Path::new(&path)).is_none() {
                continue;
            }
            match String::from_utf8(bytes) {
                Ok(text) => {
                    out.insert(path, text);
                }
                Err(_) => {}
            }
        }
        Self::from_texts(out)
    }

    pub fn from_directory(root: &Path) -> Result<Self, ForgeError> {
        let loaded = load_files(root)?;
        let mut files = BTreeMap::new();
        for file in loaded {
            files.insert(file.path, file.lines.join("\n"));
        }
        Ok(Self::from_texts(files))
    }

    pub fn content_hash(&self, path: &str) -> Option<&str> {
        self.content_hashes.get(path).map(|s| s.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphFragment {
    pub path: String,
    pub content_hash: String,
    pub symbols: Vec<SymbolInfo>,
    #[serde(default)]
    pub public_api: Vec<String>,
    pub public_api_fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ApiChange {
    pub path: String,
    pub symbol: String,
    pub kind: String,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InvalidatedConsumer {
    pub path: String,
    pub line: u32,
    pub symbol: String,
    pub changed_symbol: String,
}

fn is_public_api_symbol(lang: &str, raw_line: &str, symbol: &SymbolInfo) -> bool {
    let trimmed = raw_line.trim();
    match lang {
        "rust" => trimmed.starts_with("pub ") || trimmed.starts_with("pub("),
        "typescript" | "javascript" => trimmed.starts_with("export "),
        "swift" => trimmed.starts_with("public ") || trimmed.starts_with("open "),
        "kotlin" | "java" => trimmed.starts_with("public ") || trimmed.starts_with("protected "),
        "go" => symbol.name.chars().next().map(|c| c.is_uppercase()).unwrap_or(false),
        "python" => !raw_line.starts_with(char::is_whitespace) && !symbol.name.starts_with('_'),
        _ => true,
    }
}

fn api_signature(signature: &str) -> String {
    let trimmed = signature.trim();
    // For single-line declarations the scanner's signature includes the body;
    // strip from the first opening brace so body-only edits keep the API stable.
    let header = match trimmed.find('{') {
        Some(idx) => trimmed[..idx].trim_end(),
        None => trimmed,
    };
    header.to_string()
}

fn public_api_lines(path: &str, lang: &'static str, text: &str) -> (Vec<SymbolInfo>, Vec<String>) {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let file = SourceFile { path: path.to_string(), lang, lines };
    let symbols = extract_symbols(&file);
    let mut api = Vec::new();
    for symbol in &symbols {
        let raw_line = file
            .lines
            .get(symbol.line.saturating_sub(1) as usize)
            .map(|s| s.as_str())
            .unwrap_or("");
        if is_public_api_symbol(lang, raw_line, symbol) {
            api.push(format!(
                "{} {} {}",
                symbol.kind,
                symbol.name,
                api_signature(&symbol.signature)
            ));
        }
    }
    api.sort();
    api.dedup();
    (symbols, api)
}

fn public_api_fingerprint(api: &[String]) -> String {
    blake3::hash(api.join("\n").as_bytes()).to_hex().to_string()
}

fn build_fragment(path: &str, text: &str) -> Option<GraphFragment> {
    let lang = language_for(Path::new(path))?;
    let (symbols, public_api) = public_api_lines(path, lang, text);
    let public_api_fingerprint = public_api_fingerprint(&public_api);
    Some(GraphFragment {
        path: path.to_string(),
        content_hash: blake3::hash(text.as_bytes()).to_hex().to_string(),
        symbols,
        public_api,
        public_api_fingerprint,
    })
}

fn public_symbol_map(fragment: &GraphFragment) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in &fragment.public_api {
        // `kind name signature...`
        let mut parts = line.splitn(3, ' ');
        let kind = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let signature = parts.next().unwrap_or("");
        map.insert(format!("{kind}:{name}"), signature.to_string());
    }
    map
}

fn source_files_from_snapshot(snapshot: &GraphFileSnapshot) -> Vec<SourceFile> {
    let mut files = Vec::new();
    for (path, text) in &snapshot.files {
        let Some(lang) = language_for(Path::new(path)) else { continue };
        files.push(SourceFile {
            path: path.clone(),
            lang,
            lines: text.lines().map(|l| l.to_string()).collect(),
        });
    }
    files
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphOverlay {
    pub base: GraphFileSnapshot,
    pub merged: GraphFileSnapshot,
    pub modified: BTreeSet<String>,
    pub deleted: BTreeSet<String>,
    pub updated_fragments: BTreeMap<String, GraphFragment>,
    pub api_changes: Vec<ApiChange>,
    pub invalidated_consumers: Vec<InvalidatedConsumer>,
    pub freshness: GraphFreshness,
    #[serde(default)]
    pub incomplete_reasons: Vec<String>,
}

impl GraphOverlay {
    pub fn build(
        base: GraphFileSnapshot,
        changes: &BTreeMap<String, String>,
        deleted: &BTreeSet<String>,
    ) -> Result<Self, ForgeError> {
        let mut merged_files = base.files.clone();
        for path in deleted {
            merged_files.remove(path);
        }
        for (path, text) in changes {
            if language_for(Path::new(path)).is_some() {
                merged_files.insert(path.clone(), text.clone());
            }
        }
        let merged = GraphFileSnapshot::from_texts(merged_files);
        let mut modified = BTreeSet::new();
        let mut updated_fragments = BTreeMap::new();
        let mut api_changes: Vec<ApiChange> = Vec::new();
        let mut changed_public: BTreeMap<String, String> = BTreeMap::new();

        for path in changes.keys() {
            if language_for(Path::new(path)).is_none() {
                continue;
            }
            modified.insert(path.clone());
            let Some(new_text) = changes.get(path) else { continue };
            let Some(new_fragment) = build_fragment(path, new_text) else { continue };
            let old_fragment = base
                .files
                .get(path)
                .and_then(|text| build_fragment(path, text));
            let old_map = old_fragment.as_ref().map(public_symbol_map).unwrap_or_default();
            let new_map = public_symbol_map(&new_fragment);
            for (key, old_sig) in &old_map {
                let name = key.split_once(':').map(|(_, n)| n).unwrap_or(key).to_string();
                match new_map.get(key) {
                    None => {
                        api_changes.push(ApiChange {
                            path: path.clone(),
                            symbol: name.clone(),
                            kind: "removed".into(),
                            before: Some(old_sig.clone()),
                            after: None,
                        });
                        changed_public.insert(name, path.clone());
                    }
                    Some(new_sig) if new_sig != old_sig => {
                        api_changes.push(ApiChange {
                            path: path.clone(),
                            symbol: name.clone(),
                            kind: "signature_changed".into(),
                            before: Some(old_sig.clone()),
                            after: Some(new_sig.clone()),
                        });
                        changed_public.insert(name, path.clone());
                    }
                    _ => {}
                }
            }
            for (key, new_sig) in &new_map {
                if !old_map.contains_key(key) {
                    let name = key.split_once(':').map(|(_, n)| n).unwrap_or(key).to_string();
                    api_changes.push(ApiChange {
                        path: path.clone(),
                        symbol: name,
                        kind: "added".into(),
                        before: None,
                        after: Some(new_sig.clone()),
                    });
                }
            }
            updated_fragments.insert(path.clone(), new_fragment);
        }

        for path in deleted {
            let Some(old_text) = base.files.get(path) else { continue };
            let Some(fragment) = build_fragment(path, old_text) else { continue };
            for (key, old_sig) in public_symbol_map(&fragment) {
                let name = key.split_once(':').map(|(_, n)| n).unwrap_or(&key).to_string();
                api_changes.push(ApiChange {
                    path: path.clone(),
                    symbol: name.clone(),
                    kind: "file_deleted".into(),
                    before: Some(old_sig),
                    after: None,
                });
                changed_public.insert(name, path.clone());
            }
        }
        api_changes.sort_by(|a, b| a.path.cmp(&b.path).then(a.symbol.cmp(&b.symbol)).then(a.kind.cmp(&b.kind)));

        let mut invalidated = Vec::new();
        if !changed_public.is_empty() {
            let base_files = source_files_from_snapshot(&base);
            for (symbol, owner_path) in &changed_public {
                let definition_locations: HashSet<(String, u32)> = base_files_symbols(&base_files, symbol);
                let (refs, tests, _) = find_references(&base_files, symbol, &definition_locations, "reference");
                let mut paths: Vec<(String, u32)> = refs
                    .iter()
                    .filter(|r| &r.path != owner_path)
                    .map(|r| (r.path.clone(), r.line))
                    .collect();
                for test_path in tests {
                    if let Some(file) = base_files.iter().find(|f| f.path == test_path) {
                        for (idx, line) in file.lines.iter().enumerate() {
                            if contains_identifier(line, symbol) {
                                paths.push((test_path.clone(), (idx + 1) as u32));
                                break;
                            }
                        }
                    }
                }
                for (path, line) in paths {
                    invalidated.push(InvalidatedConsumer {
                        path,
                        line,
                        symbol: symbol.clone(),
                        changed_symbol: symbol.clone(),
                    });
                }
            }
        }
        invalidated.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.symbol.cmp(&b.symbol)));
        invalidated.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.changed_symbol == b.changed_symbol);
        if invalidated.len() > 200 {
            invalidated.truncate(200);
        }

        let freshness = if invalidated.is_empty() && changed_public.is_empty() {
            GraphFreshness::Current
        } else {
            GraphFreshness::PartiallyStale
        };
        let mut incomplete_reasons = Vec::new();
        if !changed_public.is_empty() {
            incomplete_reasons.push(format!(
                "{} public API signature change/removal(s) in overlay; {} consumer reference(s) marked invalidated",
                changed_public.len(),
                invalidated.len()
            ));
        }
        if !deleted.is_empty() {
            incomplete_reasons.push(format!("{} file(s) deleted in overlay", deleted.len()));
        }
        Ok(Self {
            base,
            merged,
            modified,
            deleted: deleted.clone(),
            updated_fragments,
            api_changes,
            invalidated_consumers: invalidated,
            freshness,
            incomplete_reasons,
        })
    }

    /// Execute a query against the merged source view using a temporary
    /// directory (the local provider reads from a real path).
    fn with_merged_root<T>(&self, f: impl FnOnce(&Path) -> Result<T, ForgeError>) -> Result<T, ForgeError> {
        let root = std::env::temp_dir().join(format!("forge-graph-overlay-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root)?;
        for (path, text) in &self.merged.files {
            let full = root.join(path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&full, text)?;
        }
        let result = f(&root);
        let _ = std::fs::remove_dir_all(&root);
        result
    }

    fn provider(&self) -> LocalCodeGraphProvider {
        LocalCodeGraphProvider::new()
    }

    pub fn context(&self, request: &GraphContextRequest) -> Result<GraphContext, ForgeError> {
        let mut ctx = self.with_merged_root(|root| self.provider().context(root, request))?;
        ctx.freshness = match self.freshness {
            GraphFreshness::Current => "current".into(),
            GraphFreshness::Updating => "updating".into(),
            GraphFreshness::PartiallyStale => "partially_stale".into(),
            GraphFreshness::Stale => "stale".into(),
            GraphFreshness::Unknown => "unknown".into(),
        };
        Ok(ctx)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.with_merged_root(|root| self.provider().search(root, query, limit))
    }

    pub fn impact(&self, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError> {
        self.with_merged_root(|root| self.provider().impact(root, symbol, depth))
    }

    pub fn symbols_in_file(&self, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.with_merged_root(|root| self.provider().symbols_in_file(root, path))
    }

    pub fn metadata(&self) -> QueryMetadata {
        QueryMetadata {
            source_snapshot: None,
            graph_revision: 0,
            providers: vec!["local".into()],
            freshness: self.freshness,
            incomplete_reasons: {
                let mut reasons = vec![
                    "local provider: syntax-level symbols and identifier references only; no compiler/LSP call resolution".to_string(),
                ];
                reasons.extend(self.incomplete_reasons.clone());
                reasons
            },
        }
    }
}

fn base_files_symbols(files: &[SourceFile], symbol: &str) -> HashSet<(String, u32)> {
    let mut out = HashSet::new();
    for file in files {
        for sym in extract_symbols(file) {
            if sym.name == symbol {
                out.insert((sym.path, sym.line));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> GraphFileSnapshot {
        GraphFileSnapshot::from_texts(BTreeMap::from([
            (
                "src/orders.ts".to_string(),
                "export function OrdersSheet(props: Props) {\n  return 1;\n}\n".to_string(),
            ),
            (
                "src/screen.ts".to_string(),
                "import { OrdersSheet } from './orders';\nexport function Screen() {\n  return OrdersSheet({});\n}\n".to_string(),
            ),
            (
                "src/orders.test.ts".to_string(),
                "import { OrdersSheet } from './orders';\ntest('renders', () => {\n  OrdersSheet({});\n});\n".to_string(),
            ),
        ]))
    }

    #[test]
    fn overlay_updates_consumers_without_touching_base_snapshot() {
        let base = snapshot();
        let mut changes = BTreeMap::new();
        changes.insert(
            "src/screen.ts".to_string(),
            "import { OrdersSheet } from './orders';\nexport function Screen() {\n  return OrdersSheet({});\n}\nexport function Extra() {\n  return OrdersSheet({});\n}\n".to_string(),
        );
        let overlay = GraphOverlay::build(base.clone(), &changes, &BTreeSet::new()).unwrap();
        assert_eq!(overlay.freshness, GraphFreshness::Current);
        assert!(overlay.api_changes.iter().all(|c| c.kind == "added"));
        assert!(overlay.invalidated_consumers.is_empty());
        assert_eq!(overlay.modified.len(), 1);
        let ctx = overlay
            .context(&GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 1, max_tokens: None })
            .unwrap();
        assert_eq!(ctx.freshness, "current");
        assert!(ctx.consumers.iter().any(|r| r.path == "src/screen.ts"));
        let symbols = overlay.symbols_in_file("src/screen.ts").unwrap();
        assert!(symbols.iter().any(|s| s.name == "Extra"));
        // base snapshot is immutable
        assert!(!base.files["src/screen.ts"].contains("Extra"));
    }

    #[test]
    fn public_api_change_marks_consumers_invalidated_and_delete_hides_symbols() {
        let base = snapshot();
        let mut changes = BTreeMap::new();
        changes.insert(
            "src/orders.ts".to_string(),
            "export function OrdersSheet(props: Props, force: boolean) {\n  return 1;\n}\n".to_string(),
        );
        let overlay = GraphOverlay::build(base.clone(), &changes, &BTreeSet::new()).unwrap();
        assert_eq!(overlay.freshness, GraphFreshness::PartiallyStale);
        assert!(overlay.api_changes.iter().any(|c| c.symbol == "OrdersSheet" && c.kind == "signature_changed"));
        assert!(overlay.invalidated_consumers.iter().any(|c| c.path == "src/screen.ts" && c.changed_symbol == "OrdersSheet"));
        assert!(overlay.invalidated_consumers.iter().any(|c| c.path == "src/orders.test.ts"));
        assert!(!overlay.metadata().incomplete_reasons.is_empty());
        let ctx = overlay
            .context(&GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 1, max_tokens: None })
            .unwrap();
        assert!(ctx.signature.contains("force: boolean"));
        assert_eq!(ctx.freshness, "partially_stale");

        let mut deleted = BTreeSet::new();
        deleted.insert("src/orders.ts".to_string());
        let overlay = GraphOverlay::build(base, &BTreeMap::new(), &deleted).unwrap();
        assert!(overlay.api_changes.iter().any(|c| c.kind == "file_deleted" && c.symbol == "OrdersSheet"));
        assert!(overlay.invalidated_consumers.iter().any(|c| c.path == "src/screen.ts"));
        assert!(overlay.search("OrdersSheet", 10).unwrap().iter().all(|s| s.path != "src/orders.ts"));
        assert!(overlay
            .context(&GraphContextRequest { symbol: "OrdersSheet".into(), include: vec![], depth: 1, max_tokens: None })
            .is_err());
    }

    #[test]
    fn fragment_public_api_fingerprint_is_stable_and_changes_with_signature() {
        let a = build_fragment("src/orders.ts", "export function OrdersSheet(props: Props) { return 1; }\n").unwrap();
        let b = build_fragment("src/orders.ts", "export function OrdersSheet(props: Props) { return 2; }\n").unwrap();
        let c = build_fragment("src/orders.ts", "export function OrdersSheet(props: Props, x: number) { return 2; }\n").unwrap();
        assert_eq!(a.public_api_fingerprint, b.public_api_fingerprint);
        assert_ne!(a.public_api_fingerprint, c.public_api_fingerprint);
        assert_ne!(a.content_hash, b.content_hash);
    }
}
