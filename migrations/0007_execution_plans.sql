CREATE TABLE IF NOT EXISTS plan_revisions (
    run_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    proposal_json TEXT NOT NULL,
    graph_json TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY(run_id, revision)
);

CREATE TABLE IF NOT EXISTS checkpoints (
    id TEXT PRIMARY KEY,
    run_id TEXT,
    attempt_id TEXT,
    task_id TEXT,
    workspace_path TEXT,
    file_hash TEXT,
    result_fingerprint TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS edit_journal (
    id TEXT PRIMARY KEY,
    run_id TEXT,
    session_id TEXT,
    tool TEXT NOT NULL,
    path TEXT NOT NULL,
    before_hash TEXT,
    after_hash TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS evaluation_runs (
    id TEXT PRIMARY KEY,
    fixture_id TEXT NOT NULL,
    variant_id TEXT NOT NULL,
    success INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    result_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
