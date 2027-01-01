use super::*;

#[test]
fn context_sources_search_filter_and_purge() {
    let storage = Storage::open_in_memory().unwrap();
    let scope = "/tmp/project";
    let chunks = vec![
        (1, "alpha line one\nbeta cache miss line two".to_string()),
        (3, "gamma 中文内容 line three".to_string()),
    ];
    let source = storage
        .insert_context_source(scope, "build.log", "command", 70, 12, &chunks)
        .unwrap();
    assert_eq!(source.chunks, 2);
    let other = storage
        .insert_context_source(
            "/tmp/other",
            "build.log",
            "command",
            10,
            0,
            &[(1, "alpha should stay in other scope".to_string())],
        )
        .unwrap();
    assert_eq!(other.scope, "/tmp/other");

    let found = storage
        .search_context_chunks(scope, &["alpha".into(), "cache".into()], None, None, 10)
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].label, "build.log");
    assert_eq!(found[0].start_line, 1);
    assert!(found[0].content.contains("cache miss"));

    // Scope filter excludes the other project's chunk.
    let scoped = storage
        .search_context_chunks(scope, &["alpha".into()], None, None, 10)
        .unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].source_id, source.id);

    // CJK substring search and punctuation-safe terms (no LIKE wildcard surprises).
    assert_eq!(
        storage
            .search_context_chunks(scope, &["中文内容".into()], None, None, 10)
            .unwrap()
            .len(),
        1
    );
    let accented = storage
        .insert_context_source(
            scope,
            "Accented",
            "text",
            6,
            0,
            &[(1, "ÄÖÜ case check".to_string())],
        )
        .unwrap();
    assert_eq!(
        storage
            .search_context_chunks(scope, &["ÄÖÜ".into()], None, None, 10)
            .unwrap()
            .len(),
        1
    );
    assert!(storage
        .search_context_chunks(scope, &["%".into()], None, None, 10)
        .unwrap()
        .is_empty());
    assert!(storage
        .search_context_chunks(scope, &["_".into()], None, None, 10)
        .unwrap()
        .is_empty());

    // Label filter and source-id filter.
    let by_label = storage
        .search_context_chunks(scope, &["gamma".into()], Some("build"), None, 10)
        .unwrap();
    assert_eq!(by_label.len(), 1);
    assert!(storage
        .search_context_chunks(scope, &["gamma".into()], Some("nope"), None, 10)
        .unwrap()
        .is_empty());
    let by_source = storage
        .search_context_chunks(
            scope,
            &["gamma".into()],
            None,
            Some(&[source.id.clone()]),
            10,
        )
        .unwrap();
    assert_eq!(by_source.len(), 1);
    assert!(storage
        .search_context_chunks(scope, &["gamma".into()], None, Some(&[]), 10)
        .unwrap()
        .is_empty());

    storage
        .set_context_returned_bytes(scope, &source.id, 34)
        .unwrap();
    let stats = storage.context_stats(scope).unwrap();
    assert_eq!(
        (
            stats.source_count,
            stats.chunk_count,
            stats.indexed_bytes,
            stats.returned_bytes
        ),
        (2, 3, 76, 34)
    );

    // Duplicate labels: a label purge removes only the newest matching source.
    let dup = storage
        .insert_context_source(
            scope,
            "build.log",
            "command",
            4,
            0,
            &[(1, "duplicate".to_string())],
        )
        .unwrap();
    assert_ne!(dup.id, source.id);
    let (sources, chunks) = storage
        .purge_context_sources(scope, Some("build.log"), false)
        .unwrap();
    assert_eq!((sources, chunks), (1, 1));
    assert!(storage
        .search_context_chunks(scope, &["duplicate".into()], None, None, 10)
        .unwrap()
        .is_empty());
    // The original source with the same label still exists and can be purged by id.
    let (sources, chunks) = storage
        .purge_context_sources(scope, Some(&source.id), false)
        .unwrap();
    assert_eq!((sources, chunks), (1, 2));
    assert!(storage
        .search_context_chunks(scope, &["alpha".into()], None, None, 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        storage
            .list_context_sources("/tmp/other", 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        storage.purge_context_sources(scope, None, false).unwrap(),
        (0, 0)
    );

    let (sources, chunks) = storage.purge_context_sources(scope, None, true).unwrap();
    assert_eq!((sources, chunks), (1, 1)); // accented source only
    assert!(storage.list_context_sources(scope, 10).unwrap().is_empty());
    let _ = accented;
}

#[test]
fn purge_expired_context_sources_reclaims_old_entries_and_keeps_fresh() {
    let storage = Storage::open_in_memory().unwrap();
    let scope = "/tmp/ttl-proj";
    let old = storage
        .insert_context_source(scope, "old.log", "command", 10, 0, &[(1, "stale".into())])
        .unwrap();
    let fresh = storage
        .insert_context_source(scope, "fresh.log", "command", 10, 0, &[(1, "live".into())])
        .unwrap();
    // Backdate the old source by 48h.
    let old_ts = forge_domain::now_millis() - 48 * 60 * 60 * 1000;
    storage
        .conn
        .lock()
        .unwrap()
        .execute(
            "UPDATE context_sources SET created_at=?1 WHERE id=?2",
            params![old_ts, old.id],
        )
        .unwrap();
    let cutoff = forge_domain::now_millis() - 24 * 60 * 60 * 1000;
    let (purged_sources, purged_chunks) = storage.purge_expired_context_sources(cutoff).unwrap();
    assert_eq!((purged_sources, purged_chunks), (1, 1));
    let remaining = storage.list_context_sources(scope, 10).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, fresh.id);
}

