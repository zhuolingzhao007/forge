-- Per-project role chat lanes binding a role to a dedicated conversation thread.
CREATE TABLE IF NOT EXISTS agent_chat_lanes (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    title TEXT NOT NULL,
    thread_id TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_chat_lanes_project
ON agent_chat_lanes(project_id, updated_at);

CREATE INDEX IF NOT EXISTS idx_agent_chat_lanes_pair
ON agent_chat_lanes(project_id, agent_id, created_at);
