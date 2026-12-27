-- Only pending merges own CAS references. Acceptance, explicit abandonment and
-- mission deletion release the manifest and its references in the same commit.
CREATE TABLE IF NOT EXISTS mission_merges (
    mission_id TEXT NOT NULL REFERENCES missions(id) ON DELETE CASCADE,
    attempt_id TEXT NOT NULL,
    merge_id TEXT NOT NULL UNIQUE,
    manifest TEXT NOT NULL,
    PRIMARY KEY (mission_id, attempt_id)
);

CREATE TRIGGER IF NOT EXISTS release_mission_merge_objects
AFTER DELETE ON mission_merges
BEGIN
    DELETE FROM cas_references WHERE owner_kind = 'mission_merge' AND owner_id = OLD.merge_id;
END;
