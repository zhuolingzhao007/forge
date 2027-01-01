-- Context Mode ranked search: FTS5 word (porter) and trigram indexes over context_chunks.
-- External-content tables mirror context_chunks through triggers; the final rebuilds
-- populate the indexes for rows that existed before this migration.
CREATE VIRTUAL TABLE IF NOT EXISTS context_chunks_fts USING fts5(
    content,
    content='context_chunks',
    content_rowid='id',
    tokenize='porter unicode61'
);

CREATE VIRTUAL TABLE IF NOT EXISTS context_chunks_trigram USING fts5(
    content,
    content='context_chunks',
    content_rowid='id',
    tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS context_chunks_fts_ai AFTER INSERT ON context_chunks BEGIN
    INSERT INTO context_chunks_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_fts_ad AFTER DELETE ON context_chunks BEGIN
    INSERT INTO context_chunks_fts(context_chunks_fts, rowid, content) VALUES ('delete', old.id, old.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_fts_au AFTER UPDATE OF content ON context_chunks BEGIN
    INSERT INTO context_chunks_fts(context_chunks_fts, rowid, content) VALUES ('delete', old.id, old.content);
    INSERT INTO context_chunks_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_trigram_ai AFTER INSERT ON context_chunks BEGIN
    INSERT INTO context_chunks_trigram(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_trigram_ad AFTER DELETE ON context_chunks BEGIN
    INSERT INTO context_chunks_trigram(context_chunks_trigram, rowid, content) VALUES ('delete', old.id, old.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_trigram_au AFTER UPDATE OF content ON context_chunks BEGIN
    INSERT INTO context_chunks_trigram(context_chunks_trigram, rowid, content) VALUES ('delete', old.id, old.content);
    INSERT INTO context_chunks_trigram(rowid, content) VALUES (new.id, new.content);
END;

INSERT INTO context_chunks_fts(context_chunks_fts) VALUES ('rebuild');
INSERT INTO context_chunks_trigram(context_chunks_trigram) VALUES ('rebuild');
