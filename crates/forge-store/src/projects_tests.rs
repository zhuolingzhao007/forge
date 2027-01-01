use super::*;
use std::collections::HashSet;
use std::fs;

struct Fixture {
    store: Storage,
    dirs: Vec<std::path::PathBuf>,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "forge-project-remove-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        Self {
            store: Storage::open_in_memory().unwrap(),
            dirs: vec![base],
        }
    }

    fn dir(&self, name: &str) -> String {
        let d = self.dirs[0].join(name);
        fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap().to_string_lossy().into_owned()
    }

    /// Mirrors `ProjectService::open_project`, which always generates a fresh candidate ID.
    fn register_with_fresh_candidate_id(&self, root: &str) -> Project {
        self.store
            .register_project(
                &Project {
                    id: ProjectId::new(),
                    name: "reopened".into(),
                    root: root.to_string(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                },
                None,
            )
            .unwrap()
    }

    fn register(&self, id: &str, root: &str) -> Project {
        self.store
            .register_project(
                &Project {
                    id: ProjectId::from(id.to_string()),
                    name: id.to_string(),
                    root: root.to_string(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                },
                None,
            )
            .unwrap()
    }

    fn add_history(&self, project: &Project, run_status: RunStatus, tag: &str) -> Run {
        let run = Run {
            id: RunId::from(format!("run-{}-{}", project.id.as_str(), tag)),
            project_id: project.id.clone(),
            request: "change code".into(),
            strategy: ExecutionStrategy::Focused,
            status: run_status,
            risk: RiskLevel::Low,
            base_revision: Some("abc".into()),
            plan_revision: 0,
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        self.store.insert_run(&run).unwrap();
        self.store
            .append_event(NewEvent {
                project_id: Some(project.id.to_string()),
                run_id: Some(run.id.to_string()),
                task_id: None,
                attempt_id: None,
                event_type: "run.completed".into(),
                payload_json: "{}".into(),
            })
            .unwrap();

        let now = now_millis();
        let conv = Conversation {
            id: ConversationId::from(format!("conv-{}", tag)),
            project_id: Some(project.id.clone()),
            title: format!("chat {tag}"),
            mode: ConversationMode::Chat,
            participants: vec![ConversationParticipant {
                participant_id: "user".into(),
                role: "owner".into(),
            }],
            active_team: None,
            active_runs: vec![],
            revision: 1,
            last_message_seq: 0,
            created_at: now,
            updated_at: now,
        };
        self.store.insert_conversation(&conv).unwrap();
        self.store
            .append_message(
                conv.id.as_str(),
                SenderKind::User,
                Some("user"),
                &[ContentPart::Text {
                    text: "hello".into(),
                }],
                None,
                "complete",
            )
            .unwrap();

        self.store
            .insert_knowledge(&KnowledgeItem {
                id: format!("k-{}", tag),
                project_id: Some(project.id.to_string()),
                kind: "rule".into(),
                title: "rule".into(),
                content: "keep tests".into(),
                source: None,
                created_at: now,
                updated_at: now,
                enabled: true,
                applied_count: 0,
                last_applied_at: None,
            })
            .unwrap();
        run
    }

    fn project_count(&self, project_id: &str, table: &str) -> i64 {
        self.store
            .conn
            .lock()
            .unwrap()
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE project_id=?1"),
                [project_id],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn fk_violations(&self) -> i64 {
        let conn = self.store.conn.lock().unwrap();
        let mut stmt = conn.prepare("PRAGMA foreign_key_check").unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut n = 0;
        while rows.next().unwrap().is_some() {
            n += 1;
        }
        n
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for d in &self.dirs {
            let _ = fs::remove_dir_all(d);
        }
    }
}

#[test]
fn cascade_plan_covers_every_project_scoped_table_without_duplicates() {
    let store = Storage::open_in_memory().unwrap();
    let conn = store.conn.lock().unwrap();
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    let direct: HashSet<&str> = crate::project_delete::DIRECT_PROJECT_TABLES
        .iter()
        .copied()
        .collect();
    let child: HashSet<&str> = crate::project_delete::CHILD_TABLE_FILTERS
        .iter()
        .map(|(t, _)| *t)
        .collect();
    assert_eq!(
        direct.len(),
        crate::project_delete::DIRECT_PROJECT_TABLES.len(),
        "duplicate direct tables"
    );
    assert_eq!(
        child.len(),
        crate::project_delete::CHILD_TABLE_FILTERS.len(),
        "duplicate child tables"
    );
    assert!(
        direct.is_disjoint(&child),
        "table listed in both direct and child cascade lists"
    );
    assert!(
        direct.contains("runs") && direct.contains("missions") && direct.contains("conversations")
    );

    for table in &tables {
        let mut cols = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap();
        let has_project_id = cols
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .any(|c| c.unwrap() == "project_id");
        if has_project_id && table != "projects" {
            assert!(
                direct.contains(table.as_str()),
                "table {table} has project_id but is missing from cascade plan"
            );
        }
    }
    for table in direct.iter().chain(child.iter()) {
        assert!(
            tables.iter().any(|t| t == table),
            "cascade references non-existent table {table}"
        );
    }
}

#[test]
fn archive_hides_project_preserves_history_and_register_restores_it() {
    let fx = Fixture::new("archive");
    let a = fx.register("p-a", &fx.dir("a"));
    let b = fx.register("p-b", &fx.dir("b"));
    fx.add_history(&a, RunStatus::Completed, "a1");
    fx.add_history(&b, RunStatus::Completed, "b1");

    assert_eq!(fx.store.list_projects().unwrap().len(), 2);
    fx.store.archive_project(&a.id.to_string()).unwrap();

    let listed: Vec<String> = fx
        .store
        .list_projects()
        .unwrap()
        .into_iter()
        .map(|p| p.id.to_string())
        .collect();
    assert_eq!(
        listed,
        vec![b.id.to_string()],
        "archived project must disappear from list_projects"
    );
    // History and directory binding remain intact for archived projects.
    assert!(fx.store.find_project_by_root(&a.root).unwrap().is_some());
    assert_eq!(fx.project_count(&a.id.to_string(), "runs"), 1);
    assert_eq!(fx.project_count(&a.id.to_string(), "conversations"), 1);
    assert_eq!(fx.project_count(&a.id.to_string(), "knowledge_items"), 1);

    // Re-opening the same folder unarchives it and brings back the exact same project entry.
    let restored = fx.register_with_fresh_candidate_id(&a.root);
    assert_eq!(restored.id, a.id);
    assert_eq!(fx.store.list_projects().unwrap().len(), 2);
    assert_eq!(fx.project_count(&a.id.to_string(), "runs"), 1);
}

#[test]
fn delete_project_cascades_all_child_records_and_preserves_other_projects() {
    let fx = Fixture::new("cascade");
    let a = fx.register("p-a", &fx.dir("a"));
    let b = fx.register("p-b", &fx.dir("b"));
    fx.add_history(&a, RunStatus::Completed, "a1");
    fx.add_history(&a, RunStatus::Completed, "a2");
    fx.add_history(&b, RunStatus::Completed, "b1");

    let deleted_runs = fx.store.delete_project(&a.id.to_string()).unwrap();
    assert_eq!(deleted_runs, 2);
    assert_eq!(fx.project_count(&a.id.to_string(), "runs"), 0);
    assert_eq!(fx.project_count(&a.id.to_string(), "conversations"), 0);
    assert_eq!(fx.project_count(&a.id.to_string(), "knowledge_items"), 0);
    assert_eq!(fx.project_count(&b.id.to_string(), "runs"), 1);
    assert_eq!(fx.project_count(&b.id.to_string(), "conversations"), 1);
    assert_eq!(fx.project_count(&b.id.to_string(), "knowledge_items"), 1);

    // Engine-level foreign key integrity and no leftover TEMP tables on the shared connection.
    assert_eq!(fx.fk_violations(), 0);
    let temp_count: i64 = fx
        .store
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_temp_master WHERE name LIKE 'temp_del_%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(temp_count, 0, "temporary cascade tables must be dropped");

    // P2 can be cleanly cascade-deleted afterwards too (no cross-project residue or temp table collisions).
    assert_eq!(fx.store.delete_project(&b.id.to_string()).unwrap(), 1);
    assert_eq!(fx.store.list_projects().unwrap().len(), 0);
    assert_eq!(fx.fk_violations(), 0);
}

#[test]
fn busy_project_allows_archive_and_cascade_delete() {
    let fx = Fixture::new("busy");
    let a = fx.register("p-a", &fx.dir("a"));
    let busy = fx.add_history(&a, RunStatus::Executing, "a-busy");
    fx.store
        .acquire_run_lease(busy.id.as_str(), "test-busy", None, 1, 30_000)
        .unwrap()
        .unwrap();

    fx.store.archive_project(&a.id.to_string()).unwrap();
    assert!(fx.store.list_projects().unwrap().is_empty());
    assert!(fx.store.get_run(busy.id.as_str()).unwrap().is_some());

    let restored = fx.register_with_fresh_candidate_id(&a.root);
    assert_eq!(restored.id, a.id);
    assert_eq!(fx.store.delete_project(&a.id.to_string()).unwrap(), 1);
    assert!(fx.store.get_run(busy.id.as_str()).unwrap().is_none());
    assert!(fx.store.list_projects().unwrap().is_empty());
}

#[test]
fn expired_or_missing_run_lease_does_not_block_removal() {
    let fx = Fixture::new("stale");
    let a = fx.register("p-a", &fx.dir("a"));
    let expired = fx.add_history(&a, RunStatus::Executing, "a-expired");
    fx.add_history(&a, RunStatus::Executing, "a-no-lease");
    fx.store
        .acquire_run_lease(expired.id.as_str(), "dead-pid", None, 1, 1)
        .unwrap()
        .unwrap();
    fx.store
        .conn
        .lock()
        .unwrap()
        .execute(
            "UPDATE run_leases SET expires_at=0 WHERE run_id=?1",
            [expired.id.as_str()],
        )
        .unwrap();

    fx.store.archive_project(&a.id.to_string()).unwrap();
    assert!(fx.store.list_projects().unwrap().is_empty());

    let restored = fx.register_with_fresh_candidate_id(&a.root);
    assert_eq!(restored.id, a.id);
    assert_eq!(fx.store.delete_project(&a.id.to_string()).unwrap(), 2);
    assert_eq!(fx.store.list_projects().unwrap().len(), 0);
}

#[test]
fn delete_project_removes_non_fk_history_rows_without_leaking_or_idempotency_pollution() {
    let fx = Fixture::new("nonfk");
    let a = fx.register("p-a", &fx.dir("a"));
    let b = fx.register("p-b", &fx.dir("b"));
    let ra = fx.add_history(&a, RunStatus::Completed, "a-r");
    let rb = fx.add_history(&b, RunStatus::Completed, "b-r");

    // Seed child tables that have NO declared SQL FOREIGN KEY constraints (real foreign keys stay ON).
    {
        let conn = fx.store.conn.lock().unwrap();
        for (pid, mid, rid, root, tag) in [
            (
                a.id.to_string(),
                "m-a",
                ra.id.to_string(),
                a.root.clone(),
                "a",
            ),
            (
                b.id.to_string(),
                "m-b",
                rb.id.to_string(),
                b.root.clone(),
                "b",
            ),
        ] {
            conn.execute(
                "INSERT INTO missions(id, project_id, title, objective, pipeline, status, created_at, updated_at) VALUES (?1, ?2, 't', 'o', 'quick', 'completed', 1, 1)",
                params![mid, pid],
            ).unwrap();
            conn.execute(
                "INSERT INTO mission_events(mission_id, ts, actor, type, payload, idem_key) VALUES (?1, 1, 'test', 'mission.created', '{}', ?2)",
                params![mid, format!("idem-{tag}")],
            ).unwrap();
            conn.execute(
                "INSERT INTO plan_revisions(run_id, revision, proposal_json, graph_json, fingerprint, created_at) VALUES (?1, 1, '{}', '{}', 'fp', 1)",
                [rid.as_str()],
            ).unwrap();
            conn.execute(
                "INSERT INTO tool_calls(id, session_id, run_id, name, arguments_json, success, duration_ms, created_at) VALUES (?1, 's1', ?2, 'write_file', '{}', 1, 5, 1)",
                params![format!("tc-{tag}"), rid],
            ).unwrap();
            conn.execute(
                "INSERT INTO context_sources(id, scope, label, kind, bytes, chunks, created_at) VALUES (?1, ?2, 'ctx', 'file', 10, 1, 1)",
                params![format!("cs-{tag}"), root],
            ).unwrap();
            conn.execute(
                "INSERT INTO context_chunks(source_id, scope, chunk_index, content, created_at) VALUES (?1, ?2, 0, 'content', 1)",
                params![format!("cs-{tag}"), root],
            ).unwrap();
        }
        // extra knowledge items per project with dependencies/invalidations
        for (item_id, path) in [("k-a", "/nonfk-a/src.rs"), ("k-b", "/nonfk-b/src.rs")] {
            conn.execute(
                "INSERT INTO knowledge_items(id, project_id, kind, title, content, created_at, updated_at, enabled) VALUES (?1, ?2, 'rule', 'r', 'c', 1, 1, 1)",
                params![item_id, if item_id == "k-a" { a.id.to_string() } else { b.id.to_string() }],
            ).unwrap();
            conn.execute("INSERT OR IGNORE INTO knowledge_dependencies(knowledge_id, dependency_path, created_at) VALUES (?1, ?2, 1)", params![item_id, path]).unwrap();
            conn.execute("INSERT OR IGNORE INTO knowledge_invalidations(knowledge_id, path, created_at) VALUES (?1, ?2, 1)", params![item_id, path]).unwrap();
        }
    }

    // Database must be 100% FK-valid before deleting.
    assert_eq!(fx.fk_violations(), 0);
    fx.store.delete_project(&a.id.to_string()).unwrap();
    assert_eq!(fx.fk_violations(), 0);

    let scalar = |sql: &str| -> i64 {
        fx.store
            .conn
            .lock()
            .unwrap()
            .query_row(sql, [], |r| r.get(0))
            .unwrap()
    };
    // All non-FK child records of project A are gone (no stale idem_key or context scope leakage).
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM mission_events WHERE mission_id='m-a'"
        )),
        0
    );
    assert_eq!(
        scalar("SELECT COUNT(*) FROM mission_events WHERE idem_key='idem-a'"),
        0
    );
    assert_eq!(scalar("SELECT COUNT(*) FROM missions WHERE id='m-a'"), 0);
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM plan_revisions WHERE run_id='{}'",
            ra.id.to_string()
        )),
        0
    );
    assert_eq!(scalar("SELECT COUNT(*) FROM tool_calls WHERE id='tc-a'"), 0);
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM context_sources WHERE scope='{}'",
            a.root
        )),
        0
    );
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM context_chunks WHERE scope='{}'",
            a.root
        )),
        0
    );
    assert_eq!(
        scalar("SELECT COUNT(*) FROM knowledge_dependencies WHERE knowledge_id='k-a'"),
        0
    );
    assert_eq!(
        scalar("SELECT COUNT(*) FROM knowledge_invalidations WHERE knowledge_id='k-a'"),
        0
    );

    // Project B rows are completely untouched.
    assert_eq!(
        scalar("SELECT COUNT(*) FROM mission_events WHERE mission_id='m-b'"),
        1
    );
    assert_eq!(
        scalar("SELECT COUNT(*) FROM mission_events WHERE idem_key='idem-b'"),
        1
    );
    assert_eq!(scalar("SELECT COUNT(*) FROM missions WHERE id='m-b'"), 1);
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM plan_revisions WHERE run_id='{}'",
            rb.id.to_string()
        )),
        1
    );
    assert_eq!(scalar("SELECT COUNT(*) FROM tool_calls WHERE id='tc-b'"), 1);
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM context_sources WHERE scope='{}'",
            b.root
        )),
        1
    );
    assert_eq!(
        scalar(&format!(
            "SELECT COUNT(*) FROM context_chunks WHERE scope='{}'",
            b.root
        )),
        1
    );
    assert_eq!(
        scalar("SELECT COUNT(*) FROM knowledge_dependencies WHERE knowledge_id='k-b'"),
        1
    );
}

#[test]
fn rollback_of_cascade_leaves_no_temp_tables_and_preserves_data() {
    let fx = Fixture::new("rollback");
    let a = fx.register("p-a", &fx.dir("a"));
    fx.add_history(&a, RunStatus::Completed, "a1");

    {
        let mut conn = fx.store.conn.lock().unwrap();
        let tx = conn.transaction().unwrap();
        tx.execute_batch("PRAGMA defer_foreign_keys = ON").unwrap();
        let n = crate::project_delete::cascade_project_in_tx(&tx, &a.id.to_string()).unwrap();
        assert_eq!(n, 1);
        drop(tx); // force rollback without committing
    }

    // Rolled-back TEMP DDL is discarded by SQLite; project and its rows are untouched.
    assert_eq!(fx.store.list_projects().unwrap().len(), 1);
    assert_eq!(fx.project_count(&a.id.to_string(), "runs"), 1);
    assert_eq!(fx.fk_violations(), 0);
    // A subsequent real delete on the SAME shared connection succeeds cleanly (no leftover temp_del_* collisions).
    assert_eq!(fx.store.delete_project(&a.id.to_string()).unwrap(), 1);
}
