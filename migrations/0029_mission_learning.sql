CREATE TABLE mission_triggers (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  name TEXT NOT NULL,
  spec_json TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 1,
  fail_streak INTEGER NOT NULL DEFAULT 0,
  fired_history_json TEXT NOT NULL DEFAULT '[]',
  last_dedupe_key TEXT,
  last_fired_ms INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE mission_playbooks (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  name TEXT NOT NULL,
  pipeline TEXT NOT NULL,
  skeleton_json TEXT NOT NULL,
  tags_json TEXT NOT NULL DEFAULT '[]',
  uses INTEGER NOT NULL DEFAULT 0,
  success INTEGER NOT NULL DEFAULT 0,
  version INTEGER NOT NULL DEFAULT 1,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE mission_calibration (
  bucket TEXT PRIMARY KEY,
  samples_json TEXT NOT NULL DEFAULT '[]',
  updated_at INTEGER NOT NULL
);
