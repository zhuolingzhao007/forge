-- Forge Fabric Phase B03: logical workspace layers with copy-on-write overlay.
CREATE TABLE IF NOT EXISTS workspace_layers (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    base_snapshot TEXT NOT NULL,
    root_tree TEXT,
    overlay_json TEXT NOT NULL DEFAULT '{}',
    owner TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    revision INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (base_snapshot) REFERENCES fabric_snapshots(id)
);

CREATE INDEX IF NOT EXISTS idx_workspace_layers_project
ON workspace_layers(project_id, status, updated_at);

CREATE INDEX IF NOT EXISTS idx_workspace_layers_base
ON workspace_layers(base_snapshot);
