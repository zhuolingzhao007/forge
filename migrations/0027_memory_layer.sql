-- Memory layer: injection policy + trigger facets for experiences, and
-- immutable compiled playbook revisions per project.
ALTER TABLE experiences ADD COLUMN policy TEXT NOT NULL DEFAULT 'auto';
ALTER TABLE experiences ADD COLUMN facets_json TEXT NOT NULL DEFAULT '{}';

CREATE TABLE IF NOT EXISTS memory_playbooks (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    content TEXT NOT NULL,
    source_ids_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    UNIQUE(project_id, revision)
);

CREATE INDEX IF NOT EXISTS idx_memory_playbooks_project
ON memory_playbooks(project_id, revision DESC);
