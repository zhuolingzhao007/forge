CREATE TABLE IF NOT EXISTS knowledge_dependencies (
    knowledge_id TEXT NOT NULL,
    dependency_path TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY(knowledge_id, dependency_path)
);

CREATE TABLE IF NOT EXISTS knowledge_invalidations (
    knowledge_id TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_knowledge_deps_path ON knowledge_dependencies(dependency_path);
