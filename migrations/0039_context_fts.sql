-- Context Mode ranked search: FTS5 word (porter) and trigram indexes over context_chunks.
-- The indexes store their own copy of chunk text so row counts can be compared against
-- context_chunks to detect drift; triggers keep both indexes in sync.
CREATE VIRTUAL TABLE IF NOT EXISTS context_chunks_fts USING fts5(
    content,
    tokenize='porter unicode61'
);

CREATE VIRTUAL TABLE IF NOT EXISTS context_chunks_trigram USING fts5(
    content,
    tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS context_chunks_fts_ai AFTER INSERT ON context_chunks BEGIN
    INSERT INTO context_chunks_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_fts_ad AFTER DELETE ON context_chunks BEGIN
    DELETE FROM context_chunks_fts WHERE rowid = old.id;
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_fts_au AFTER UPDATE OF content ON context_chunks BEGIN
    DELETE FROM context_chunks_fts WHERE rowid = old.id;
    INSERT INTO context_chunks_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_trigram_ai AFTER INSERT ON context_chunks BEGIN
    INSERT INTO context_chunks_trigram(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_trigram_ad AFTER DELETE ON context_chunks BEGIN
    DELETE FROM context_chunks_trigram WHERE rowid = old.id;
END;

CREATE TRIGGER IF NOT EXISTS context_chunks_trigram_au AFTER UPDATE OF content ON context_chunks BEGIN
    DELETE FROM context_chunks_trigram WHERE rowid = old.id;
    INSERT INTO context_chunks_trigram(rowid, content) VALUES (new.id, new.content);
END;

INSERT INTO context_chunks_fts(rowid, content) SELECT id, content FROM context_chunks;
INSERT INTO context_chunks_trigram(rowid, content) SELECT id, content FROM context_chunks;
