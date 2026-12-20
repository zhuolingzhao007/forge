    use super::*;
    use serde_json::json;

    fn sample_cas(storage: &Storage, data: &[u8], kind: &str) -> ContentId {
        let id = ContentId::from_bytes(data);
        storage.ensure_cas_object(&id, kind, data.len() as u64, "uncompressed").unwrap();
        id
    }

    #[test]
    fn cas_objects_and_references_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let a = sample_cas(&storage, b"hello", "blob");
        let b = sample_cas(&storage, b"hello", "blob");
        assert_eq!(a, b);
        assert_eq!(storage.list_cas_objects(Some("blob"), 10).unwrap().len(), 1);
        assert!(storage.get_cas_object(&a).unwrap().is_some());
        storage.insert_cas_reference("snapshot", "s1", &a).unwrap();
        storage.insert_cas_reference("snapshot", "s1", &a).unwrap();
        assert_eq!(storage.list_cas_references_for_content(&a).unwrap().len(), 1);
        assert!(!storage.delete_unreferenced_cas_object(&a).unwrap());
        assert!(storage.release_cas_reference("snapshot", "s1", &a).unwrap());
        assert!(storage.delete_unreferenced_cas_object(&a).unwrap());
        assert!(storage.get_cas_object(&a).unwrap().is_none());
    }

    #[test]
    fn project_snapshot_manifest_and_observation_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let root = sample_cas(&storage, b"tree-root", "tree");
        let now = now_millis();
        let snapshot = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: ProjectId::from("p1"),
            root_tree: root,
            parent: None,
            source: SnapshotSource::GitBaseline,
            git: Some(GitBaseline { head: Some("abc".into()), dirty: true, dirty_paths: vec!["a.txt".into()], untracked_paths: vec![] }),
            metadata: json!({"file_count": 1}),
            created_at: now,
        };
        storage.insert_project_snapshot(&snapshot).unwrap();
        let loaded = storage.get_project_snapshot(snapshot.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.root_tree, root);
        assert_eq!(loaded.source, SnapshotSource::GitBaseline);
        assert_eq!(loaded.git.unwrap().dirty, true);
        assert_eq!(storage.latest_project_snapshot("p1").unwrap().unwrap().id, snapshot.id);

        let manifest = ExecutionManifest {
            run_id: RunId::from("r1"),
            agent: Some(AgentRevisionRef { agent_id: AgentId::from("builtin:general"), revision: 1, content_hash: "h".into() }),
            agents: vec![],
            model: Some(ModelIdentity { provider: "magpie".into(), id: "m".into() }),
            skills: vec![SkillRevisionRef { skill_id: "implement-feature".into(), version: "1.0.0".into() }],
            knowledge: vec![],
            tools: vec![ToolRevisionRef { name: "read_file".into(), version: "0.1.0".into() }],
            providers: vec![],
            project_snapshot: Some(snapshot.id.clone()),
            policy_fingerprint: "p".into(),
            context_manifest: None,
            pi_sdk_version: Some("0.73.1".into()),
            forge_version: "0.1.0".into(),
            environment: json!({"workspace": "/tmp"}),
            unavailable: vec!["knowledge revisions unavailable".into()],
            created_at: now,
            fingerprint: "f".into(),
        };
        let manifest = manifest.seal();
        storage.upsert_execution_manifest(&manifest).unwrap();
        let loaded_manifest = storage.get_execution_manifest("r1").unwrap().unwrap();
        assert_eq!(loaded_manifest, manifest);
        assert_eq!(storage.list_execution_manifests(5).unwrap().len(), 1);

        let observation = Observation {
            id: ObservationId::new(),
            kind: ObservationKind::RepeatedFileRead,
            run_id: RunId::from("r1"),
            task_id: None,
            attempt_id: None,
            agent_instance_id: None,
            agent_genome: None,
            subject: json!({"path": "a.json"}),
            fingerprint: ContentId::from_bytes(b"fp1"),
            context: json!({}),
            metrics: json!({"count": 3}),
            evidence: vec!["a.json".into()],
            severity: ObservationSeverity::Medium,
            created_at: now,
        };
        assert!(storage.insert_observation(&observation).unwrap());
        let duplicate = Observation { id: ObservationId::new(), ..observation.clone() };
        assert!(!storage.insert_observation(&duplicate).unwrap());
        let list = storage.list_observations(Some("r1"), Some(ObservationKind::RepeatedFileRead), 10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].metrics["count"], 3);
        assert_eq!(storage.list_observations(None, None, 10).unwrap().len(), 1);
    }
