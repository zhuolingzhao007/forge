-- Context Mode: local per-workspace index keeping large tool output out of the model context.
CREATE TABLE IF NOT EXISTS context_sources (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    label TEXT NOT NULL,
    kind TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    chunks INTEGER NOT NULL,
    returned_bytes INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_context_sources_scope ON context_sources(scope);

CREATE TABLE IF NOT EXISTS context_chunks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    chunk_index INTEGER NOT NULL,
    start_line INTEGER NOT NULL DEFAULT 1,
    content TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY(source_id) REFERENCES context_sources(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_context_chunks_scope ON context_chunks(scope);
CREATE INDEX IF NOT EXISTS idx_context_chunks_source ON context_chunks(source_id);
