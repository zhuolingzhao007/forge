-- P2-1: remember the concrete workspace root an edit intent belongs to.
ALTER TABLE edit_journal ADD COLUMN workspace_root TEXT;
