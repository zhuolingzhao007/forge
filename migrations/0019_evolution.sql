-- Forge Evolution storage: opportunities, proposals, experiments, samples,
-- active revision pointers and promotion records.
CREATE TABLE IF NOT EXISTS improvement_opportunities (
    id TEXT PRIMARY KEY,
    opportunity_key TEXT NOT NULL UNIQUE,
    category TEXT NOT NULL,
    observation_kind TEXT NOT NULL DEFAULT '',
    fingerprint TEXT NOT NULL DEFAULT '',
    occurrence_count INTEGER NOT NULL,
    distinct_runs INTEGER NOT NULL,
    confidence REAL NOT NULL,
    estimated_benefit_json TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL DEFAULT 'open',
    revision INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS opportunity_observations (
    opportunity_id TEXT NOT NULL,
    observation_id TEXT NOT NULL,
    PRIMARY KEY (opportunity_id, observation_id),
    FOREIGN KEY (opportunity_id) REFERENCES improvement_opportunities(id),
    FOREIGN KEY (observation_id) REFERENCES observations(id)
);

CREATE TABLE IF NOT EXISTS evolution_proposals (
    id TEXT PRIMARY KEY,
    opportunity_id TEXT,
    target_kind TEXT NOT NULL,
    target_id TEXT,
    baseline_revision INTEGER,
    candidate_revision INTEGER,
    hypothesis TEXT NOT NULL,
    proposed_change_json TEXT NOT NULL DEFAULT '{}',
    risk TEXT NOT NULL DEFAULT 'low',
    status TEXT NOT NULL DEFAULT 'proposed',
    revision INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (opportunity_id) REFERENCES improvement_opportunities(id)
);

CREATE INDEX IF NOT EXISTS idx_evolution_proposals_target
ON evolution_proposals(target_kind, target_id, status);

CREATE TABLE IF NOT EXISTS evolution_experiments (
    id TEXT PRIMARY KEY,
    proposal_id TEXT NOT NULL,
    specification_json TEXT NOT NULL DEFAULT '{}',
    baseline_fingerprint TEXT NOT NULL DEFAULT '',
    evaluator_fingerprint TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'planned',
    started_at INTEGER,
    finished_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (proposal_id) REFERENCES evolution_proposals(id)
);

CREATE TABLE IF NOT EXISTS evolution_samples (
    id TEXT PRIMARY KEY,
    experiment_id TEXT NOT NULL,
    fixture_id TEXT NOT NULL,
    variant_id TEXT NOT NULL,
    repetition INTEGER NOT NULL,
    execution_success INTEGER NOT NULL DEFAULT 1,
    checks_passed INTEGER NOT NULL DEFAULT 0,
    task_success INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    metrics_json TEXT NOT NULL DEFAULT '{}',
    environment_fingerprint TEXT NOT NULL DEFAULT '',
    runtime_fingerprint TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    UNIQUE (experiment_id, fixture_id, variant_id, repetition),
    FOREIGN KEY (experiment_id) REFERENCES evolution_experiments(id)
);

CREATE INDEX IF NOT EXISTS idx_evolution_samples_experiment
ON evolution_samples(experiment_id, fixture_id, variant_id, repetition);

CREATE TABLE IF NOT EXISTS evolution_active_revisions (
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    scope_kind TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    active_revision INTEGER NOT NULL,
    previous_revision INTEGER,
    generation INTEGER NOT NULL DEFAULT 1,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (target_kind, target_id, scope_kind, scope_id)
);

CREATE TABLE IF NOT EXISTS promotions (
    id TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    old_revision INTEGER,
    new_revision INTEGER,
    decision TEXT NOT NULL,
    approved_by TEXT,
    created_at INTEGER NOT NULL,
    rolled_back_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_promotions_target
ON promotions(target_kind, target_id, created_at);
