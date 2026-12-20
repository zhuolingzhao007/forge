-- Forge 2.0 Batch 02: Conversations, messages and attachments.
CREATE TABLE IF NOT EXISTS conversations (
    id TEXT PRIMARY KEY,
    project_id TEXT,
    title TEXT NOT NULL,
    mode TEXT NOT NULL DEFAULT 'chat',
    revision INTEGER NOT NULL DEFAULT 1,
    last_message_seq INTEGER NOT NULL DEFAULT 0,
    active_team TEXT,
    active_runs_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE INDEX IF NOT EXISTS idx_conversations_project
ON conversations(project_id, updated_at);

CREATE TABLE IF NOT EXISTS conversation_participants (
    conversation_id TEXT NOT NULL,
    participant_id TEXT NOT NULL,
    role TEXT NOT NULL,
    PRIMARY KEY (conversation_id, participant_id),
    FOREIGN KEY (conversation_id) REFERENCES conversations(id)
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    sender_kind TEXT NOT NULL,
    sender_id TEXT,
    content_json TEXT NOT NULL,
    reply_to TEXT,
    status TEXT NOT NULL DEFAULT 'complete',
    created_at INTEGER NOT NULL,
    UNIQUE (conversation_id, sequence),
    FOREIGN KEY (conversation_id) REFERENCES conversations(id)
);

CREATE INDEX IF NOT EXISTS idx_messages_conversation
ON messages(conversation_id, sequence);

CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    artifact_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'stored',
    representations_json TEXT NOT NULL DEFAULT '[]',
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS message_attachments (
    message_id TEXT NOT NULL,
    attachment_id TEXT NOT NULL,
    PRIMARY KEY (message_id, attachment_id),
    FOREIGN KEY (message_id) REFERENCES messages(id),
    FOREIGN KEY (attachment_id) REFERENCES attachments(id)
);
