use super::*;
use database::error;

fn symbol(row: &rusqlite::Row<'_>) -> rusqlite::Result<SymbolInfo> {
    Ok(SymbolInfo {
        path: row.get(0)?,
        line: row.get(1)?,
        name: row.get(2)?,
        kind: row.get(3)?,
        end_line: row.get(4)?,
        signature: row.get(5)?,
        stable_key: row.get(6)?,
    })
}

struct View<'a> {
    db: &'a Connection,
    generation: i64,
}

impl View<'_> {
    fn symbols(
        &self,
        condition: &str,
        params: impl rusqlite::Params,
    ) -> rusqlite::Result<Vec<SymbolInfo>> {
        let mut stmt = self.db.prepare_cached(&format!("SELECT path,line,name,kind,end_line,signature,stable_key FROM symbols WHERE generation=?1 AND {condition}"))?;
        let rows = stmt.query_map(params, symbol)?;
        rows.collect()
    }

    fn in_file(&self, path: &str) -> rusqlite::Result<Vec<SymbolInfo>> {
        self.symbols("path=?2 ORDER BY line", params![self.generation, path])
    }

    fn imports(&self) -> rusqlite::Result<Vec<crate::FileImport>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT src_path,line,spec FROM imports WHERE generation=? ORDER BY src_path,line,spec",
        )?;
        let rows = stmt.query_map([self.generation], |row| {
            Ok(crate::FileImport {
                src_path: row.get(0)?,
                line: row.get(1)?,
                spec: row.get(2)?,
            })
        })?;
        rows.collect()
    }

    fn search(&self, q: &str, limit: usize) -> rusqlite::Result<Vec<SymbolInfo>> {
        let q = q.trim();
        let limit = limit.clamp(1, 101);
        let mut matches = self.symbols(
            "name=?2 ORDER BY path,line LIMIT ?3",
            params![self.generation, q, limit],
        )?;
        let remaining = limit - matches.len();
        if remaining == 0 {
            return Ok(matches);
        }
        let folded = q.to_ascii_lowercase();
        // Bound the literal substring scan to the narrow covering index. A short
        // query usually fills the requested page before a full scan is needed.
        let condition = if folded.len() < 3 {
            "name<>?2 AND instr(folded,?3)>0 ORDER BY path,line LIMIT ?4"
        } else {
            "(path,line) IN (
                SELECT path,line FROM symbols INDEXED BY by_folded
                WHERE generation=?1 AND name<>?2 AND instr(folded,?3)>0
                ORDER BY path,line LIMIT ?4
            ) ORDER BY path,line"
        };
        let mut others = self.symbols(condition, params![self.generation, q, folded, remaining])?;
        matches.append(&mut others);
        Ok(matches)
    }

    fn select(
        &self,
        provider: &IndexedCodeGraphProvider,
        name: &str,
        location: Option<&SymbolInfo>,
    ) -> Result<Option<SymbolInfo>, ForgeError> {
        let candidates = if let Some(location) = location {
            self.in_file(&source::relative(&location.path)?)
        } else {
            self.symbols(
                "folded=?2 ORDER BY path,line",
                params![self.generation, name.trim().to_ascii_lowercase()],
            )
        }
        .map_err(error)?;
        match provider::select_symbol(&candidates, name, location) {
            Ok(seed) => Ok(Some(seed)),
            Err(error) => {
                // A freshly read file can contain a new declaration before its
                // watcher event arrives. Resolve it against the actual tree.
                if let Some(location) = location {
                    if self.verified(provider, &location.path)?.is_none() {
                        return Ok(None);
                    }
                } else if provider.metadata().freshness != GraphFreshness::Current {
                    return Ok(None);
                }
                Err(error)
            }
        }
    }

    fn references(&self, name: &str) -> Result<Vec<String>, ForgeError> {
        let mut stmt = self
            .db
            .prepare_cached(
                "SELECT path FROM identifiers WHERE generation=? AND name=? ORDER BY path",
            )
            .map_err(error)?;
        let rows = stmt
            .query_map(params![self.generation, name], |r| r.get(0))
            .map_err(error)?;
        rows.collect::<rusqlite::Result<_>>().map_err(error)
    }

    fn verified(
        &self,
        provider: &IndexedCodeGraphProvider,
        path: &str,
    ) -> Result<Option<SourceFile>, ForgeError> {
        let hash: Option<String> = self
            .db
            .query_row(
                "SELECT hash FROM files WHERE generation=? AND path=?",
                params![self.generation, path],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)?;
        if let Some(text) = source::read_source(&provider.root, path)? {
            if hash.as_deref() == Some(&source::content_hash(&text)) {
                return Ok(source::source_file(path, &text));
            }
        }
        provider.invalidate(&[path.to_owned()]);
        Ok(None)
    }
}

