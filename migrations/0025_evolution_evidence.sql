-- Evolution promotion evidence: snapshot of the evaluation that backed a
-- promotion plus an explicit reason when a promotion skipped validation.
ALTER TABLE promotions ADD COLUMN override_reason TEXT;
ALTER TABLE promotions ADD COLUMN evidence_json TEXT NOT NULL DEFAULT '{}';
