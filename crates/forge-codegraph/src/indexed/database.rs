use super::*;
use forge_domain::now_millis;
use rusqlite::ErrorCode;

// Increment for changes to extraction rules or the disposable cache format.
const FORMAT: i64 = 2;
const BATCH: usize = 64;
const GRAPH_FILES: [&str; 4] = [
    "graph.db-wal",
    "graph.db-shm",
    "graph.db-journal",
    "graph.db",
];
const CORRUPT_PREFIX: &str = "graph.db.corrupt-";

pub(super) fn error(err: rusqlite::Error) -> ForgeError {
    ForgeError::Storage(format!("graph.db: {err}"))
}

pub(super) fn reader(cache: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        cache.join("graph.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
}

pub(super) fn active(db: &Connection, root: &Path) -> rusqlite::Result<Option<(i64, GraphStatus)>> {
    db.query_row(
        "SELECT generation,revision,snapshot,files,symbols,skipped,updated_at FROM publication
                   WHERE id=1 AND root=? AND format=?",
        params![root.to_string_lossy(), FORMAT],
        |row| {
            let mut status = GraphStatus::empty();
            status.metadata.graph_revision = row.get(1)?;
            status.metadata.source_snapshot = Some(row.get(2)?);
            status.metadata.freshness = GraphFreshness::Current;
            status.files = row.get(3)?;
            status.symbols = row.get(4)?;
            status.skipped = row.get(5)?;
            status.updated_at = row.get(6)?;
            if status.skipped > 0 {
                status.metadata.incomplete_reasons.push(format!(
                    "{} unsupported, oversized or non-text files skipped",
                    status.skipped
                ));
            }
            Ok((row.get(0)?, status))
        },
    )
    .optional()
}

pub(super) fn published(cache: &Path, root: &Path) -> Option<GraphStatus> {
    let db = reader(cache).ok()?;
    active(&db, root).ok().flatten().map(|(_, status)| status)
}

fn writer(cache: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(cache.join("graph.db"))?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS publication(
            id INTEGER PRIMARY KEY CHECK(id=1), root TEXT NOT NULL, format INTEGER NOT NULL,
            generation INTEGER NOT NULL, revision INTEGER NOT NULL, snapshot TEXT NOT NULL,
            files INTEGER NOT NULL, symbols INTEGER NOT NULL, skipped INTEGER NOT NULL, updated_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS files(
            generation INTEGER NOT NULL, path TEXT NOT NULL, hash TEXT NOT NULL,
            PRIMARY KEY(generation,path)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS symbols(
            generation INTEGER NOT NULL, path TEXT NOT NULL, line INTEGER NOT NULL,
            name TEXT NOT NULL, kind TEXT NOT NULL, end_line INTEGER NOT NULL,
            signature TEXT NOT NULL, stable_key TEXT NOT NULL, folded TEXT NOT NULL,
            PRIMARY KEY(generation,path,line),
            FOREIGN KEY(generation,path) REFERENCES files ON DELETE CASCADE) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS by_name ON symbols(generation,name,path,line);
        CREATE INDEX IF NOT EXISTS by_folded ON symbols(generation,folded,path,line,name);
        CREATE TABLE IF NOT EXISTS identifiers(
            generation INTEGER NOT NULL, path TEXT NOT NULL, name TEXT NOT NULL,
            PRIMARY KEY(generation,path,name),
            FOREIGN KEY(generation,path) REFERENCES files ON DELETE CASCADE) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS by_identifier ON identifiers(generation,name,path);
        CREATE TABLE IF NOT EXISTS imports(
            generation INTEGER NOT NULL, src_path TEXT NOT NULL, line INTEGER NOT NULL, spec TEXT NOT NULL,
            PRIMARY KEY(generation,src_path,line,spec),
            FOREIGN KEY(generation,src_path) REFERENCES files ON DELETE CASCADE) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS by_import_src ON imports(generation,src_path);")?;
    let journal: String = db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    let foreign_keys: bool = db.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    let synchronous: i64 = db.query_row("PRAGMA synchronous", [], |row| row.get(0))?;
    if !journal.eq_ignore_ascii_case("wal") || !foreign_keys || synchronous != 1 {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "graph.db requires WAL, foreign_keys and NORMAL, got {journal}, {foreign_keys}, {synchronous}"
        )));
    }
    Ok(db)
}