#[test]
fn context_fts_ranks_by_relevance_and_handles_stem_trigram_and_cjk_fallback() {
    let storage = Storage::open_in_memory().unwrap();
    let scope = "/tmp/fts-proj";
    let strong = storage
        .insert_context_source(
            scope,
            "strong.log",
            "command",
            100,
            0,
            &[(1, "needle marker needle needle marker cache".to_string())],
        )
        .unwrap();
    let weak = storage
        .insert_context_source(
            scope,
            "weak.log",
            "command",
            100,
            0,
            &[(1, "a single needle marker mention".to_string())],
        )
        .unwrap();
    let hits = storage
        .search_context_chunks(scope, &["needle".into(), "marker".into()], None, None, 10)
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(
        hits[0].source_id, strong.id,
        "higher term frequency ranks first"
    );
    assert_eq!(hits[1].source_id, weak.id);

    // Porter stemming: "running" matches "run".
    storage
        .insert_context_source(
            scope,
            "run.log",
            "command",
            10,
            0,
            &[(1, "run the tests".to_string())],
        )
        .unwrap();
    let stem = storage
        .search_context_chunks(scope, &["running".into()], None, None, 10)
        .unwrap();
    assert_eq!(stem.len(), 1);
    assert_eq!(stem[0].label, "run.log");

    // Trigram substring: a partial word that porter tokens cannot match.
    storage
        .insert_context_source(
            scope,
            "path.log",
            "command",
            10,
            0,
            &[(1, "src/UserController.ts".to_string())],
        )
        .unwrap();
    let partial = storage
        .search_context_chunks(scope, &["Controller".into()], None, None, 10)
        .unwrap();
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].label, "path.log");

    // Short CJK query (<3 chars) falls back to substring search.
    storage
        .insert_context_source(
            scope,
            "cjk.log",
            "command",
            10,
            0,
            &[(1, "中文内容 in a log line".to_string())],
        )
        .unwrap();
    let cjk = storage
        .search_context_chunks(scope, &["中文".into()], None, None, 10)
        .unwrap();
    assert_eq!(cjk.len(), 1);
    assert_eq!(cjk[0].label, "cjk.log");

    // Purging removes chunks from the FTS indexes too.
    let _ = storage
        .purge_context_sources(scope, Some("strong.log"), false)
        .unwrap();
    let after = storage
        .search_context_chunks(scope, &["needle".into(), "marker".into()], None, None, 10)
        .unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].source_id, weak.id);
}

#[test]
fn context_index_health_and_source_lookup() {
    let storage = Storage::open_in_memory().unwrap();
    let scope = "/tmp/health-proj";
    let source = storage
        .insert_context_source(
            scope,
            "notes.md",
            "text",
            20,
            0,
            &[
                (1, "alpha first chunk".to_string()),
                (5, "beta second chunk".to_string()),
            ],
        )
        .unwrap();
    let health = storage.context_index_health(scope).unwrap();
    assert_eq!((health.source_count, health.chunk_count), (1, 2));
    assert!(health.word_index_ok);
    assert!(health.trigram_index_ok);

    let (record, chunks) = storage
        .get_context_source(scope, &source.id)
        .unwrap()
        .unwrap();
    assert_eq!(record.id, source.id);
    assert_eq!(chunks.len(), 2);
    assert!(chunks[0].content.contains("alpha"));
    assert!(chunks[1].content.contains("beta"));
    let (by_label, _) = storage
        .get_context_source(scope, "notes.md")
        .unwrap()
        .unwrap();
    assert_eq!(by_label.id, source.id);
    assert!(storage
        .get_context_source(scope, "missing")
        .unwrap()
        .is_none());

    // Removing a chunk without updating the FTS indexes makes the integrity check report an out-of-sync index.
    storage
        .conn
        .lock()
        .unwrap()
        .execute_batch(
            "DROP TRIGGER context_chunks_fts_ad; \
             DROP TRIGGER context_chunks_trigram_ad; \
             DELETE FROM context_chunks WHERE id = 1;",
        )
        .unwrap();
    let broken = storage.context_index_health(scope).unwrap();
    assert_eq!(broken.word_index_rows, 2);
    assert_eq!(broken.trigram_index_rows, 2);
    assert!(!broken.word_index_ok);
    assert!(!broken.trigram_index_ok);
}
