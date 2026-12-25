use super::*;

impl LocalCodeGraphProvider {
    pub(crate) fn files_and_symbols(&self, root: &Path) -> Result<(Arc<Vec<SourceFile>>, Arc<Vec<SymbolInfo>>), ForgeError> {
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut paths = Vec::new();
        walk(&canonical, &canonical, &mut paths);
        paths.sort();
        let fp = source_stat_fingerprint(&paths);
        if let Ok(guard) = self.cache.lock() {
            if let Some(snap) = guard.as_ref() {
                if snap.root == canonical && snap.stat_fingerprint == fp {
                    return Ok((snap.files.clone(), snap.symbols.clone()));
                }
            }
        }
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let Some(lang) = language_for(&path) else { continue };
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let rel = path
                .strip_prefix(&canonical)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let lines = text.lines().map(|l| l.to_string()).collect::<Vec<_>>();
            files.push(SourceFile { path: rel, lang, lines });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let symbols = Arc::new(all_symbols(&files));
        let files = Arc::new(files);
        if let Ok(mut guard) = self.cache.lock() {
            *guard = Some(CachedGraphSnapshot {
                root: canonical,
                stat_fingerprint: fp,
                files: files.clone(),
                symbols: symbols.clone(),
            });
        }
        Ok((files, symbols))
    }

    pub(crate) fn select_symbol(&self, symbols: &[SymbolInfo], name: &str) -> Option<SymbolInfo> {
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
            .iter()
            .filter(|s| s.name == q || s.name.to_ascii_lowercase().contains(&q.to_ascii_lowercase()))
            .cloned()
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