pub(super) fn hashes(
    db: &Connection,
    generation: i64,
) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut stmt = db.prepare("SELECT path,hash FROM files WHERE generation=?")?;
    let rows = stmt.query_map([generation], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

struct Change {
    path: String,
    hash: String,
    symbols: Vec<SymbolInfo>,
    references: BTreeSet<String>,
    imports: Vec<crate::FileImport>,
}

impl Change {
    fn parse(path: String, hash: String, text: Option<String>) -> Self {
        let mut symbols = Vec::new();
        let mut references = BTreeSet::new();
        let mut imports = Vec::new();
        if let Some(text) = text {
            if let Some(file) = source::source_file(&path, &text) {
                symbols = extract_symbols(&file);
                provider::visit_references(&file, &symbols, |name| {
                    if !references.contains(name) {
                        references.insert(name.to_owned());
                    }
                });
                imports = crate::imports::extract_imports_from_text(&path, &text);
            }
        }
        Self {
            path,
            hash,
            symbols,
            references,
            imports,
        }
    }
}

fn write_changes(db: &Connection, generation: i64, changes: &[Change]) -> rusqlite::Result<()> {
    let mut file =
        db.prepare_cached("INSERT OR REPLACE INTO files(generation,path,hash) VALUES (?,?,?)")?;
    let mut symbol = db.prepare_cached("INSERT INTO symbols(generation,path,line,name,kind,end_line,signature,stable_key,folded) VALUES (?,?,?,?,?,?,?,?,?)")?;
    let mut reference =
        db.prepare_cached("INSERT INTO identifiers(generation,path,name) VALUES (?,?,?)")?;
    let mut import =
        db.prepare_cached("INSERT INTO imports(generation,src_path,line,spec) VALUES (?,?,?,?)")?;
    for change in changes {
        file.execute(params![generation, change.path, change.hash])?;
        for s in &change.symbols {
            symbol.execute(params![
                generation,
                s.path,
                s.line,
                s.name,
                s.kind,
                s.end_line,
                s.signature,
                s.stable_key,
                s.name.to_ascii_lowercase()
            ])?;
        }
        for name in &change.references {
            reference.execute(params![generation, change.path, name])?;
        }
        for item in &change.imports {
            import.execute(params![generation, change.path, item.line, item.spec])?;
        }
    }
    Ok(())
}

enum RefreshError {
    Corrupt(ForgeError),
    Other(ForgeError),
}

impl From<rusqlite::Error> for RefreshError {
    fn from(err: rusqlite::Error) -> Self {
        match err.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Self::Corrupt(error(err)),
            _ => Self::Other(error(err)),
        }
    }
}

impl From<ForgeError> for RefreshError {
    fn from(err: ForgeError) -> Self {
        Self::Other(err)
    }
}

// The project lock is held and the failed SQLite connection has closed. Move
// the sidecars first so a new database cannot inherit an old journal on retry.
fn isolate_corrupt_graph(cache: &Path) -> std::io::Result<()> {
    let directory = cache.join(format!("{CORRUPT_PREFIX}{}", uuid::Uuid::new_v4()));
    fs::create_dir(&directory)?;
    for name in GRAPH_FILES {
        match fs::rename(cache.join(name), directory.join(name)) {
            Err(err) if name != "graph.db" && err.kind() == std::io::ErrorKind::NotFound => {}
            result => result?,
        }
    }
    Ok(())
}

// A linked file is not disposable: opening it as the graph could modify a
// different database before SQLite reports anything about its contents.
fn check_graph_files(cache: &Path) -> Result<(), ForgeError> {
    for name in GRAPH_FILES {
        let metadata = match cache.join(name).symlink_metadata() {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.into()),
        };
        if !metadata.is_file() {
            return Err(ForgeError::InvalidInput(format!(
                "expected a regular file: {name}"
            )));
        }
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::nlink(&metadata) != 1 {
            return Err(ForgeError::InvalidInput(format!(
                "shared graph file: {name}"
            )));
        }
    }
    Ok(())
}

pub(super) fn refresh(
    cache: &Path,
    root: &Path,
    paths: &[String],
    rebuild: bool,
    known_revision: u64,
    progress: &mut impl FnMut(&GraphProgress) -> bool,
) -> Result<GraphStatus, ForgeError> {
    check_graph_files(cache)?;
    let mut run = || refresh_once(cache, root, paths, rebuild, known_revision, progress);
    let mut result = run();
    if rebuild && matches!(result, Err(RefreshError::Corrupt(_))) {
        isolate_corrupt_graph(cache)?;
        result = run();
    }
    result.map_err(|err| match err {
        RefreshError::Corrupt(err) | RefreshError::Other(err) => err,
    })
}

