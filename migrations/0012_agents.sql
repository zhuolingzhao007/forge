-- Forge 2.0 Batch 01: versioned Agent definitions.
CREATE TABLE IF NOT EXISTS agent_definitions (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    active_revision INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_revisions (
    agent_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    manifest_json TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    parent_revision INTEGER,
    source TEXT NOT NULL DEFAULT 'user',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (agent_id, revision),
    FOREIGN KEY (agent_id) REFERENCES agent_definitions(id)
);

CREATE INDEX IF NOT EXISTS idx_agent_revisions_agent
ON agent_revisions(agent_id, revision);
