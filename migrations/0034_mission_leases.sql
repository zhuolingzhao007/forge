CREATE TABLE IF NOT EXISTS mission_leases (
    mission_id TEXT PRIMARY KEY REFERENCES missions(id) ON DELETE CASCADE,
    owner TEXT NOT NULL,
    generation INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

-- Legacy running missions have no owner and must go through crash recovery once.
INSERT OR IGNORE INTO mission_leases (mission_id, owner, generation, expires_at)
SELECT id, '', 0, 1 FROM missions WHERE status = 'running';
