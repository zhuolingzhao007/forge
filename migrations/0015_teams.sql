-- Forge 2.0 Batch 03: Team templates, instances and agent instances.
CREATE TABLE IF NOT EXISTS team_definitions (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    active_revision INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS team_revisions (
    team_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    definition_json TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (team_id, revision),
    FOREIGN KEY (team_id) REFERENCES team_definitions(id)
);

CREATE TABLE IF NOT EXISTS team_instances (
    id TEXT PRIMARY KEY,
    team_id TEXT,
    team_revision INTEGER,
    conversation_id TEXT,
    project_id TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    revision INTEGER NOT NULL DEFAULT 1,
    coordination TEXT NOT NULL DEFAULT 'adaptive',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (team_id) REFERENCES team_definitions(id),
    FOREIGN KEY (team_id, team_revision) REFERENCES team_revisions(team_id, revision),
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE INDEX IF NOT EXISTS idx_team_instances_project
ON team_instances(project_id, updated_at);

CREATE TABLE IF NOT EXISTS agent_instances (
    id TEXT PRIMARY KEY,
    agent_id TEXT NOT NULL,
    agent_revision INTEGER NOT NULL,
    team_instance_id TEXT,
    conversation_id TEXT,
    display_name TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'created',
    generation INTEGER NOT NULL DEFAULT 0,
    current_assignment TEXT,
    session_id TEXT,
    assignment_json TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (agent_id, agent_revision) REFERENCES agent_revisions(agent_id, revision),
    FOREIGN KEY (team_instance_id) REFERENCES team_instances(id),
    FOREIGN KEY (conversation_id) REFERENCES conversations(id)
);

CREATE INDEX IF NOT EXISTS idx_agent_instances_team
ON agent_instances(team_instance_id, status);

CREATE TABLE IF NOT EXISTS team_members (
    team_instance_id TEXT NOT NULL,
    instance_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    agent_revision INTEGER NOT NULL,
    origin TEXT NOT NULL DEFAULT 'user_selected',
    pinned INTEGER NOT NULL DEFAULT 0,
    responsibility TEXT,
    joined_at INTEGER NOT NULL,
    left_at INTEGER,
    PRIMARY KEY (team_instance_id, instance_id),
    FOREIGN KEY (team_instance_id) REFERENCES team_instances(id),
    FOREIGN KEY (instance_id) REFERENCES agent_instances(id)
);

CREATE INDEX IF NOT EXISTS idx_team_members_active
ON team_members(team_instance_id, left_at);
