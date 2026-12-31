use super::imports;
use super::*;
use std::collections::{btree_map::Entry, HashMap};
use std::sync::Mutex;

pub(crate) const SYNTAX_LIMIT: &str = "local provider: syntax-level symbols and identifier references only; no compiler/LSP call resolution";

pub(crate) fn freshness(value: GraphFreshness) -> &'static str {
    match value {
        GraphFreshness::Current => "current",
        GraphFreshness::Updating => "updating",
        GraphFreshness::PartiallyStale => "partially_stale",
        GraphFreshness::Stale => "stale",
        GraphFreshness::Unknown => "unknown",
    }
}

pub(crate) fn verify_location(
    actual: &SymbolInfo,
    expected: &SymbolInfo,
) -> Result<(), ForgeError> {
    if actual.path == expected.path
        && actual.name == expected.name
        && actual.kind == expected.kind
        && (expected.stable_key.is_empty() || actual.stable_key == expected.stable_key)
        && (expected.signature.is_empty() || actual.signature == expected.signature)
        && actual.line == expected.line
    {
        Ok(())
    } else {
        Err(stale_symbol(expected))
    }
}

fn stale_symbol(location: &SymbolInfo) -> ForgeError {
    ForgeError::InvalidInput(format!(
        "symbol location changed: {}:{}; search again",
        location.path, location.line
    ))
}

pub(crate) fn select_symbol(
    symbols: &[SymbolInfo],
    name: &str,
    location: Option<&SymbolInfo>,
) -> Result<SymbolInfo, ForgeError> {
    let name = name.trim();
    if let Some(location) = location {
        if name != location.name {
            return Err(stale_symbol(location));
        }
        let mut candidates = symbols.iter().filter(|s| {
            s.path == location.path
                && s.name == name
                && s.kind == location.kind
                && (location.stable_key.is_empty() || s.stable_key == location.stable_key)
                && (location.signature.is_empty() || s.signature == location.signature)
        });
        let first = candidates.next().ok_or_else(|| stale_symbol(location))?;
        if candidates.next().is_none() && !location.stable_key.is_empty() {
            return Ok(first.clone());
        }
        return symbols
            .iter()
            .find(|s| verify_location(s, location).is_ok())
            .cloned()
            .ok_or_else(|| stale_symbol(location));
    }
    symbols
        .iter()
        .find(|s| s.name == name)
        .or_else(|| symbols.iter().find(|s| s.name.eq_ignore_ascii_case(name)))
        .cloned()
        .ok_or_else(|| ForgeError::InvalidInput(format!("symbol not found: {name}")))
}

pub(crate) fn search(symbols: &[SymbolInfo], query: &str, limit: usize) -> Vec<SymbolInfo> {
    let query = query.trim();
    let folded = query.to_ascii_lowercase();
    symbols
        .iter()
        .filter(|s| s.name == query)
        .chain(
            symbols
                .iter()
                .filter(|s| s.name != query && s.name.to_ascii_lowercase().contains(&folded)),
        )
        .take(limit.clamp(1, 101))
        .cloned()
        .collect()
}

