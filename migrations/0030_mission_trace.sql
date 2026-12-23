-- Mission 2.0: per-attempt trace stream (tool calls, streaming text, status), kept out of the event log.
CREATE TABLE mission_attempt_trace (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  mission_id TEXT NOT NULL,
  attempt_id TEXT NOT NULL,
  ts INTEGER NOT NULL,
  kind TEXT NOT NULL,
  tool TEXT,
  text TEXT NOT NULL
);
CREATE INDEX idx_mission_trace ON mission_attempt_trace(mission_id, id);
