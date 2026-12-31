-- A conversation owns many runs. Each run can delegate at most once, and an
-- approved plan revision can be consumed by at most one delegation.
CREATE TABLE run_missions (
    run_id TEXT PRIMARY KEY REFERENCES runs(id),
    mission_id TEXT NOT NULL UNIQUE REFERENCES missions(id) ON DELETE CASCADE,
    plan_run_id TEXT,
    plan_revision INTEGER,
    CHECK ((plan_run_id IS NULL) = (plan_revision IS NULL)),
    UNIQUE (plan_run_id, plan_revision),
    FOREIGN KEY (plan_run_id, plan_revision) REFERENCES plan_revisions(run_id, revision)
);
