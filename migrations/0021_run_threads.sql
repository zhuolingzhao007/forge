-- Task grouping: one task = one conversation thread (multiple runs may share a thread).
ALTER TABLE runs ADD COLUMN thread_id TEXT;
CREATE INDEX IF NOT EXISTS idx_runs_thread_id ON runs(thread_id);

-- Backfill existing runs from their persisted agent transcript event.
UPDATE runs SET thread_id = COALESCE(
    (SELECT NULLIF(json_extract(e.payload_json, '$.threadId'), '')
       FROM events e
      WHERE e.run_id = runs.id AND e.event_type = 'agent.transcript'
      ORDER BY e.seq DESC LIMIT 1),
    (SELECT substr(json_extract(e.payload_json, '$.sessionId'), 9)
       FROM events e
      WHERE e.run_id = runs.id AND e.event_type = 'agent.transcript'
        AND json_extract(e.payload_json, '$.sessionId') LIKE 'session-%'
      ORDER BY e.seq DESC LIMIT 1),
    id
) WHERE thread_id IS NULL;
