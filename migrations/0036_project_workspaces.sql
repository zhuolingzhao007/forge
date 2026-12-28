-- Legacy registrations are stamped on first use, outside the migration lock.
ALTER TABLE projects ADD COLUMN directory_id TEXT;
ALTER TABLE projects ADD COLUMN git_id TEXT;
ALTER TABLE projects ADD COLUMN detached_root TEXT;
CREATE INDEX IF NOT EXISTS idx_projects_directory ON projects(directory_id);

-- A pre-upgrade file hash may have committed before its symbols. Re-extract
-- those records once, keeping the old snapshot visible until publication.
ALTER TABLE project_index_meta ADD COLUMN atomically_published INTEGER NOT NULL DEFAULT 0;
