-- Forge Mission 2.0 kernel storage.
-- The legacy cross-run goal/handoff missions (0010) move aside so the new
-- event-sourced Mission entity can own the `missions` table.

ALTER TABLE mission_handoffs RENAME TO legacy_mission_handoffs;
ALTER TABLE missions RENAME TO legacy_missions;

CREATE TABLE missions (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    parent_id TEXT,
    fork_seq INTEGER,
    title TEXT NOT NULL,
    objective TEXT NOT NULL,
    pipeline TEXT NOT NULL,
    autonomy INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL,
    pause_reason TEXT,
    priority INTEGER NOT NULL DEFAULT 0,
    policy_json TEXT NOT NULL DEFAULT '{}',
    budget_json TEXT NOT NULL DEFAULT '{}',
    playbook_id TEXT,
    trigger_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    finished_at INTEGER,
    archived_at INTEGER
);
CREATE INDEX idx_missions_project ON missions(project_id, updated_at DESC);
CREATE INDEX idx_missions_status ON missions(status, updated_at DESC);

CREATE TABLE mission_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    mission_id TEXT NOT NULL,
    ts INTEGER NOT NULL,
    actor TEXT NOT NULL,
    type TEXT NOT NULL,
    payload TEXT NOT NULL,
    causation INTEGER,
    correlation TEXT,
    idem_key TEXT UNIQUE
);
CREATE INDEX idx_mission_events_mission ON mission_events(mission_id, seq);

CREATE TABLE mission_snapshots (
    mission_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    state TEXT NOT NULL,
    PRIMARY KEY (mission_id, seq)
);

CREATE TABLE p_stages (
    id TEXT NOT NULL,
    mission_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    seq INTEGER NOT NULL,
    status TEXT NOT NULL,
    iteration INTEGER NOT NULL DEFAULT 0,
    checkpoint TEXT,
    PRIMARY KEY (mission_id, id)
);
CREATE INDEX idx_p_stages_mission ON p_stages(mission_id, seq);

CREATE TABLE p_tasks (
    id TEXT NOT NULL,
    mission_id TEXT NOT NULL,
    plan_version INTEGER NOT NULL,
    card TEXT NOT NULL,
    status TEXT NOT NULL,
    risk TEXT NOT NULL,
    verify_level INTEGER NOT NULL DEFAULT 2,
    attempts INTEGER NOT NULL DEFAULT 0,
    branch TEXT,
    est TEXT,
    PRIMARY KEY (mission_id, id)
);
CREATE INDEX idx_p_tasks_mission ON p_tasks(mission_id, id);

CREATE TABLE p_attempts (
    id TEXT NOT NULL,
    mission_id TEXT NOT NULL,
    task_id TEXT,
    stage_id TEXT,
    role TEXT NOT NULL,
    profile TEXT NOT NULL,
    model TEXT,
    variant TEXT,
    status TEXT NOT NULL,
    run_id TEXT,
    snap_start TEXT,
    snap_end TEXT,
    tokens INTEGER NOT NULL DEFAULT 0,
    cost REAL NOT NULL DEFAULT 0,
    started_at INTEGER,
    ended_at INTEGER,
    PRIMARY KEY (mission_id, id)
);
CREATE INDEX idx_p_attempts_mission ON p_attempts(mission_id, id);

CREATE TABLE p_gates (
    id TEXT NOT NULL,
    mission_id TEXT NOT NULL,
    stage_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    status TEXT NOT NULL,
    attempt INTEGER NOT NULL DEFAULT 0,
    result TEXT,
    decided_by TEXT,
    PRIMARY KEY (mission_id, id)
);
CREATE INDEX idx_p_gates_mission ON p_gates(mission_id, stage_id, seq);

CREATE TABLE p_inbox (
    id TEXT NOT NULL,
    mission_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    blocking INTEGER NOT NULL,
    payload TEXT NOT NULL,
    status TEXT NOT NULL,
    answer TEXT,
    created_at INTEGER NOT NULL,
    answered_at INTEGER,
    PRIMARY KEY (mission_id, id)
);
CREATE INDEX idx_p_inbox_mission ON p_inbox(mission_id, status, created_at);
