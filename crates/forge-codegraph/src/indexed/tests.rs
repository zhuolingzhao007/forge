use super::*;
use std::sync::Barrier;

struct Project {
    directory: PathBuf,
    root: PathBuf,
    cache: PathBuf,
}

impl Project {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("forge-index-{}", uuid::Uuid::new_v4()));
        let root = directory.join("workspace");
        let cache = directory.join("cache");
        fs::create_dir_all(&root).unwrap();
        Self {
            directory,
            root,
            cache,
        }
    }

    fn provider(&self) -> IndexedCodeGraphProvider {
        IndexedCodeGraphProvider::new(self.root.clone(), self.cache.clone())
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn request(name: &str) -> GraphContextRequest {
    GraphContextRequest {
        symbol: name.into(),
        ..Default::default()
    }
}

#[test]
fn selects_overloads_in_the_selected_file_after_lines_move() {
    let project = Project::new();
    project.write("a.rs", "fn new() {}\n");
    let body = "impl A {\n fn new() -> Self {\n A\n }\n}\nimpl B {\n fn new() -> Self {\n B\n }\n}";
    project.write("b.rs", body);
    let provider = Arc::new(project.provider());
    let root = &project.root;
    let before = provider.search(root, "new", 10).unwrap();
    assert_eq!(before.len(), 3);
    assert!(!project.cache.exists());
    assert_ne!(before[1].stable_key, before[2].stable_key);
    provider.refresh(false, |_| true).unwrap();
    assert_eq!(before, provider.search(root, "new", 10).unwrap());
    let chosen = &before[2];
    let ctx = provider.context_at(root, &request("new"), chosen).unwrap();
    assert!(ctx.definition.contains("\n B"));
    assert_eq!(provider.impact_at(root, chosen, 1).unwrap().symbol, *chosen);
    let service = EngineeringGraphService::new(provider.clone());
    let explored = service
        .explore(
            root,
            &ExploreRequest {
                files: vec!["b.rs".into()],
                symbols: vec!["new".into()],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(explored.results.iter().all(|ctx| ctx.symbol.path == "b.rs"));
    project.write("b.rs", format!("\n\n{body}"));
    let fresh = provider.context_at(root, &request("new"), chosen).unwrap();
    assert_eq!(fresh.symbol.line, chosen.line + 2);
    assert_eq!(
        provider.metadata().freshness,
        GraphFreshness::PartiallyStale
    );
    provider.refresh_paths(&["b.rs".into()], |_| true).unwrap();
    assert_eq!(
        provider.impact_at(root, chosen, 1).unwrap().symbol.line,
        chosen.line + 2
    );
    assert!(provider
        .context_at(
            root,
            &request("new"),
            &SymbolInfo {
                stable_key: "invalid".into(),
                ..chosen.clone()
            }
        )
        .is_err());
    assert!(provider.search(&project.directory, "new", 10).is_err());
}

#[test]
fn refreshes_references_deletions_renames_and_missed_events() {
    let project = Project::new();
    let provider = project.provider();
    let root = &project.root;
    let initial = provider.refresh(false, |_| true).unwrap();
    assert_eq!(initial.files, 0);
    project.write("api.rs", "fn serve() {}\n");
    project.write("lib.rs", "fn caller() { serve(); }\n");
    project.write("tests/check.rs", "fn test_it() { caller(); }\n");
    let added = provider
        .refresh_paths(&["api.rs".into(), "lib.rs".into(), "tests".into()], |_| {
            true
        })
        .unwrap();
    assert_eq!((added.files, added.changed, added.symbols), (3, 3, 3));
    assert_eq!(
        provider.context(root, &request("serve")).unwrap().consumers[0].path,
        "lib.rs"
    );
    assert_eq!(
        provider.impact(root, "serve", 2).unwrap().tests,
        ["tests/check.rs"]
    );
    let untouched = provider.refresh(false, |_| true).unwrap();
    assert_eq!(untouched.changed, 0);
    assert_eq!(
        untouched.metadata.graph_revision,
        added.metadata.graph_revision
    );
    fs::rename(root.join("lib.rs"), root.join("caller.rs")).unwrap();
    fs::remove_dir_all(root.join("tests")).unwrap();
    let moved = provider
        .refresh_paths(
            &["lib.rs".into(), "caller.rs".into(), "tests".into()],
            |_| true,
        )
        .unwrap();
    assert_eq!(moved.changed, 3);
    let impact = provider.impact(root, "serve", 2).unwrap();
    assert_eq!(impact.affected_files[0].path, "caller.rs");
    assert!(impact.tests.is_empty());
    project.write("caller.rs", "fn caller() { other(); }\n");
    let (send, recv) = std::sync::mpsc::channel();
    provider.set_notifier(move |paths| send.send(paths.to_vec()).unwrap());
    provider.invalidate(&[]);
    assert!(recv.recv().unwrap().is_empty());
    assert_eq!(
        provider
            .refresh_paths(&["api.rs".into()], |_| true)
            .unwrap()
            .changed,
        1
    );
    assert!(provider
        .impact(root, "serve", 2)
        .unwrap()
        .affected_files
        .is_empty());
    assert!(provider
        .refresh_paths(&["../oops.rs".into()], |_| true)
        .is_err());
}

#[test]
fn explicit_rebuild_isolates_only_a_corrupt_graph_and_reindexes_sources() {
    for malformed_page in [false, true] {
        let project = Project::new();
        project.write("lib.rs", "fn before() {}\n");
        let graph = project.provider();
        let previous = graph.refresh(false, |_| true).unwrap();
        let database = project.cache.join("graph.db");
        let damaged = if malformed_page {
            // Keep the schema readable. This fails when loading the publication,
            // after the initial open and schema setup have both succeeded.
            let db = Connection::open(&database).unwrap();
            let page: usize = db
                .query_row(
                    "SELECT rootpage FROM sqlite_schema WHERE name='publication'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let page_size: usize = db
                .query_row("PRAGMA page_size", [], |row| row.get(0))
                .unwrap();
            drop(db);
            let mut bytes = fs::read(&database).unwrap();
            bytes[(page - 1) * page_size] = 0; // Invalid b-tree page type (SQLITE_CORRUPT).
            bytes
        } else {
            b"This file is not an SQLite database.".to_vec()
        };
        fs::write(&database, &damaged).unwrap();
        for name in ["forge.db", "graph.lock", "graph.db.backup"] {
            fs::write(project.cache.join(name), name).unwrap();
        }
        project.write("lib.rs", "fn after() {}\n");
        assert!(graph.refresh(false, |_| true).is_err());
        assert_eq!(fs::read(&database).unwrap(), damaged);
        if !malformed_page {
            for name in ["graph.db-shm", "graph.db-wal"] {
                fs::write(project.cache.join(name), name).unwrap();
            }
        }
        let restored = graph.refresh(true, |_| true).unwrap();
        assert_eq!(restored.metadata.freshness, GraphFreshness::Current);
        assert!(restored.metadata.graph_revision > previous.metadata.graph_revision);
        let reopened = project.provider();
        assert_eq!(
            reopened.search(&project.root, "after", 10).unwrap().len(),
            1
        );
        assert!(reopened
            .search(&project.root, "before", 10)
            .unwrap()
            .is_empty());
        for name in ["forge.db", "graph.lock", "graph.db.backup"] {
            assert_eq!(fs::read_to_string(project.cache.join(name)).unwrap(), name);
        }
        let isolated: Vec<_> = fs::read_dir(&project.cache)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect();
        assert_eq!(isolated.len(), 1);
        assert_eq!(fs::read(isolated[0].join("graph.db")).unwrap(), damaged);
        // SQLite can unlink its sidecars before reporting the corrupt header.
        // A reopened writer must see a consistent graph either way.
        let db = Connection::open(&database).unwrap();
        let check: String = db
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok");
    }
}

#[test]
#[cfg(unix)]
fn graph_writes_refuse_an_alias_of_the_main_database() {
    let project = Project::new();
    fs::create_dir_all(&project.cache).unwrap();
    let main = project.cache.join("forge.db");
    let path = project.cache.join("graph.db");
    Connection::open(&main)
        .unwrap()
        .execute_batch("CREATE TABLE events(id INTEGER);")
        .unwrap();
    let original = fs::read(&main).unwrap();
    let graph = project.provider();
    std::os::unix::fs::symlink(&main, &path).unwrap();
    assert!(graph.refresh(true, |_| true).is_err());
    assert_eq!(fs::read(&main).unwrap(), original);
    fs::remove_file(&path).unwrap();
    fs::hard_link(&main, &path).unwrap();
    assert!(graph.refresh(true, |_| true).is_err());
    assert_eq!(fs::read(&main).unwrap(), original);
}

#[test]
fn failed_increment_keeps_previous_publication_and_retries_after_reopen() {
    let project = Project::new();
    project.write("x.rs", "fn before() {}\n");
    let graph = project.provider();
    let published = graph.refresh(false, |_| true).unwrap();
    let db = Connection::open(project.cache.join("graph.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER interrupt BEFORE INSERT ON symbols BEGIN SELECT RAISE(ABORT,'stop'); END",
    )
    .unwrap();
    project.write("x.rs", "fn after() {}\n");
    assert!(graph.refresh_paths(&["x.rs".into()], |_| true).is_err());
    assert!(graph.refresh(true, |_| true).is_err());
    assert_eq!(graph.status().metadata.freshness, GraphFreshness::Stale);
    assert_eq!(graph.search(&project.root, "before", 10).unwrap().len(), 1);
    assert!(graph.search(&project.root, "after", 10).unwrap().is_empty());
    db.execute_batch("DROP TRIGGER interrupt").unwrap();
    drop(db);
    drop(graph);
    let reopened = project.provider();
    assert_eq!(
        reopened.status().metadata.source_snapshot,
        published.metadata.source_snapshot
    );
    let next = reopened.refresh(false, |_| true).unwrap();
    assert_eq!(next.changed, 1);
    assert_eq!(
        next.metadata.graph_revision,
        published.metadata.graph_revision + 1
    );
    assert_eq!(
        reopened.search(&project.root, "after", 10).unwrap().len(),
        1
    );
    assert!(reopened
        .search(&project.root, "before", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn invalidations_during_refresh_survive_until_the_changed_paths_are_checked() {
    let project = Project::new();
    let root = &project.root;
    let graph = IndexedCodeGraphProvider::new(root.clone(), root.join("cache"));
    project.write("a.rs", "fn before() {}");
    project.write("b.rs", "fn other() {}");
    let initial = graph.refresh(false, |_| true).unwrap();
    assert_eq!((initial.files, initial.skipped), (2, 0));
    let stale = graph
        .refresh(false, |event| {
            if event.processed == 1 {
                project.write("a.rs", "fn changed() {}");
                graph.invalidate(&["a.rs".into()]);
            }
            true
        })
        .unwrap();
    assert_eq!(stale.changed, 0);
    assert_eq!(stale.metadata.freshness, GraphFreshness::PartiallyStale);
    let changed = graph.symbols_in_file(root, "a.rs").unwrap();
    assert_eq!(
        graph
            .context_at(root, &request("changed"), &changed[0])
            .unwrap()
            .symbol,
        changed[0]
    );
    let latest = graph.refresh_paths(&["b.rs".into()], |_| true).unwrap();
    assert_eq!(latest.changed, 1);
    assert_eq!(latest.metadata.freshness, GraphFreshness::Current);
    assert!(graph.search(root, "before", 10).unwrap().is_empty());
    assert_eq!(graph.search(root, "changed", 10).unwrap().len(), 1);
}

#[test]
fn staged_rebuild_can_be_cancelled_while_previous_snapshot_remains_queryable() {
    let project = Project::new();
    let graph = project.provider();
    project.write("a.rs", "fn before() {}\n");
    let initial = graph.refresh(false, |_| true).unwrap();
    for i in 0..75 {
        project.write(&format!("f{i}.rs"), format!("fn f{i}() {{}}\n"));
    }
    let cancel = graph.refresh(true, |p| {
        if p.processed < 70 {
            return true;
        }
        assert!(graph.search(&project.root, "f0", 10).unwrap().is_empty());
        false
    });
    assert!(cancel.is_err());
    let reopened = project.provider();
    assert_eq!(
        reopened.metadata().graph_revision,
        initial.metadata.graph_revision
    );
    assert!(reopened.search(&project.root, "f0", 10).unwrap().is_empty());
    let done = reopened.refresh(true, |_| true).unwrap();
    assert_eq!(done.files, 76);
    assert_eq!(
        done.metadata.graph_revision,
        initial.metadata.graph_revision + 1
    );
}

#[test]
fn parallel_first_open_publishes_only_one_index() {
    let project = Project::new();
    project.write("first.rs", "fn first() {}\n");
    let ready = Arc::new(Barrier::new(2));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let graph = project.provider();
            let ready = ready.clone();
            std::thread::spawn(move || {
                ready.wait();
                graph.refresh(false, |_| true).unwrap()
            })
        })
        .collect();
    let results: Vec<_> = threads
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert!(results
        .iter()
        .all(|status| status.metadata.graph_revision == 1));
    assert_eq!(
        results.iter().map(|status| status.changed).sum::<usize>(),
        1
    );
}

#[test]
fn revoking_slots_invalidates_even_a_reissued_generation() {
    let project = Project::new();
    let graph = project.provider();
    let root = project.directory.join("slot");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("main.rs"), "fn shared() {}\n").unwrap();
    let old = graph.slot_view(root.clone(), 7);
    let peer = graph.slot_view(root.clone(), 7);
    assert!(graph.has_active_slots());
    assert_eq!(old.search(&root, "shared", 10).unwrap().len(), 1);
    graph.revoke_slots();
    assert!(!graph.has_active_slots());
    let replacement = graph.slot_view(root.clone(), 7);
    assert!(old.search(&root, "shared", 10).is_err());
    assert!(peer.workspace_generation(&root).is_err());
    assert_eq!(replacement.search(&root, "shared", 10).unwrap().len(), 1);
    drop(replacement);
    assert!(!graph.has_active_slots());
}

#[test]
fn slot_reuse_revokes_old_results_and_isolates_changes() {
    let project = Project::new();
    let graph = project.provider();
    project.write("main.rs", "fn shared() {}\n");
    project.write("gone.rs", "fn gone() {}\n");
    graph.refresh(false, |_| true).unwrap();
    let one = project.directory.join("slot1");
    let two = project.directory.join("slot2");
    for root in [&one, &two] {
        fs::create_dir(root).unwrap();
        fs::copy(project.root.join("main.rs"), root.join("main.rs")).unwrap();
    }
    let first = graph.slot_view(one.clone(), 1);
    let second = graph.slot_view(two.clone(), 2);
    assert_eq!(first.workspace_generation(&one).unwrap(), Some(1));
    assert_eq!(graph.workspace_generation(&project.root).unwrap(), None);
    assert_eq!(first.search(&one, "shared", 10).unwrap().len(), 1);
    assert!(first.search(&one, "gone", 10).unwrap().is_empty());
    fs::write(one.join("main.rs"), "fn changed() {}\n").unwrap();
    fs::write(one.join("extra.rs"), "fn extra() { changed(); }\n").unwrap();
    fs::write(two.join("main.rs"), "fn another() {}\n").unwrap();
    assert_eq!(
        first.context(&one, &request("changed")).unwrap().consumers[0].path,
        "extra.rs"
    );
    assert!(first.search(&one, "another", 10).unwrap().is_empty());
    assert_eq!(second.search(&two, "another", 10).unwrap().len(), 1);
    assert!(second.search(&one, "changed", 10).is_err());
    assert_eq!(graph.search(&project.root, "shared", 10).unwrap().len(), 1);
    let symbols = first.search(&one, "", 10).unwrap();
    let reports = first.impacts_at(&one, &symbols, 1).unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[1].affected_files[0].path, "extra.rs");
    let reused = graph.slot_view(one.clone(), 3);
    assert!(first.search(&one, "changed", 10).is_err());
    assert!(first.workspace_generation(&one).is_err());
    assert!(first.workspace_files(&one).is_err());
    assert!(first.impacts_at(&one, &symbols, 1).is_err());
    assert_eq!(first.metadata().freshness, GraphFreshness::Stale);
    assert_eq!(reused.metadata().graph_revision, 3);
    drop(graph);
    assert_eq!(reused.search(&one, "changed", 10).unwrap().len(), 1);
}

#[test]
fn literal_search_order_and_source_boundaries_match_local_queries() {
    let project = Project::new();
    let graph = project.provider();
    let root = &project.root;
    project.write("a.rs", "fn first_a() {}\nfn SECOND_A() {}\nfn OTHER() {}\n");
    project.write("b.rs", "fn A() {}\nfn second_a() {}\n");
    project.write("secret.rs", "fn secret() {}\n");
    project.write(".gitignore", "secret.rs\n");
    project.write("target/generated.rs", "fn generated() {}\n");
    project.write("big.rs", vec![b' '; MAX_FILE_BYTES as usize + 1]);
    project.write("binary.rs", b"fn binary() {}\0");
    project.write("readme.md", "# test");
    #[cfg(unix)]
    {
        fs::write(project.directory.join("outside.rs"), "fn outside() {}\n").unwrap();
        std::os::unix::fs::symlink(project.directory.join("outside.rs"), root.join("link.rs"))
            .unwrap();
        std::os::unix::fs::symlink(&project.directory, root.join("linked")).unwrap();
    }
    let status = graph.refresh(false, |_| true).unwrap();
    assert_eq!(status.files, 2);
    assert_eq!(status.skipped, 4);
    assert_eq!(
        graph.workspace_files(root).unwrap(),
        workspace_files(root).unwrap()
    );
    project.write("new.md", "notes");
    assert!(!graph
        .workspace_files(root)
        .unwrap()
        .contains(&"new.md".to_owned()));
    graph.invalidate(&["new.md".to_owned()]);
    assert_eq!(
        graph.workspace_files(root).unwrap(),
        workspace_files(root).unwrap()
    );
    assert!(graph.workspace_files(&project.directory).is_err());
    let local = LocalCodeGraphProvider::new();
    for q in [
        "A",
        "_",
        "%",
        "second_a",
        "SEC",
        "",
        "other",
        "outside",
        "secret",
        "binary",
        "generated",
    ] {
        assert_eq!(
            graph.search(root, q, 20).unwrap(),
            local.search(root, q, 20).unwrap()
        );
    }
    assert_eq!(graph.search(root, "A", 10).unwrap()[0].path, "b.rs");
    assert!(graph.search(root, "%", 10).unwrap().is_empty());
    assert_eq!(graph.search(root, "_", 10).unwrap().len(), 3);
    for path in [
        "../outside.rs",
        "link.rs",
        "linked/outside.rs",
        "secret.rs",
        "target/generated.rs",
    ] {
        assert!(graph.symbols_in_file(root, path).is_err(), "{path}");
    }
}

#[test]
fn git_subdirectory_includes_tracked_and_unignored_new_files_only() {
    let project = Project::new();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(&project.root)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "-q"]);
    project.write("outside.rs", "fn outside() {}\n");
    project.write("sub/tracked.rs", "fn tracked() {}\n");
    git(&["add", "sub/tracked.rs"]);
    project.write(".gitignore", "**/tracked.rs\n**/ignored.rs\n");
    project.write("sub/ignored.rs", "fn invisible() {}\n");
    project.write("sub/new.rs", "fn visible() {}\n");
    let sub = project.root.join("sub");
    assert_eq!(workspace_files(&sub).unwrap(), ["new.rs", "tracked.rs"]);
    assert_eq!(file_symbols(&sub, "tracked.rs").unwrap()[0].name, "tracked");
    assert!(file_symbols(&sub, "ignored.rs").is_err());
    let graph = IndexedCodeGraphProvider::new(sub.clone(), project.cache.clone());
    graph.refresh(false, |_| true).unwrap();
    fs::remove_file(sub.join("tracked.rs")).unwrap();
    graph
        .refresh_paths(&["tracked.rs".into()], |_| true)
        .unwrap();
    let symbols = graph.search(&sub, "", 10).unwrap();
    assert_eq!(symbols.len(), 1);
    assert_eq!(symbols[0].name, "visible");
}
