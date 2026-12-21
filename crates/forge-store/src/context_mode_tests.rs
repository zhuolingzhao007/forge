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
        storage.search_context_chunks(scope, &["中文内容".into()], None, None, 10).unwrap().len(),
        1
    );
    let accented = storage
        .insert_context_source(scope, "Accented", "text", 6, 0, &[(1, "ÄÖÜ case check".to_string())])
        .unwrap();
    assert_eq!(
        storage.search_context_chunks(scope, &["ÄÖÜ".into()], None, None, 10).unwrap().len(),
        1
    );
    assert!(storage.search_context_chunks(scope, &["%".into()], None, None, 10).unwrap().is_empty());
    assert!(storage.search_context_chunks(scope, &["_".into()], None, None, 10).unwrap().is_empty());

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
        .search_context_chunks(scope, &["gamma".into()], None, Some(&[source.id.clone()]), 10)
        .unwrap();
    assert_eq!(by_source.len(), 1);
    assert!(storage
        .search_context_chunks(scope, &["gamma".into()], None, Some(&[]), 10)
        .unwrap()
        .is_empty());

    storage.set_context_returned_bytes(scope, &source.id, 34).unwrap();
    let stats = storage.context_stats(scope).unwrap();
    assert_eq!((stats.source_count, stats.chunk_count, stats.indexed_bytes, stats.returned_bytes), (2, 3, 76, 34));

    // Duplicate labels: a label purge removes only the newest matching source.
    let dup = storage
        .insert_context_source(scope, "build.log", "command", 4, 0, &[(1, "duplicate".to_string())])
        .unwrap();
    assert_ne!(dup.id, source.id);
    let (sources, chunks) = storage.purge_context_sources(scope, Some("build.log"), false).unwrap();
    assert_eq!((sources, chunks), (1, 1));
    assert!(storage
        .search_context_chunks(scope, &["duplicate".into()], None, None, 10)
        .unwrap()
        .is_empty());
    // The original source with the same label still exists and can be purged by id.
    let (sources, chunks) = storage.purge_context_sources(scope, Some(&source.id), false).unwrap();
    assert_eq!((sources, chunks), (1, 2));
    assert!(storage.search_context_chunks(scope, &["alpha".into()], None, None, 10).unwrap().is_empty());
    assert_eq!(storage.list_context_sources("/tmp/other", 10).unwrap().len(), 1);
    assert_eq!(storage.purge_context_sources(scope, None, false).unwrap(), (0, 0));

    let (sources, chunks) = storage.purge_context_sources(scope, None, true).unwrap();
    assert_eq!((sources, chunks), (1, 1)); // accented source only
    assert!(storage.list_context_sources(scope, 10).unwrap().is_empty());
    let _ = accented;
}
