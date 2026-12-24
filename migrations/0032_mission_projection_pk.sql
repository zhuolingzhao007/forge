-- Some early 0028 databases were migrated from a pre-commit draft with
-- `id TEXT PRIMARY KEY` on the p_* projection tables instead of (mission_id, id).
-- Rebuild them with the composite key so different missions can share T1 / stage ids.

BEGIN IMMEDIATE;

DROP TABLE IF EXISTS _p_stages_new;
CREATE TABLE _p_stages_new (
    id TEXT NOT NULL,
    mission_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    seq INTEGER NOT NULL,
    status TEXT NOT NULL,
    iteration INTEGER NOT NULL DEFAULT 0,
    checkpoint TEXT,
    PRIMARY KEY (mission_id, id)
);
INSERT INTO _p_stages_new (id, mission_id, kind, seq, status, iteration, checkpoint)
SELECT id, mission_id, kind, seq, status, iteration, checkpoint FROM p_stages;
DROP TABLE p_stages;
ALTER TABLE _p_stages_new RENAME TO p_stages;
CREATE INDEX idx_p_stages_mission ON p_stages(mission_id, seq);

DROP TABLE IF EXISTS _p_tasks_new;
CREATE TABLE _p_tasks_new (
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
INSERT INTO _p_tasks_new (id, mission_id, plan_version, card, status, risk, verify_level, attempts, branch, est)
SELECT id, mission_id, plan_version, card, status, risk, verify_level, attempts, branch, est FROM p_tasks;
DROP TABLE p_tasks;
ALTER TABLE _p_tasks_new RENAME TO p_tasks;
CREATE INDEX idx_p_tasks_mission ON p_tasks(mission_id, id);

DROP TABLE IF EXISTS _p_attempts_new;
CREATE TABLE _p_attempts_new (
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
INSERT INTO _p_attempts_new (id, mission_id, task_id, stage_id, role, profile, model, variant, status, run_id, snap_start, snap_end, tokens, cost, started_at, ended_at)
SELECT id, mission_id, task_id, stage_id, role, profile, model, variant, status, run_id, snap_start, snap_end, tokens, cost, started_at, ended_at FROM p_attempts;
DROP TABLE p_attempts;
ALTER TABLE _p_attempts_new RENAME TO p_attempts;
CREATE INDEX idx_p_attempts_mission ON p_attempts(mission_id, id);

DROP TABLE IF EXISTS _p_gates_new;
CREATE TABLE _p_gates_new (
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
INSERT INTO _p_gates_new (id, mission_id, stage_id, seq, kind, name, status, attempt, result, decided_by)
SELECT id, mission_id, stage_id, seq, kind, name, status, attempt, result, decided_by FROM p_gates;
DROP TABLE p_gates;
ALTER TABLE _p_gates_new RENAME TO p_gates;
CREATE INDEX idx_p_gates_mission ON p_gates(mission_id, stage_id, seq);

DROP TABLE IF EXISTS _p_inbox_new;
CREATE TABLE _p_inbox_new (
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
INSERT INTO _p_inbox_new (id, mission_id, kind, blocking, payload, status, answer, created_at, answered_at)
SELECT id, mission_id, kind, blocking, payload, status, answer, created_at, answered_at FROM p_inbox;
DROP TABLE p_inbox;
ALTER TABLE _p_inbox_new RENAME TO p_inbox;
CREATE INDEX idx_p_inbox_mission ON p_inbox(mission_id, status, created_at);

COMMIT;
