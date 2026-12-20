-- Advanced Architecture Phase A: immutable content-addressed objects, project
-- snapshots, execution manifests and deterministic observations.
-- Content ids are stored as lowercase BLAKE3 hex TEXT to match the existing
-- artifacts table and object paths (objects/b3/...).

CREATE TABLE IF NOT EXISTS cas_objects (
    content_id TEXT PRIMARY KEY,
    object_kind TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    storage_kind TEXT NOT NULL DEFAULT 'uncompressed',
    created_at INTEGER NOT NULL,
    last_accessed_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_cas_objects_kind
ON cas_objects(object_kind, created_at);

CREATE TABLE IF NOT EXISTS cas_references (
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    content_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, content_id),
    FOREIGN KEY (content_id) REFERENCES cas_objects(content_id)
);

CREATE INDEX IF NOT EXISTS idx_cas_references_content
ON cas_references(content_id);

CREATE TABLE IF NOT EXISTS fabric_snapshots (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    root_tree TEXT NOT NULL,
    parent_id TEXT,
    source_kind TEXT NOT NULL,
    git_json TEXT NOT NULL DEFAULT 'null',
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    FOREIGN KEY (root_tree) REFERENCES cas_objects(content_id),
    FOREIGN KEY (parent_id) REFERENCES fabric_snapshots(id)
);

CREATE INDEX IF NOT EXISTS idx_fabric_snapshots_project
ON fabric_snapshots(project_id, created_at);

CREATE TABLE IF NOT EXISTS execution_manifests (
    run_id TEXT PRIMARY KEY,
    manifest_json TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS observations (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    task_id TEXT,
    attempt_id TEXT,
    agent_instance_id TEXT,
    agent_genome TEXT,
    kind TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    subject_json TEXT NOT NULL DEFAULT '{}',
    context_json TEXT NOT NULL DEFAULT '{}',
    metrics_json TEXT NOT NULL DEFAULT '{}',
    evidence_json TEXT NOT NULL DEFAULT '[]',
    severity INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (run_id, fingerprint)
);

CREATE INDEX IF NOT EXISTS idx_observations_run
ON observations(run_id, created_at);

CREATE INDEX IF NOT EXISTS idx_observations_fingerprint
ON observations(kind, fingerprint);
