//! CodeGraph owns .codegraph/. Only its documented commands touch its database.
use super::*;
use forge_codegraph::{
    GraphCapabilities, GraphContext, GraphContextRequest, GraphDescriptor, GraphStatus,
    ImpactReport, ImpactedFile, LocalCodeGraphProvider, QueryMetadata, ReferenceInfo, SymbolInfo,
};
use forge_environment::{ProcessSpec, ProcessSupervisor};
use serde_json::Value;
use std::collections::BTreeMap;

type Notify = Box<dyn Fn(&[String]) + Send + Sync>;

struct Relations {
    symbol: SymbolInfo,
    references: Vec<(usize, ReferenceInfo)>,
    truncated: bool,
}

fn changed() -> ForgeError {
    ForgeError::InvalidInput("符号位置已变化，请重新搜索并选择定义".into())
}

fn coordinate(value: &Value) -> Result<u32, ForgeError> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(invalid)
}

pub(super) struct ExternalGraph {
    root: PathBuf,
    metadata: Mutex<QueryMetadata>,
    notify: OnceLock<Notify>,
    fallback: LocalCodeGraphProvider,
}

pub(super) fn initialized(root: &Path) -> bool {
    let db = root.join(".codegraph/codegraph.db");
    db.is_file() && db.canonicalize().is_ok_and(|p| p == db)
}

fn invalid() -> ForgeError {
    ForgeError::InvalidInput("CodeGraph 未就绪或返回的工程范围不匹配".into())
}

