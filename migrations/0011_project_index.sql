CREATE TABLE IF NOT EXISTS project_index_meta (
    project_id TEXT PRIMARY KEY,
    root TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 0,
    fingerprint TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS indexed_files (
    project_id TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    language TEXT,
    component_id TEXT,
    indexed_at INTEGER NOT NULL,
    PRIMARY KEY(project_id, relative_path)
);

CREATE TABLE IF NOT EXISTS project_components (
    project_id TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    root TEXT NOT NULL,
    language TEXT,
    manifest TEXT,
    PRIMARY KEY(project_id, id)
);

CREATE TABLE IF NOT EXISTS project_symbols (
    project_id TEXT NOT NULL,
    path TEXT NOT NULL,
    line INTEGER NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    container TEXT,
    PRIMARY KEY(project_id, path, line, name)
);

CREATE INDEX IF NOT EXISTS idx_symbols_name ON project_symbols(project_id, name);

CREATE TABLE IF NOT EXISTS project_dependencies (
    project_id TEXT NOT NULL,
    from_path TEXT NOT NULL,
    to_ref TEXT NOT NULL,
    kind TEXT NOT NULL,
    PRIMARY KEY(project_id, from_path, to_ref, kind)
);
