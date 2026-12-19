CREATE UNIQUE INDEX IF NOT EXISTS idx_active_attempt
ON attempts(task_id)
WHERE status IN (
    'running', 'verifying', 'preparing', 'starting_agent',
    'waiting_tool', 'waiting_approval', 'waiting_resource',
    'finalizing', 'cancelling'
);

CREATE TABLE IF NOT EXISTS execution_spans (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    task_id TEXT,
    attempt_id TEXT,
    parent_id TEXT,
    kind TEXT NOT NULL,
    started_at_ms INTEGER NOT NULL,
    finished_at_ms INTEGER,
    attributes_json TEXT NOT NULL DEFAULT '{}'
);

CREATE INDEX IF NOT EXISTS idx_spans_run ON execution_spans(run_id, started_at_ms);
