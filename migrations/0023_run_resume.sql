-- Durable run execution state: resume cursors, checkpoints and leases.
-- These tables make a run recoverable across process restarts and runtime
-- bundle generations without replaying side effects blindly.
CREATE TABLE IF NOT EXISTS run_resume_state (
    run_id TEXT PRIMARY KEY,
    kind TEXT NOT NULL DEFAULT 'run',
    generation INTEGER NOT NULL DEFAULT 1,
    runtime_bundle_id TEXT,
    phase TEXT NOT NULL DEFAULT 'created',
    session_id TEXT,
    workspace_root TEXT NOT NULL DEFAULT '',
    workspace_snapshot_id TEXT,
    plan_revision INTEGER NOT NULL DEFAULT 0,
    last_event_seq INTEGER NOT NULL DEFAULT 0,
    resume_payload_json TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_run_resume_state_status
ON run_resume_state(status, updated_at);

CREATE TABLE IF NOT EXISTS run_checkpoints (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    phase TEXT NOT NULL,
    task_id TEXT,
    session_id TEXT,
    snapshot_id TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    UNIQUE (run_id, sequence)
);

CREATE INDEX IF NOT EXISTS idx_run_checkpoints_run
ON run_checkpoints(run_id, sequence);

CREATE TABLE IF NOT EXISTS run_leases (
    run_id TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    pid INTEGER,
    generation INTEGER NOT NULL DEFAULT 1,
    heartbeat_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_run_leases_expires
ON run_leases(expires_at);