fn refresh_once(
    cache: &Path,
    root: &Path,
    paths: &[String],
    rebuild: bool,
    known_revision: u64,
    progress: &mut impl FnMut(&GraphProgress) -> bool,
) -> Result<GraphStatus, RefreshError> {
    let mut db = writer(cache)?;
    let previous = active(&db, root)?;
    let (current, revision): (i64, u64) = db
        .query_row(
            "SELECT generation,revision FROM publication WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    let revision = revision.max(known_revision);
    let staging = rebuild || previous.is_none();
    let generation = if staging { current + 1 } else { current };
    // Interrupted staged batches never become visible, including on first open.
    db.execute("DELETE FROM files WHERE generation<>?", [current])?;
    let mut indexed = if staging {
        BTreeMap::new()
    } else {
        hashes(&db, current)?
    };
    let mut selection = paths
        .iter()
        .map(|path| source::relative(path))
        .collect::<Result<Vec<_>, _>>()?;
    if staging
        || selection.iter().any(|p| {
            matches!(
                Path::new(p).file_name().and_then(|p| p.to_str()),
                Some(".gitignore" | ".ignore")
            )
        })
    {
        selection.clear();
    }
    let mut files = source::selected_files(root, &selection)?;
    if let Ok(directory) = cache
        .canonicalize()
        .map_err(ForgeError::from)?
        .strip_prefix(root)
    {
        files.retain(|path| {
            let Ok(path) = Path::new(path).strip_prefix(directory) else {
                return true;
            };
            let path = path.to_string_lossy();
            !GRAPH_FILES.contains(&path.as_ref())
                && path != "graph.lock"
                && !path.starts_with(CORRUPT_PREFIX)
        });
    }
    let mut removed = indexed
        .keys()
        .filter(|path| {
            selection.is_empty() || selection.iter().any(|p| Path::new(path).starts_with(p))
        })
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut changes = Vec::new();
    let mut changed = 0;
    let mut p = GraphProgress {
        processed: 0,
        total: files.len(),
        path: String::new(),
    };
    for path in files {
        p.path.clone_from(&path);
        if !progress(&p) {
            return Err(ForgeError::Other("graph update cancelled".into()).into());
        }
        p.processed += 1;
        removed.remove(&path);
        let text = if language_for(Path::new(&path)).is_some() {
            source::read_source(root, &path)?
        } else {
            None
        };
        let digest = text
            .as_deref()
            .map(source::content_hash)
            .unwrap_or_default();
        if indexed.get(&path) == Some(&digest) {
            continue;
        }
        indexed.insert(path.clone(), digest.clone());
        changes.push(Change::parse(path, digest, text));
        changed += 1;
        if staging && changes.len() >= BATCH {
            let tx = db.transaction()?;
            write_changes(&tx, generation, &changes)?;
            tx.commit()?;
            changes.clear();
        }
    }
    changed += removed.len();
    for path in &removed {
        indexed.remove(path);
    }
    if !progress(&p) {
        return Err(ForgeError::Other("graph update cancelled".into()).into());
    }
    if changed == 0 && !staging {
        if let Some((_, status)) = previous {
            return Ok(status);
        }
    }
    let snapshot = source::fingerprint(&indexed);
    let skipped = indexed.values().filter(|hash| hash.is_empty()).count();
    let tx = db.transaction()?;
    for path in removed {
        tx.execute(
            "DELETE FROM files WHERE generation=? AND path=?",
            params![generation, path],
        )?;
    }
    write_changes(&tx, generation, &changes)?;
    let symbols: i64 = tx.query_row(
        "SELECT count(*) FROM symbols WHERE generation=?",
        [generation],
        |r| r.get(0),
    )?;
    let files: i64 = tx.query_row(
        "SELECT count(*) FROM files WHERE generation=?",
        [generation],
        |r| r.get(0),
    )?;
    if files as usize != indexed.len() {
        return Err(ForgeError::Storage("incomplete graph update".into()).into());
    }
    tx.execute("INSERT OR REPLACE INTO publication(id,root,format,generation,revision,snapshot,files,symbols,skipped,updated_at)
                VALUES(1,?,?,?,?,?,?,?,?,?)",params![root.to_string_lossy(),FORMAT,generation,revision+1,snapshot,indexed.len()-skipped,symbols,skipped,now_millis()])?;
    let (_, mut status) = active(&tx, root)?
        .ok_or_else(|| ForgeError::Storage("missing graph publication".into()))?;
    tx.commit()?;
    status.changed = changed;
    Ok(status)
}
