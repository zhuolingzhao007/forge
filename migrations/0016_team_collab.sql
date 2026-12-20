-- Forge 2.0 Batch 07: durable mailbox, shared blackboard and structured handoffs.
CREATE TABLE IF NOT EXISTS agent_mailbox (
    recipient_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    sender_id TEXT NOT NULL,
    priority INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL,
    delivery_status TEXT NOT NULL DEFAULT 'queued',
    created_at INTEGER NOT NULL,
    consumed_at INTEGER,
    PRIMARY KEY (recipient_id, message_id)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_agent_mailbox_sequence
ON agent_mailbox(recipient_id, sequence);

CREATE TABLE IF NOT EXISTS blackboard_entries (
    team_instance_id TEXT NOT NULL,
    key TEXT NOT NULL,
    revision INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    author TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (team_instance_id, key, revision),
    FOREIGN KEY (team_instance_id) REFERENCES team_instances(id)
);

CREATE INDEX IF NOT EXISTS idx_blackboard_prefix
ON blackboard_entries(team_instance_id, key, revision);

CREATE TABLE IF NOT EXISTS team_handoffs (
    id TEXT PRIMARY KEY,
    team_instance_id TEXT NOT NULL,
    source_instance_id TEXT,
    payload_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY (team_instance_id) REFERENCES team_instances(id)
);

CREATE INDEX IF NOT EXISTS idx_team_handoffs_instance
ON team_handoffs(team_instance_id, created_at);