pub(super) fn matching_symbols(
    cache: &Path,
    project: &Path,
    hashes: &BTreeMap<String, String>,
) -> rusqlite::Result<BTreeMap<String, Vec<SymbolInfo>>> {
    let mut db = database::reader(cache)?;
    let tx = db.transaction()?;
    let Some((generation, _)) = database::active(&tx, project)? else {
        return Ok(BTreeMap::new());
    };
    let mut shared = BTreeMap::new();
    let view = View {
        db: &tx,
        generation,
    };
    for (path, digest) in database::hashes(&tx, generation)? {
        if hashes.get(&path) == Some(&digest) {
            shared.insert(path.clone(), view.in_file(&path)?);
        }
    }
    Ok(shared)
}

impl IndexedCodeGraphProvider {
    // A read transaction pins publication and rows together, even during rebuild.
    fn query<T>(
        &self,
        root: &Path,
        indexed: impl FnOnce(View<'_>) -> Result<Option<T>, ForgeError>,
        fallback: impl FnOnce(LocalCodeGraphProvider) -> Result<T, ForgeError>,
    ) -> Result<T, ForgeError> {
        self.check_root(root)?;
        let status = self.status();
        let published = status.metadata.graph_revision > 0;
        if published && self.cache.join("graph.db").is_file() {
            let mut db = database::reader(&self.cache).map_err(error)?;
            let tx = db.transaction().map_err(error)?;
            if let Some((generation, status)) = database::active(&tx, &self.root).map_err(error)? {
                let mut state = self.state.lock().unwrap();
                if state.status.metadata.graph_revision < status.metadata.graph_revision {
                    let freshness = state.status.metadata.freshness;
                    state.status = status;
                    state.status.metadata.freshness = freshness;
                }
                drop(state);
                if let Some(result) = indexed(View {
                    db: &tx,
                    generation,
                })? {
                    return Ok(result);
                }
                drop(tx);
                return fallback(LocalCodeGraphProvider::new());
            }
        }
        if published && status.metadata.freshness != GraphFreshness::Stale {
            self.invalidate(&[]);
        }
        fallback(LocalCodeGraphProvider::new())
    }

    fn context_for(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: Option<&SymbolInfo>,
    ) -> Result<GraphContext, ForgeError> {
        self.query(
            root,
            |view| {
                let Some(seed) = view.select(self, &request.symbol, location)? else {
                    return Ok(None);
                };
                let mut paths = BTreeSet::from([seed.path.clone()]);
                let mut symbols = view.in_file(&seed.path).map_err(error)?;
                let mut names = provider::related(&symbols, &seed);
                names.push(seed.name.clone());
                if let Some(stem) = Path::new(&seed.path).file_stem().and_then(|p| p.to_str()) {
                    names.push(stem.into());
                }
                for name in names {
                    paths.extend(view.references(&name)?);
                }
                let mut files = Vec::with_capacity(paths.len());
                for path in paths {
                    let Some(file) = view.verified(self, &path)? else {
                        return Ok(None);
                    };
                    if path != seed.path {
                        symbols.extend(
                            view.symbols(
                                "path=?2 AND name=?3",
                                params![view.generation, path, seed.name],
                            )
                            .map_err(error)?,
                        );
                    }
                    files.push(file);
                }
                let mut context = provider::context(&files, &symbols, seed, request)?;
                context.freshness = provider::freshness(self.metadata().freshness).into();
                Ok(Some(context))
            },
            |local| match location {
                Some(location) => local.context_at(root, request, location),
                None => local.context(root, request),
            },
        )
    }

    fn impact_for(
        &self,
        root: &Path,
        name: &str,
        location: Option<&SymbolInfo>,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        self.query(
            root,
            |view| {
                let Some(seed) = view.select(self, name, location)? else {
                    return Ok(None);
                };
                if view.verified(self, &seed.path)?.is_none() {
                    return Ok(None);
                }
                let mut result = provider::impact(
                    seed,
                    depth,
                    |name| view.references(name),
                    |path| {
                        Ok(view
                            .in_file(path)
                            .map_err(error)?
                            .into_iter()
                            .map(|s| s.name)
                            .collect())
                    },
                )?;
                result.freshness = provider::freshness(self.metadata().freshness).into();
                Ok(Some(result))
            },
            |local| match location {
                Some(location) => local.impact_at(root, location, depth),
                None => local.impact(root, name, depth),
            },
        )
    }
}

impl CodeGraphProvider for IndexedCodeGraphProvider {
    fn descriptor(&self) -> GraphDescriptor {
        LocalCodeGraphProvider::new().descriptor()
    }
    fn capabilities(&self) -> GraphCapabilities {
        GraphCapabilities {
            incremental: true,
            ..LocalCodeGraphProvider::new().capabilities()
        }
    }
    fn metadata(&self) -> QueryMetadata {
        self.status().metadata
    }
    fn invalidate(&self, paths: &[String]) {
        IndexedCodeGraphProvider::invalidate(self, paths);
    }
    fn workspace_files(&self, root: &Path) -> Result<Vec<String>, ForgeError> {
        self.check_root(root)?;
        if self.metadata().freshness != GraphFreshness::Current {
            return workspace_files(root);
        }
        self.query(
            root,
            |view| {
                let mut query = view
                    .db
                    .prepare("SELECT path FROM files WHERE generation=? ORDER BY path")
                    .map_err(error)?;
                let rows = query
                    .query_map([view.generation], |row| row.get(0))
                    .map_err(error)?;
                rows.collect::<rusqlite::Result<_>>()
                    .map(Some)
                    .map_err(error)
            },
            |local| local.workspace_files(root),
        )
    }
    fn search(&self, root: &Path, q: &str, limit: usize) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.query(
            root,
            |view| view.search(q, limit).map(Some).map_err(error),
            |local| local.search(root, q, limit),
        )
    }
    fn context(
        &self,
        root: &Path,
        request: &GraphContextRequest,
    ) -> Result<GraphContext, ForgeError> {
        self.context_for(root, request, None)
    }
    fn context_at(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: &SymbolInfo,
    ) -> Result<GraphContext, ForgeError> {
        self.context_for(root, request, Some(location))
    }
    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError> {
        self.impact_for(root, symbol, None, depth)
    }
    fn impact_at(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        self.impact_for(root, &location.name, Some(location), depth)
    }
    fn symbols_in_file(&self, root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.check_root(root)?;
        file_symbols(root, path)
    }
    fn file_imports(&self, root: &Path) -> Result<Vec<crate::FileImport>, ForgeError> {
        self.query(
            root,
            |view| view.imports().map(Some).map_err(error),
            |_| {
                let paths = workspace_files(root)?;
                crate::imports::compute_file_imports(root, &paths)
            },
        )
    }
}
