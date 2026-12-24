-- Project-scoped evolution opportunities: each observation group belongs to
-- the project of its runs (or '' when unassigned/global). `opportunity_key`
-- encodes the scope for project groups so aggregation stays idempotent.

ALTER TABLE improvement_opportunities ADD COLUMN project_id TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_improvement_opportunities_project
    ON improvement_opportunities(project_id, status);
