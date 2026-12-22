-- Memory management: project knowledge items can be disabled without
-- deleting them, and track how often/recenly they were injected into prompts.
ALTER TABLE knowledge_items ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1;
ALTER TABLE knowledge_items ADD COLUMN applied_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE knowledge_items ADD COLUMN last_applied_at INTEGER;