pub(crate) fn context(
    files: &[SourceFile],
    symbols: &[SymbolInfo],
    symbol: SymbolInfo,
    request: &GraphContextRequest,
) -> Result<GraphContext, ForgeError> {
    let file = files
        .iter()
        .find(|f| f.path == symbol.path)
        .ok_or_else(|| stale_symbol(&symbol))?;
    let definitions = symbols
        .iter()
        .filter(|s| s.name == symbol.name)
        .map(|s| (s.path.clone(), s.line))
        .collect();
    let (mut consumers, tests, total) =
        find_references(files, &symbol.name, &definitions, "reference");
    consumers.sort_by(|a, b| {
        a.relation
            .cmp(&b.relation)
            .then_with(|| a.path.cmp(&b.path))
            .then(a.line.cmp(&b.line))
    });
    let mut test_refs = Vec::new();
    for file in files.iter().filter(|file| tests.contains(&file.path)) {
        for (idx, line) in file.lines.iter().enumerate() {
            if contains_identifier(line, &symbol.name)
                && !definitions.contains(&(file.path.clone(), (idx + 1) as u32))
            {
                test_refs.push(ReferenceInfo {
                    path: file.path.clone(),
                    line: (idx + 1) as u32,
                    snippet: line.trim().chars().take(200).collect(),
                    relation: "test".into(),
                });
                if test_refs.len() == 20 {
                    break;
                }
            }
        }
        if test_refs.len() == 20 {
            break;
        }
    }
    let related = related(symbols, &symbol);
    let dependencies = find_dependencies(files, &symbol.path, &related);
    let mut definition = definition_excerpt(file, &symbol);
    let mut truncated = total > consumers.len() + test_refs.len()
        || symbol.end_line.saturating_sub(symbol.line) as usize >= MAX_DEFINITION_LINES;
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
        tests: test_refs,
        freshness: "current".into(),
        truncated,
    })
}

