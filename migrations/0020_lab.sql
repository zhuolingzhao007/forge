-- Forge Lab: isolated candidate source/build slots and versioned runtime bundles.
CREATE TABLE IF NOT EXISTS lab_candidates (
    id TEXT PRIMARY KEY,
    project_id TEXT,
    base_snapshot_id TEXT NOT NULL,
    layer_id TEXT,
    slot_path TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'created',
    manifest_json TEXT NOT NULL DEFAULT '{}',
    build_log_blob TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (base_snapshot_id) REFERENCES fabric_snapshots(id)
);

CREATE INDEX IF NOT EXISTS idx_lab_candidates_status
ON lab_candidates(status, created_at);

CREATE TABLE IF NOT EXISTS runtime_bundles (
    id TEXT PRIMARY KEY,
    candidate_id TEXT,
    target_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    label TEXT NOT NULL,
    version TEXT NOT NULL,
    manifest_json TEXT NOT NULL DEFAULT '{}',
    manifest_hash TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'candidate',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (target_id, revision),
    FOREIGN KEY (candidate_id) REFERENCES lab_candidates(id)
);

CREATE INDEX IF NOT EXISTS idx_runtime_bundles_target
ON runtime_bundles(target_id, revision DESC);
