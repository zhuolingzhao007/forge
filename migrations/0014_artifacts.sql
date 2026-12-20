-- Forge 2.0 Section 6: content-addressed artifact metadata. Bytes live under
-- <data_dir>/objects/b3/<first two hex>/<rest>; this table indexes content_ids.
CREATE TABLE IF NOT EXISTS artifacts (
    id TEXT PRIMARY KEY,
    content_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_artifacts_content_kind
ON artifacts(content_id, kind);

CREATE TABLE IF NOT EXISTS artifact_references (
    artifact_id TEXT NOT NULL,
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (artifact_id, owner_kind, owner_id),
    FOREIGN KEY (artifact_id) REFERENCES artifacts(id)
);

CREATE INDEX IF NOT EXISTS idx_artifact_refs_owner
ON artifact_references(owner_kind, owner_id);
