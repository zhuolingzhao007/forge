CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    objective TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    profile TEXT NOT NULL,
    config_json TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY(run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS task_dependencies (
    task_id TEXT NOT NULL,
    dependency_id TEXT NOT NULL,
    PRIMARY KEY(task_id, dependency_id),
    FOREIGN KEY(task_id) REFERENCES tasks(id),
    FOREIGN KEY(dependency_id) REFERENCES tasks(id),
    CHECK(task_id <> dependency_id)
);

CREATE TABLE IF NOT EXISTS attempts (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    attempt_number INTEGER NOT NULL,
    session_id TEXT,
    workspace_id TEXT,
    status TEXT NOT NULL,
    input_revision TEXT,
    result_json TEXT,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    UNIQUE(task_id, attempt_number),
    FOREIGN KEY(task_id) REFERENCES tasks(id)
);