pub(crate) fn related(symbols: &[SymbolInfo], symbol: &SymbolInfo) -> Vec<String> {
    symbols
        .iter()
        .filter(|s| s.path == symbol.path && s.name != symbol.name)
        .map(|s| s.name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(12)
        .collect()
}

pub(crate) fn visit_references<'a>(
    file: &'a SourceFile,
    symbols: &[SymbolInfo],
    mut visit: impl FnMut(&'a str),
) {
    let mut definitions = symbols.iter().peekable();
    for (index, line) in file.lines.iter().enumerate() {
        let defined = definitions.next_if(|s| s.line as usize == index + 1);
        for name in line
            .split(|c| !is_ident_char(c))
            .filter(|name| !name.is_empty())
        {
            if !defined.is_some_and(|s| s.name == name) {
                visit(name);
            }
        }
    }
}

pub(crate) fn impact(
    seed: SymbolInfo,
    depth: usize,
    mut references: impl FnMut(&str) -> Result<Vec<String>, ForgeError>,
    mut defined: impl FnMut(&str) -> Result<Vec<String>, ForgeError>,
) -> Result<ImpactReport, ForgeError> {
    let depth = depth.clamp(1, 4);
    let mut affected = BTreeMap::new();
    let mut tests = BTreeSet::new();
    let mut visited = HashSet::from([seed.name.clone()]);
    let mut frontier = vec![seed.name.clone()];
    let mut truncated = false;
    for distance in 1..=depth {
        let mut next = Vec::new();
        for name in frontier {
            for path in references(&name)? {
                if is_test_path(&path) {
                    tests.insert(path);
                } else if let Entry::Vacant(entry) = affected.entry(path) {
                    if distance < depth {
                        for item in defined(entry.key())? {
                            if visited.insert(item.clone()) {
                                if next.len() == 200 {
                                    truncated = true;
                                    break;
                                }
                                next.push(item);
                            }
                        }
                    }
                    entry.insert((distance, format!("references {name}")));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        if affected.len() >= 100 {
            truncated = true;
            break;
        }
        frontier = next;
    }
    let mut affected_files: Vec<_> = affected
        .into_iter()
        .map(|(path, (distance, reason))| ImpactedFile {
            path,
            distance,
            reason,
        })
        .collect();
    affected_files.sort_by(|a, b| {
        a.distance
            .cmp(&b.distance)
            .then_with(|| a.path.cmp(&b.path))
    });
    let total_files = affected_files.len();
    truncated |= total_files > 100;
    affected_files.truncate(100);
    Ok(ImpactReport {
        symbol: seed,
        affected_files,
        tests: tests.into_iter().collect(),
        total_files,
        truncated,
        freshness: "current".into(),
    })
}

pub(crate) struct Snapshot {
    pub files: Vec<SourceFile>,
    pub symbols: Vec<SymbolInfo>,
}

impl Snapshot {
    pub fn new(files: Vec<SourceFile>) -> Self {
        let symbols = all_symbols(&files);
        Self { files, symbols }
    }

    pub fn context(
        &self,
        request: &GraphContextRequest,
        location: Option<&SymbolInfo>,
    ) -> Result<GraphContext, ForgeError> {
        let seed = select_symbol(&self.symbols, &request.symbol, location)?;
        context(&self.files, &self.symbols, seed, request)
    }

    pub fn impact(
        &self,
        symbol: &str,
        location: Option<&SymbolInfo>,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        let seed = select_symbol(&self.symbols, symbol, location)?;
        self.impacts(vec![seed], depth)?
            .pop()
            .ok_or_else(|| ForgeError::InvalidInput("missing impact result".into()))
    }

    // Build the reverse file map once per verification batch. Both the local
    // and persistent graphs use the same identifier and definition rules.
    fn impacts(
        &self,
        seeds: Vec<SymbolInfo>,
        depth: usize,
    ) -> Result<Vec<ImpactReport>, ForgeError> {
        let wanted = if depth > 1 { &self.symbols } else { &seeds };
        let mut references: HashMap<&str, Vec<&str>> = wanted
            .iter()
            .map(|s| (s.name.as_str(), Vec::new()))
            .collect();
        let mut definitions = HashMap::new();
        let mut rest = &self.symbols[..];
        for file in &self.files {
            let count = rest.partition_point(|s| s.path == file.path);
            let (symbols, remaining) = rest.split_at(count);
            rest = remaining;
            definitions.insert(file.path.as_str(), symbols);
            visit_references(file, symbols, |name| {
                if let Some(paths) = references.get_mut(name) {
                    if paths.last() != Some(&file.path.as_str()) {
                        paths.push(&file.path);
                    }
                }
            });
        }
        seeds
            .iter()
            .map(|seed| {
                impact(
                    seed.clone(),
                    depth,
                    |name| {
                        Ok(references
                            .get(name)
                            .into_iter()
                            .flatten()
                            .map(|path| path.to_string())
                            .collect())
                    },
                    |path| Ok(definitions[path].iter().map(|s| s.name.clone()).collect()),
                )
            })
            .collect()
    }
}

#[derive(Default)]
pub struct LocalCodeGraphProvider {
    cache: Mutex<Option<(String, Arc<Snapshot>)>>,
    pub(crate) slot: Option<indexed::Slot>,
}

impl LocalCodeGraphProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn for_slot(slot: indexed::Slot) -> Self {
        Self {
            slot: Some(slot),
            ..Self::default()
        }
    }

    fn query<T>(
        &self,
        root: &Path,
        query: impl FnOnce() -> Result<T, ForgeError>,
    ) -> Result<T, ForgeError> {
        if let Some(slot) = &self.slot {
            slot.check(root)?;
        }
        let result = query()?;
        if let Some(slot) = &self.slot {
            slot.check(root)?;
        }
        Ok(result)
    }

    fn snapshot(&self, root: &Path) -> Result<Arc<Snapshot>, ForgeError> {
        let files = source::read_files(root)?;
        let hashes: BTreeMap<_, _> = files
            .iter()
            .map(|(path, text)| (path.clone(), source::content_hash(text)))
            .collect();
        let fingerprint = source::fingerprint(&hashes);
        if let Some((key, snapshot)) = &*self.cache.lock().unwrap() {
            if key == &fingerprint {
                return Ok(snapshot.clone());
            }
        }
        let files = files
            .iter()
            .filter_map(|(path, text)| source::source_file(path, text))
            .collect::<Vec<_>>();
        let mut shared = self
            .slot
            .as_ref()
            .map(|slot| slot.matching_symbols(&hashes))
            .unwrap_or_default();
        let symbols = files
            .iter()
            .flat_map(|file| {
                shared
                    .remove(&file.path)
                    .unwrap_or_else(|| extract_symbols(file))
            })
            .collect();
        let snapshot = Arc::new(Snapshot { files, symbols });
        *self.cache.lock().unwrap() = Some((fingerprint, snapshot.clone()));
        Ok(snapshot)
    }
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
    fn search(&self, root: &Path, query: &str, limit: usize)
        -> Result<Vec<SymbolInfo>, ForgeError>;
    fn context(
        &self,
        root: &Path,
        request: &GraphContextRequest,
    ) -> Result<GraphContext, ForgeError>;
    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError>;
    fn context_at(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: &SymbolInfo,
    ) -> Result<GraphContext, ForgeError> {
        let context = self.context(root, request)?;
        verify_location(&context.symbol, location)?;
        Ok(context)
    }
    fn impact_at(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        let impact = self.impact(root, &location.name, depth)?;
        verify_location(&impact.symbol, location)?;
        Ok(impact)
    }
    fn impacts_at(
        &self,
        root: &Path,
        locations: &[SymbolInfo],
        depth: usize,
    ) -> Result<Vec<ImpactReport>, ForgeError> {
        locations
            .iter()
            .map(|s| self.impact_at(root, s, depth))
            .collect()
    }
    /// Symbols defined in a single file (optional provider capability; default
    /// returns an empty list so older/external providers remain compatible).
    fn symbols_in_file(&self, _root: &Path, _path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        Ok(Vec::new())
    }
    /// Source-level file import edges (`src_path`, `line`, `spec` with language prefix).
    /// Default implementation parses workspace source files directly so external
    /// providers share the same dependency evidence without new CLI verbs.
    fn file_imports(&self, root: &Path) -> Result<Vec<imports::FileImport>, ForgeError> {
        imports::default_file_imports(self, root)
    }
}

impl CodeGraphProvider for LocalCodeGraphProvider {
    fn descriptor(&self) -> GraphDescriptor {
        GraphDescriptor {
            id: "local".into(),
            name: "Local syntax-level CodeGraph".into(),
            version: "2.0.0".into(),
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

    fn metadata(&self) -> QueryMetadata {
        let mut metadata = QueryMetadata {
            source_snapshot: self
                .cache
                .lock()
                .unwrap()
                .as_ref()
                .map(|(key, _)| key.clone()),
            graph_revision: 0,
            providers: vec!["local".into()],
            freshness: GraphFreshness::Current,
            incomplete_reasons: vec![SYNTAX_LIMIT.into()],
        };
        if let Some(slot) = &self.slot {
            slot.annotate(&mut metadata);
        }
        metadata
    }

    fn workspace_files(&self, root: &Path) -> Result<Vec<String>, ForgeError> {
        self.query(root, || workspace_files(root))
    }

    fn workspace_generation(&self, root: &Path) -> Result<Option<u64>, ForgeError> {
        self.slot
            .as_ref()
            .map(|slot| slot.generation(root))
            .transpose()
    }

    fn search(
        &self,
        root: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.query(root, || {
            Ok(search(&self.snapshot(root)?.symbols, query, limit))
        })
    }

    fn context(
        &self,
        root: &Path,
        request: &GraphContextRequest,
    ) -> Result<GraphContext, ForgeError> {
        self.query(root, || self.snapshot(root)?.context(request, None))
    }

    fn context_at(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: &SymbolInfo,
    ) -> Result<GraphContext, ForgeError> {
        self.query(root, || {
            self.snapshot(root)?.context(request, Some(location))
        })
    }

    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError> {
        self.query(root, || self.snapshot(root)?.impact(symbol, None, depth))
    }

    fn impact_at(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        self.query(root, || {
            self.snapshot(root)?
                .impact(&location.name, Some(location), depth)
        })
    }

    fn impacts_at(
        &self,
        root: &Path,
        locations: &[SymbolInfo],
        depth: usize,
    ) -> Result<Vec<ImpactReport>, ForgeError> {
        self.query(root, || {
            let snapshot = self.snapshot(root)?;
            let seeds = locations
                .iter()
                .map(|s| select_symbol(&snapshot.symbols, &s.name, Some(s)))
                .collect::<Result<_, _>>()?;
            snapshot.impacts(seeds, depth)
        })
    }

    fn symbols_in_file(&self, root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.query(root, || file_symbols(root, path))
    }
}