impl ExternalGraph {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root,
            metadata: Mutex::new(QueryMetadata {
                source_snapshot: None,
                graph_revision: 0,
                providers: vec!["codegraph".into()],
                freshness: GraphFreshness::Unknown,
                incomplete_reasons: vec![],
            }),
            notify: OnceLock::new(),
            fallback: LocalCodeGraphProvider::new(),
        }
    }

    pub(super) fn set_notifier(&self, notify: impl Fn(&[String]) + Send + Sync + 'static) {
        let _ = self.notify.set(Box::new(notify));
    }

    fn run(&self, args: &[&str], timeout: u64) -> Result<String, ForgeError> {
        if self.root.join(".codegraph").is_symlink()
            || self.root.join(".codegraph/codegraph.db").is_symlink()
            || self.root.canonicalize()? != self.root
        {
            return Err(invalid());
        }
        let spec = ProcessSpec::new(
            "codegraph",
            args.iter().map(|s| s.to_string()).collect(),
            self.root.clone(),
            timeout,
        );
        // The synchronous provider is used from both NSH and Tokio tasks.
        let output = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(ProcessSupervisor::in_memory().run(spec))
                .map_err(|e| ForgeError::Command(e.to_string()))
        })
        .join()
        .map_err(|_| ForgeError::Command("CodeGraph 运行中断".into()))??;
        if output.exit_code != Some(0) {
            return Err(ForgeError::Command(format!(
                "codegraph {}: {}",
                args[0],
                output.stderr.chars().take(300).collect::<String>()
            )));
        }
        Ok(output.stdout)
    }

    fn status(&self) -> Result<Value, ForgeError> {
        if !initialized(&self.root) {
            return Err(invalid());
        }
        let status: Value = serde_json::from_str(&self.run(
            &["status", "--json", self.root.to_str().ok_or_else(invalid)?],
            30,
        )?)?;
        let project =
            Path::new(status["projectPath"].as_str().ok_or_else(invalid)?).canonicalize()?;
        let index = Path::new(status["indexPath"].as_str().ok_or_else(invalid)?).canonicalize()?;
        if status["initialized"] != true
            || project != self.root
            || index != self.root.join(".codegraph")
            || !status["worktreeMismatch"].is_null()
            || status["rebuildInProgress"] == true
        {
            return Err(invalid());
        }
        Ok(status)
    }

    pub(super) fn refresh(&self, init: bool, rebuild: bool) -> Result<GraphStatus, ForgeError> {
        let path = self.root.to_str().ok_or_else(invalid)?;
        let status = if init && !initialized(&self.root) {
            self.run(&["init", "--yes", "--local-only", path], 300)?;
            self.status()?
        } else {
            self.status()?;
            self.run(
                &[if rebuild { "index" } else { "sync" }, "--quiet", path],
                300,
            )?;
            self.status()?
        };
        if status["index"]["state"] != "complete"
            || ["added", "removed", "modified"]
                .iter()
                .any(|k| status["pendingChanges"][k].as_u64().unwrap_or(0) > 0)
        {
            return Err(invalid());
        }
        let files = status["fileCount"].as_u64().ok_or_else(invalid)? as usize;
        let symbols = status["nodeCount"].as_u64().ok_or_else(invalid)? as usize;
        let skipped = ["filesWithParseErrors", "filesOverSizeLimit"]
            .iter()
            .map(|k| status["index"][k].as_u64().unwrap_or(0) as usize)
            .sum();
        let stamp = status["lastIndexed"].as_str().unwrap_or_default();
        let hash = blake3::hash(stamp.as_bytes());
        let revision =
            u64::from_le_bytes(hash.as_bytes()[..8].try_into().unwrap()) & ((1 << 53) - 1);
        let metadata = QueryMetadata {
            source_snapshot: Some(stamp.into()),
            providers: vec!["codegraph".into()],
            graph_revision: revision,
            freshness: if skipped > 0 {
                GraphFreshness::PartiallyStale
            } else {
                GraphFreshness::Current
            },
            incomplete_reasons: if skipped > 0 {
                vec![format!("{skipped} 个文件未能解析")]
            } else {
                vec![]
            },
        };
        *self.metadata.lock().unwrap() = metadata.clone();
        Ok(GraphStatus {
            metadata,
            files,
            symbols: symbols.saturating_sub(files),
            skipped,
            updated_at: now_millis(),
            changed: 0,
        })
    }

    fn check_root(&self, root: &Path) -> Result<(), ForgeError> {
        if root != self.root || root.canonicalize()? != self.root {
            return Err(invalid());
        }
        Ok(())
    }

    fn checked_path(&self, relative: &str) -> Result<PathBuf, ForgeError> {
        let path = self.root.join(relative);
        if relative.is_empty()
            || relative
                .split(['/', '\\'])
                .any(|s| matches!(s, "" | "." | ".."))
            || forge_codegraph::excluded_path(Path::new(relative))
            || !path.is_file()
            || path.canonicalize()? != path
        {
            return Err(invalid());
        }
        Ok(path)
    }

    fn query(&self, root: &Path, verb: &str, args: &[&str]) -> Result<Value, ForgeError> {
        if root != self.root
            || self.metadata.lock().unwrap().providers == ["local"]
            || !initialized(root)
        {
            return Err(invalid());
        }
        let path = root.to_str().ok_or_else(invalid)?;
        let mut argv = vec![verb, "--json", "--path", path];
        argv.extend_from_slice(args);
        Ok(serde_json::from_str(&self.run(&argv, 12)?)?)
    }

    fn lookup(
        &self,
        root: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SymbolInfo>, ForgeError> {
        // CodeGraph 1.6 accepts an empty positional query, including for projects
        // that only contain types or constants. File and import nodes can crowd
        // out real declarations, so allow headroom before trimming the page.
        let reply = self.query(
            root,
            "query",
            &["--limit", &(limit * 2 + 16).to_string(), "--", query],
        )?;
        let mut out = vec![];
        for row in reply.as_array().ok_or_else(invalid)? {
            let node = &row["node"];
            if node["kind"] == "file" || node["kind"] == "import" {
                continue;
            }
            let path = node["filePath"].as_str().ok_or_else(invalid)?;
            self.checked_path(path)?;
            let line = coordinate(&node["startLine"])?;
            let end_line = coordinate(&node["endLine"])?;
            if end_line < line {
                return Err(invalid());
            }
            out.push(SymbolInfo {
                name: node["name"].as_str().ok_or_else(invalid)?.into(),
                kind: node["kind"].as_str().ok_or_else(invalid)?.into(),
                path: path.into(),
                line,
                end_line,
                signature: node["signature"].as_str().unwrap_or_default().into(),
                stable_key: node["id"].as_str().ok_or_else(invalid)?.into(),
            });
            if out.len() >= limit {
                break;
            }
        }
        if query.is_empty() && out.is_empty() {
            return self.lookup(
                root,
                "kind:function kind:method kind:class kind:struct",
                limit,
            );
        }
        Ok(out)
    }

    fn in_file(&self, root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        // The CLI's path filter accepts suffixes as well as exact matches.
        let filter = format!("path:{}", serde_json::to_string(path)?);
        let mut symbols = self.lookup(root, &filter, 4096)?;
        symbols.retain(|s| s.path == path);
        symbols.sort_by_key(|s| s.line);
        Ok(symbols)
    }

    fn local_symbol(&self, location: &SymbolInfo) -> Result<SymbolInfo, ForgeError> {
        // Local keys describe syntax; CodeGraph uses opaque IDs and may also
        // classify a local function as a method. Convert via exact coordinates.
        self.fallback
            .symbols_in_file(&self.root, &location.path)?
            .into_iter()
            .find(|s| s.name == location.name && s.line == location.line)
            .ok_or_else(changed)
    }

    fn resolve(&self, root: &Path, name: &str) -> Result<SymbolInfo, ForgeError> {
        let mut hits = self
            .search(root, name, 100)?
            .into_iter()
            .filter(|s| s.name == name);
        let first = hits
            .next()
            .ok_or_else(|| ForgeError::InvalidInput(format!("symbol not found: {name}")))?;
        if hits.next().is_some() {
            return Err(ForgeError::InvalidInput(format!(
                "同名符号 {name}，请指定文件和行号"
            )));
        }
        Ok(first)
    }

    fn relations(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<Option<Relations>, ForgeError> {
        self.check_root(root)?;
        self.checked_path(&location.path)?;
        if location.line == 0 || location.name.is_empty() || location.stable_key.is_empty() {
            return Err(changed());
        }
        let hits = match self.in_file(root, &location.path) {
            Ok(hits) => hits,
            Err(error) => {
                self.offline(&error);
                return Ok(None);
            }
        };
        // Impact's definition omits endLine and signature. Only the indexed
        // symbol supplies the range; callers supply an identity to reselect.
        let mut candidates = hits
            .into_iter()
            .filter(|hit| hit.name == location.name && hit.line == location.line);
        let symbol = if location
            .stable_key
            .starts_with(&format!("{}::", location.path))
        {
            if self.local_symbol(location)?.stable_key != location.stable_key {
                return Err(changed());
            }
            let Some(symbol) = candidates.next() else {
                return Ok(None);
            };
            if candidates.next().is_some() {
                return Err(changed());
            }
            symbol
        } else {
            candidates
                .find(|hit| hit.stable_key == location.stable_key && hit.kind == location.kind)
                .ok_or_else(changed)?
        };
        let depth = depth.clamp(1, 4);
        let data = match self.query(
            root,
            "impact",
            &[
                "--depth",
                &depth.to_string(),
                "--file",
                &symbol.path,
                "--",
                &symbol.name,
            ],
        ) {
            Ok(data) => data,
            Err(error) => {
                self.offline(&error);
                return Ok(None);
            }
        };
        let definition = data["definitions"]
            .as_array()
            .and_then(|items| {
                items.iter().find(|d| {
                    let node = &d["definition"];
                    node["filePath"] == symbol.path
                        && node["startLine"] == symbol.line
                        && node["name"] == symbol.name
                        && node["id"] == symbol.stable_key
                        && node["kind"] == symbol.kind
                })
            })
            .ok_or_else(changed)?;
        let mut truncated = data["truncated"] == true || definition["truncated"] == true;
        let mut references = Vec::new();
        let edges = definition["edges"].as_array().ok_or_else(invalid)?;
        let mut reached = BTreeMap::from([(symbol.stable_key.as_str(), (0, "definition", None))]);
        // The CLI reports incoming calls/imports and outgoing containment.
        // Expand one level at a time so cycles and unordered edges give the
        // shortest distance from this definition, never a namesake's union.
        for distance in 1..=depth {
            let previous = reached.len();
            for edge in edges {
                let source = edge["source"].as_str().ok_or_else(invalid)?;
                let target = edge["target"].as_str().ok_or_else(invalid)?;
                let kind = edge["kind"].as_str().ok_or_else(invalid)?;
                let (from, to) = if kind == "contains" {
                    (source, target)
                } else {
                    (target, source)
                };
                if reached
                    .get(from)
                    .is_some_and(|(level, _, _)| *level == distance - 1)
                {
                    reached
                        .entry(to)
                        .or_insert((distance, kind, coordinate(&edge["line"]).ok()));
                }
            }
            if reached.len() == previous {
                break;
            }
        }
        for node in definition["affected"].as_array().ok_or_else(invalid)? {
            let id = node["id"].as_str().ok_or_else(invalid)?;
            if id == symbol.stable_key {
                continue;
            }
            let Some(&(distance, kind, call_site)) = reached.get(id) else {
                truncated = true;
                continue;
            };
            let path = node["filePath"].as_str().ok_or_else(invalid)?;
            self.checked_path(path)?;
            references.push((
                distance,
                ReferenceInfo {
                    path: path.into(),
                    line: call_site.unwrap_or(coordinate(&node["startLine"])?),
                    snippet: node["name"].as_str().ok_or_else(invalid)?.into(),
                    relation: kind.into(),
                },
            ));
        }
        references.sort_by_key(|(distance, _)| *distance);
        drop(reached);
        Ok(Some(Relations {
            symbol,
            references,
            truncated,
        }))
    }

    fn offline(&self, error: &ForgeError) {
        let mut meta = self.metadata.lock().unwrap();
        if meta.providers == ["local"] {
            return;
        }
        meta.freshness = GraphFreshness::Stale;
        meta.providers = vec!["local".into()];
        meta.incomplete_reasons = vec![format!("CodeGraph：{error}，使用本地文件")];
        drop(meta);
        if let Some(notify) = self.notify.get() {
            notify(&[]);
        }
    }

    fn freshness(&self) -> Result<String, ForgeError> {
        Ok(serde_json::to_value(self.metadata().freshness)?
            .as_str()
            .ok_or_else(invalid)?
            .to_owned())
    }
}

impl CodeGraphProvider for ExternalGraph {
    fn descriptor(&self) -> GraphDescriptor {
        GraphDescriptor {
            id: "codegraph".into(),
            name: "CodeGraph".into(),
            version: "CLI JSON".into(),
        }
    }
    fn capabilities(&self) -> GraphCapabilities {
        GraphCapabilities {
            symbols: true,
            references: true,
            callers: false,
            tests: false,
            impact: true,
            incremental: true,
        }
    }
    fn metadata(&self) -> QueryMetadata {
        self.metadata.lock().unwrap().clone()
    }
    fn invalidate(&self, paths: &[String]) {
        self.metadata.lock().unwrap().freshness = GraphFreshness::Stale;
        if let Some(notify) = self.notify.get() {
            notify(paths);
        }
    }
    fn workspace_files(&self, root: &Path) -> Result<Vec<String>, ForgeError> {
        self.check_root(root)?;
        forge_codegraph::workspace_files(root)
    }
    fn search(
        &self,
        root: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.check_root(root)?;
        self.lookup(root, query.trim(), limit.clamp(1, 101))
            .or_else(|e| {
                self.offline(&e);
                self.fallback.search(root, query, limit)
            })
    }
    fn symbols_in_file(&self, root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.check_root(root)?;
        self.checked_path(path)?;
        match self.in_file(root, path) {
            Ok(hits) if !hits.is_empty() => return Ok(hits),
            Ok(_) => (),
            Err(error) => self.offline(&error),
        }
        self.fallback.symbols_in_file(root, path)
    }
    fn context(
        &self,
        root: &Path,
        request: &GraphContextRequest,
    ) -> Result<GraphContext, ForgeError> {
        let location = self.resolve(root, &request.symbol)?;
        self.context_at(root, request, &location)
    }
    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError> {
        self.impact_at(root, &self.resolve(root, symbol)?, depth)
    }
    fn context_at(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: &SymbolInfo,
    ) -> Result<GraphContext, ForgeError> {
        if request.symbol != location.name {
            return Err(invalid());
        }
        let Some(Relations {
            symbol,
            references,
            mut truncated,
        }) = self.relations(root, location, 1)?
        else {
            return self
                .fallback
                .context_at(root, request, &self.local_symbol(location)?);
        };
        let consumers: Vec<_> = references.into_iter().map(|(_, r)| r).collect();
        let path = self.checked_path(&symbol.path)?;
        if path.metadata()?.len() > 4 * 1024 * 1024 {
            return Err(invalid());
        }
        let text = fs::read_to_string(path)?;
        let length = (symbol.end_line - symbol.line) as usize + 1;
        let budget = request.max_tokens.unwrap_or(2000).min(40000) * 4;
        let excerpt = text
            .lines()
            .skip((symbol.line - 1) as usize)
            .take(length.min(100))
            .collect::<Vec<_>>()
            .join("\n");
        if !excerpt.contains(&symbol.name) {
            return Err(changed());
        }
        truncated |= length > 100 || excerpt.chars().count() > budget;
        let tests = consumers
            .iter()
            .filter(|r| forge_codegraph::is_test_path(&r.path))
            .cloned()
            .collect();
        Ok(GraphContext {
            signature: symbol.signature.clone(),
            symbol,
            definition: excerpt.chars().take(budget).collect(),
            contracts: vec![],
            related_symbols: vec![],
            consumers,
            dependencies: vec![],
            tests,
            freshness: self.freshness()?,
            truncated,
        })
    }
    fn impact_at(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        let Some(Relations {
            symbol,
            references,
            truncated,
        }) = self.relations(root, location, depth)?
        else {
            return self
                .fallback
                .impact_at(root, &self.local_symbol(location)?, depth);
        };
        let mut paths = BTreeMap::new();
        for (distance, r) in references {
            paths.entry(r.path.clone()).or_insert(ImpactedFile {
                path: r.path,
                distance,
                reason: format!("CodeGraph {}: {}", r.relation, r.snippet),
            });
        }
        let tests = paths
            .keys()
            .filter(|p| forge_codegraph::is_test_path(p))
            .cloned()
            .collect();
        let mut affected_files: Vec<_> = paths.into_values().collect();
        affected_files.sort_by_key(|file| file.distance);
        Ok(ImpactReport {
            symbol,
            total_files: affected_files.len(),
            affected_files,
            tests,
            truncated,
            freshness: self.freshness()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("forge-external-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).unwrap();
            fs::write(
                path.join("lib.rs"),
                "pub fn beta() -> u32 { 1 }\npub fn alpha() -> u32 { beta() }\n",
            )
            .unwrap();
            fs::write(
                path.join("main.rs"),
                "use crate::lib::alpha;\nfn main() { alpha(); }\n",
            )
            .unwrap();
            fs::write(path.join("other.rs"),"struct A;\nimpl A {\n pub fn same() {}\n}\nstruct B;\nimpl B {\n pub fn same() {}\n}\n").unwrap();
            Self(path.canonicalize().unwrap())
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn offline_notifies_once_and_maps_an_external_key_to_the_selected_local_line() {
        let fixture = Fixture::new();
        let root = &fixture.0;
        let graph = ExternalGraph::new(root.clone());
        let events = Arc::new(AtomicUsize::new(0));
        let count = events.clone();
        graph.set_notifier(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let selected = SymbolInfo {
            name: "same".into(),
            kind: "method".into(),
            path: "other.rs".into(),
            line: 7,
            end_line: 999,
            signature: "()".into(),
            stable_key: "method:2".into(),
        };
        let request = GraphContextRequest {
            symbol: "same".into(),
            ..Default::default()
        };
        let context = graph.context_at(root, &request, &selected).unwrap();
        assert_eq!(context.symbol.line, 7);
        assert_ne!(context.symbol.stable_key, selected.stable_key);
        assert_eq!(
            graph.impact_at(root, &selected, 1).unwrap().symbol,
            context.symbol
        );
        assert_eq!(graph.search(root, "same", 8).unwrap().len(), 2);
        assert_eq!(events.load(Ordering::Relaxed), 1);
        assert_eq!(graph.metadata().providers, ["local"]);
        assert!(graph.search(root.parent().unwrap(), "same", 1).is_err());
        assert!(graph.workspace_files(root.parent().unwrap()).is_err());
        assert!(graph.symbols_in_file(root, "../other.rs").is_err());
    }

    #[test]
    #[ignore = "requires installed CodeGraph CLI"]
    fn real_cli_trusts_indexed_ranges_and_returns_distances_for_the_selected_definition() {
        let fixture = Fixture::new();
        let root = &fixture.0;
        let graph = ExternalGraph::new(root.clone());
        graph.refresh(true, false).unwrap();
        let symbols = graph.search(root, "", 50).unwrap();
        let beta = symbols.iter().find(|hit| hit.name == "beta").unwrap();
        let request = GraphContextRequest {
            symbol: beta.name.clone(),
            ..Default::default()
        };
        let mut client = beta.clone();
        client.signature = "forged signature".into();
        client.end_line = u32::MAX;
        let context = graph.context_at(root, &request, &client).unwrap();
        assert_eq!(&context.symbol, beta);
        assert_eq!(context.signature, beta.signature);
        assert_eq!(context.freshness, "current");
        assert!(!context.definition.contains("alpha"));
        let report = graph.impact_at(root, &client, 2).unwrap();
        assert_eq!(&report.symbol, beta);
        assert_eq!(report.freshness, "current");
        assert_eq!(
            report
                .affected_files
                .iter()
                .map(|file| (file.path.as_str(), file.distance))
                .collect::<Vec<_>>(),
            [("lib.rs", 1), ("main.rs", 2)]
        );
        client.stable_key = "unrelated".into();
        assert!(graph.context_at(root, &request, &client).is_err());
        let same = graph
            .symbols_in_file(root, "other.rs")
            .unwrap()
            .into_iter()
            .find(|s| s.name == "same" && s.line == 7)
            .unwrap();
        let request = GraphContextRequest {
            symbol: "same".into(),
            ..Default::default()
        };
        let context = graph.context_at(root, &request, &same).unwrap();
        assert_eq!(context.symbol.line, 7);
        assert!(symbols.contains(&context.symbol));
        let local = graph.local_symbol(&same).unwrap();
        assert_ne!(local.stable_key, same.stable_key);
        assert_eq!(
            graph.context_at(root, &request, &local).unwrap().symbol,
            same
        );
        assert_eq!(graph.metadata().providers, ["codegraph"]);
        fs::rename(root.join(".codegraph"), root.join("offline")).unwrap();
        assert_eq!(graph.impact_at(root, &same, 2).unwrap().symbol.line, 7);
        assert_eq!(graph.metadata().providers, ["local"]);
    }
}
