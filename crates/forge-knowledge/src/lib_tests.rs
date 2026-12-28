    use super::*;
    use forge_store::ToolCallRecord;

    #[tokio::test]
    async fn retro_creates_and_dedups_experiences() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let project = Project {
            id: ProjectId::new(),
            name: "p".into(),
            root: "/tmp/p".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.upsert_project(&project).unwrap();
        let run = Run {
            id: RunId::new(),
            project_id: project.id.clone(),
            request: "edit".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.insert_run(&run).unwrap();
        storage
            .insert_tool_call(&ToolCallRecord {
                id: "t1".into(),
                session_id: "s".into(),
                run_id: Some(run.id.to_string()),
                invocation_id: Some("i".into()),
                tool_call_id: Some("c".into()),
                name: "edit_file".into(),
                arguments_json: "{}".into(),
                result_json: "{\"error\":{\"code\":\"EDIT_CONFLICT\"},\"success\":false}".into(),
                success: false,
                duration_ms: 1,
                created_at: now_millis(),
            })
            .unwrap();
        let knowledge = KnowledgeService::new(storage.clone());
        let report = knowledge.retro(run.id.as_str()).unwrap();
        assert_eq!(report.edit_conflicts, 1);
        assert!(!report.candidates.is_empty());
        let first = knowledge.list_experiences(None, 10).unwrap();
        assert_eq!(first.len(), 2);
        // second retro dedups by title and bumps occurrences
        let calls_before = first[0].occurrences;
        knowledge.retro(run.id.as_str()).unwrap();
        let after = knowledge.list_experiences(None, 10).unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].occurrences, calls_before + 1);
        assert_eq!(after[0].status, ExperienceStatus::Candidate);
    }

    #[tokio::test]
    async fn evolution_loop_promotes_repeated_candidates_and_tracks_outcome_feedback() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let project = Project {
            id: ProjectId::new(),
            name: "p".into(),
            root: "/tmp/p".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.upsert_project(&project).unwrap();
        let insert_run = |status: RunStatus| {
            let run = Run {
                id: RunId::new(),
                project_id: project.id.clone(),
                request: "evolve".into(),
                strategy: ExecutionStrategy::Focused,
                status,
                risk: RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: now_millis(),
                updated_at: now_millis(),
            };
            storage.insert_run(&run).unwrap();
            run.id.to_string()
        };
        let completed = insert_run(RunStatus::Completed);
        let knowledge = KnowledgeService::new(storage.clone());

        for _ in 0..5 {
            knowledge
                .add_experience_candidate("Read before edit", "Always re-read before editing.", json!({}), json!({}))
                .unwrap();
        }
        knowledge.complete_evolution(&completed).unwrap();
        let after_first = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_first.iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(exp.status, ExperienceStatus::Validated, "3+ occurrences auto-validate a candidate");
        knowledge.complete_evolution(&completed).unwrap();
        let after_second = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_second.iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(exp.status, ExperienceStatus::Active, "5+ occurrences auto-activate a validated experience");

        let (fragment, ids) = knowledge.context_fragment_with_ids(Some(project.id.as_str()), 5).unwrap();
        assert!(fragment.contains("Always re-read before editing."));
        assert_eq!(ids.len(), 1, "active experience id is reported for application tracking");
        let confidence_active = knowledge
            .list_experiences(None, 10)
            .unwrap()
            .into_iter()
            .find(|e| e.id == ids[0])
            .unwrap()
            .confidence;

        knowledge.record_applied_experiences(&completed, Some(project.id.as_str()), &ids).unwrap();
        let report = knowledge.complete_evolution(&completed).unwrap();
        assert_eq!(report.applied, vec!["Read before edit".to_string()]);
        let after_success = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_success.iter().find(|e| e.title == "Read before edit").unwrap();
        assert!(exp.confidence > confidence_active, "successful application raises confidence");
        assert_eq!(exp.occurrences, 5, "repeated complete_evolution for one run is idempotent");
        assert!(exp.last_applied_at.is_some());
        let confidence_after_success = exp.confidence;
        knowledge.complete_evolution(&completed).unwrap();
        let after_repeat = knowledge.list_experiences(None, 10).unwrap();
        let exp = after_repeat.iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(exp.confidence, confidence_after_success, "outcome feedback is applied once per run");

        let mut deprecated_seen = false;
        for _ in 0..5 {
            let failed = insert_run(RunStatus::Failed);
            knowledge.record_applied_experiences(&failed, Some(project.id.as_str()), &ids).unwrap();
            let report = knowledge.complete_evolution(&failed).unwrap();
            if !report.deprecated.is_empty() {
                deprecated_seen = true;
                break;
            }
        }
        assert!(deprecated_seen);
        let final_exp = knowledge.list_experiences(None, 10).unwrap().into_iter().find(|e| e.title == "Read before edit").unwrap();
        assert_eq!(final_exp.status, ExperienceStatus::Deprecated, "repeated failed applications deprecate an experience");
        let (fragment_empty, ids_empty) = knowledge.context_fragment_with_ids(Some(project.id.as_str()), 5).unwrap();
        assert!(!ids_empty.contains(&final_exp.id));
        assert!(!fragment_empty.contains("Always re-read before editing."));
    }

    #[test]
    fn knowledge_roundtrip_and_context() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage);
        service
            .add_knowledge(Some("p1"), "fact", "API entry", "All requests go through src/api", None)
            .unwrap();
        let (exp, created) = service
            .add_experience_candidate("Read before edit", "Always read first.", json!({}), json!({}))
            .unwrap();
        assert!(created);
        service.set_experience_status(&exp.id, ExperienceStatus::Active).unwrap();
        let fragment = service.context_fragment(Some("p1"), 5).unwrap();
        assert!(fragment.contains("API entry"));
        assert!(fragment.contains("Always read first"));
    }

    #[test]
    fn project_scoped_experience_is_not_injected_into_other_projects() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage.clone());
        let (scoped, _) = service
            .add_experience_candidate("Project A rule", "Only for project A.", json!({"projectId": "project-a"}), json!({}))
            .unwrap();
        let (global, _) = service
            .add_experience_candidate("Global rule", "Applies everywhere.", json!({}), json!({}))
            .unwrap();
        service.set_experience_status(&scoped.id, ExperienceStatus::Active).unwrap();
        service.set_experience_status(&global.id, ExperienceStatus::Active).unwrap();

        let (fragment_a, ids_a) = service.context_fragment_with_ids(Some("project-a"), 5).unwrap();
        assert!(fragment_a.contains("Only for project A."));
        assert!(fragment_a.contains("Applies everywhere."));
        assert!(ids_a.contains(&scoped.id));

        let (fragment_b, ids_b) = service.context_fragment_with_ids(Some("project-b"), 5).unwrap();
        assert!(!fragment_b.contains("Only for project A."), "project-scoped experience leaked: {fragment_b}");
        assert!(fragment_b.contains("Applies everywhere."));
        assert!(!ids_b.contains(&scoped.id));

        // Auto-promotion records become visible to the Evolution Center.
        storage
            .upsert_project(&Project {
                id: ProjectId::from("project-a"),
                name: "project-a".into(),
                root: "/tmp/project-a".into(),
                created_at: now_millis(),
                updated_at: now_millis(),
            })
            .unwrap();
        storage
            .insert_run(&Run {
                id: RunId::new(),
                project_id: ProjectId::from("project-a"),
                request: "x".into(),
                strategy: ExecutionStrategy::Focused,
                status: RunStatus::Completed,
                risk: RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: now_millis(),
                updated_at: now_millis(),
            })
            .unwrap();
        for _ in 0..5 {
            service
                .add_experience_candidate("Auto active", "Auto activate me.", json!({"projectId": "project-a"}), json!({}))
                .unwrap();
        }
        let run_id = storage.list_runs(None, 1).unwrap()[0].id.to_string();
        let _ = service.complete_evolution(&run_id).unwrap();
        let _ = service.complete_evolution(&run_id).unwrap();
        let active = service
            .list_experiences(None, 20)
            .unwrap()
            .into_iter()
            .find(|e| e.title == "Auto active")
            .unwrap();
        assert_eq!(active.status, ExperienceStatus::Active);
        assert!(storage.get_active_revision("knowledge", &active.id, "global", "*").unwrap().is_some());
        let promotions = storage.list_promotions(20).unwrap();
        assert!(promotions.iter().any(|p| p.target_id == active.id && p.approved_by.as_deref() == Some("auto:retro")));
    }

    #[tokio::test]
    async fn readiness_writes_report_and_measurements() {
        let base = std::env::temp_dir().join(format!("forge-ready-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join(".agent")).unwrap();
        std::fs::write(base.join("README.md"), "# demo").unwrap();
        std::fs::write(base.join("Cargo.toml"), "[package]\nname=\"demo\"").unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage.clone());
        let report = service.readiness_audit(&base, None, false).unwrap();
        assert!(report.scores.contains_key("documentation"));
        assert!(Path::new(&report.report_path).exists());
        assert!(!storage.list_measurements(None, 20).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(base);
    }

    #[tokio::test]
    async fn observation_scoped_experience_feedback_uses_recurrence_not_whole_run_outcome() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let project = Project {
            id: ProjectId::from("p-attr"),
            name: "p".into(),
            root: "/tmp/p-attr".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.upsert_project(&project).unwrap();
        let insert_run = |status: RunStatus| {
            let run = Run {
                id: RunId::new(),
                project_id: project.id.clone(),
                request: "x".into(),
                strategy: ExecutionStrategy::Focused,
                status,
                risk: RiskLevel::Low,
                base_revision: None,
                plan_revision: 0,
                created_at: now_millis(),
                updated_at: now_millis(),
            };
            storage.insert_run(&run).unwrap();
            run.id.to_string()
        };
        let knowledge = KnowledgeService::new(storage.clone());
        let (exp, _) = knowledge
            .add_experience_candidate(
                "复用重复命令的结果",
                "相同命令直接复用输出。",
                json!({"observation_kind": "repeated_command"}),
                json!({}),
            )
            .unwrap();
        knowledge.set_experience_status(&exp.id, ExperienceStatus::Active).unwrap();
        let confidence_of = || {
            knowledge
                .list_experiences(None, 20)
                .unwrap()
                .into_iter()
                .find(|e| e.id == exp.id)
                .unwrap()
                .confidence
        };
        let base_confidence = confidence_of();

        // Completed run without the related waste → credit.
        let completed = insert_run(RunStatus::Completed);
        knowledge
            .record_applied_experiences(&completed, Some(project.id.as_str()), &[exp.id.clone()])
            .unwrap();
        knowledge.complete_evolution(&completed).unwrap();
        let after_credit = confidence_of();
        assert!(after_credit > base_confidence, "no recurrence on success earns credit");

        // Failed run unrelated to the experience → no penalty.
        let unrelated_failure = insert_run(RunStatus::Failed);
        knowledge
            .record_applied_experiences(&unrelated_failure, Some(project.id.as_str()), &[exp.id.clone()])
            .unwrap();
        knowledge.complete_evolution(&unrelated_failure).unwrap();
        assert_eq!(confidence_of(), after_credit, "unrelated failure must not penalize the experience");

        // Failed run where the related waste recurred → penalty.
        let related_failure = insert_run(RunStatus::Failed);
        knowledge
            .record_applied_experiences(&related_failure, Some(project.id.as_str()), &[exp.id.clone()])
            .unwrap();
        storage
            .insert_observation(&Observation {
                id: ObservationId::new(),
                kind: ObservationKind::RepeatedCommand,
                run_id: RunId::from(related_failure.as_str()),
                task_id: None,
                attempt_id: None,
                agent_instance_id: None,
                agent_genome: None,
                subject: json!({"message": "same command twice"}),
                fingerprint: ContentId::from_bytes(b"attr-cmd"),
                context: json!({}),
                metrics: json!({"count": 1}),
                evidence: vec![],
                severity: ObservationSeverity::Medium,
                created_at: now_millis(),
            })
            .unwrap();
        knowledge.complete_evolution(&related_failure).unwrap();
        assert!(confidence_of() < after_credit, "recurrence on failure costs confidence");
    }

    #[test]
    fn saving_project_knowledge_finds_titles_outside_the_recent_list() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage.clone());
        let original = service.add_knowledge(Some("p1"), "note", "Rules", "v1", Some("ui")).unwrap();
        storage.mark_knowledge_applied(&original.id, 42).unwrap();
        let mut newer = original.clone();
        newer.updated_at += 1;
        for i in 0..500 {
            newer.id = format!("newer-{i}");
            newer.title = format!("Rule {i}");
            storage.insert_knowledge(&newer).unwrap();
        }
        let updated = service.add_knowledge(Some("p1"), "note", "Rules", "v2", None).unwrap();
        assert_eq!(updated.id, original.id);
        assert_eq!(updated.applied_count, 1);
        assert_eq!(updated.last_applied_at, Some(42));
        assert_eq!(service.list_knowledge(Some("p1"), 600).unwrap().len(), 501);
    }

    #[test]
    fn knowledge_management_dedupe_toggle_and_applied_tracking() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let project = Project {
            id: ProjectId::from("p1"),
            name: "p1".into(),
            root: "/tmp/p1".into(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.upsert_project(&project).unwrap();
        let run = Run {
            id: RunId::from("run-1"),
            project_id: project.id.clone(),
            request: "x".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        storage.insert_run(&run).unwrap();
        let service = KnowledgeService::new(storage.clone());

        let created = service
            .add_knowledge(Some("p1"), "fact", "API base", "v1", Some("ui"))
            .unwrap();
        assert!(created.enabled);
        assert_eq!(created.applied_count, 0);
        // Re-adding the same title in the same scope updates in place.
        let updated = service
            .add_knowledge(Some("p1"), "convention", "API base", "v2", None)
            .unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.kind, "convention");
        assert_eq!(updated.content, "v2");
        assert_eq!(updated.source.as_deref(), Some("ui"));
        assert_eq!(service.list_knowledge(Some("p1"), 10).unwrap().len(), 1);

        // Another project does not see project-scoped items; global items are shared.
        let scoped_other = service
            .add_knowledge(Some("p2"), "fact", "P2 fact", "other", None)
            .unwrap();
        let p2_items = service.list_knowledge(Some("p2"), 10).unwrap();
        assert!(p2_items.iter().any(|k| k.id == scoped_other.id));
        assert!(!p2_items.iter().any(|k| k.id == created.id));
        let global = service.add_knowledge(None, "fact", "Global rule", "everywhere", None).unwrap();
        let p1_items = service.list_knowledge(Some("p1"), 10).unwrap();
        assert!(p1_items.iter().any(|k| k.id == global.id));
        assert!(p1_items.iter().any(|k| k.id == created.id));

        // Injection uses enabled project + global items and returns their ids.
        let (fragment, experience_ids, knowledge_ids) =
            service.context_fragment_with_refs(Some("p1"), 5).unwrap();
        assert!(fragment.contains("API base"));
        assert!(fragment.contains("Global rule"));
        assert!(experience_ids.is_empty());
        assert!(knowledge_ids.contains(&created.id));
        assert!(knowledge_ids.contains(&global.id));

        service
            .record_applied_memory("run-1", Some("p1"), &[], &knowledge_ids)
            .unwrap();
        let after = service.get_knowledge(&created.id).unwrap().unwrap();
        assert_eq!(after.applied_count, 1);
        assert!(after.last_applied_at.is_some());
        let applied_event = storage
            .list_events(Some("run-1"), 0, 50)
            .unwrap()
            .into_iter()
            .find(|e| e.event_type == "evolution.applied")
            .unwrap();
        assert!(applied_event.payload_json.contains("knowledgeIds"));

        // Disabled items stay listed but are skipped by injection.
        assert!(service.set_knowledge_enabled(&created.id, false).unwrap());
        let (fragment_disabled, _, ids_disabled) =
            service.context_fragment_with_refs(Some("p1"), 5).unwrap();
        assert!(!fragment_disabled.contains("API base"));
        assert!(!ids_disabled.contains(&created.id));
        assert!(service
            .list_knowledge(Some("p1"), 10)
            .unwrap()
            .iter()
            .any(|k| k.id == created.id && !k.enabled));

        // Update can move scope and content; delete removes the row.
        let moved = service
            .update_knowledge(&created.id, None, "pitfall", "Global base", "v3")
            .unwrap();
        assert_eq!(moved.project_id, None);
        assert_eq!(moved.kind, "pitfall");
        assert!(service.delete_knowledge(&created.id).unwrap());
        assert!(service.get_knowledge(&created.id).unwrap().is_none());
    }

    #[test]
    fn memory_brief_ranks_filters_policies_facets_and_playbook_and_search() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let service = KnowledgeService::new(storage.clone());
        let now = now_millis();
        storage
            .upsert_project(&Project {
                id: ProjectId::from("p1"),
                name: "p1".into(),
                root: "/tmp/p1".into(),
                created_at: now,
                updated_at: now,
            })
            .unwrap();

        let k_db = service.add_knowledge(Some("p1"), "fact", "数据库迁移规范", "迁移只能新增，不改旧文件。", Some("ui")).unwrap();
        let k_ui = service.add_knowledge(Some("p1"), "convention", "界面间距规范", "卡片间距统一为 8px。", Some("ui")).unwrap();
        let k_global = service.add_knowledge(None, "fact", "全局测试约定", "所有项目都要跑测试。", None).unwrap();

        let (auto_active, _) = service
            .add_experience_candidate("自动启用经验", "相同命令直接复用上一次输出。", json!({"projectId": "p1"}), json!({}))
            .unwrap();
        service.set_experience_status(&auto_active.id, ExperienceStatus::Active).unwrap();
        let (pinned_candidate, _) = service
            .add_experience_candidate("固定注入经验", "编辑前重新读取文件。", json!({"projectId": "p1"}), json!({}))
            .unwrap();
        service.set_experience_policy(&pinned_candidate.id, "pinned").unwrap();
        let (muted_active, _) = service
            .add_experience_candidate("已停用经验", "这条经验被停用了。", json!({"projectId": "p1"}), json!({}))
            .unwrap();
        service.set_experience_status(&muted_active.id, ExperienceStatus::Active).unwrap();
        service.set_experience_policy(&muted_active.id, "muted").unwrap();
        let (facet_skill, _) = service
            .add_experience_candidate("技能专属经验", "NSH 技能里专用规则。", json!({"projectId": "p1"}), json!({}))
            .unwrap();
        service.set_experience_status(&facet_skill.id, ExperienceStatus::Active).unwrap();
        service.set_experience_facets(&facet_skill.id, &json!({"when": {"skills": ["nsh-engineer"]}})).unwrap();
        let (facet_keyword, _) = service
            .add_experience_candidate("关键词专属经验", "遇到 bill 任务时的规则。", json!({"projectId": "p1"}), json!({}))
            .unwrap();
        service.set_experience_status(&facet_keyword.id, ExperienceStatus::Active).unwrap();
        service.set_experience_facets(&facet_keyword.id, &json!({"when": {"keywords": ["bill"]}})).unwrap();

        let opts = MemoryBriefOptions {
            query: "数据库迁移",
            agent: None,
            skills: &["nsh-engineer".to_string()],
        };
        let (fragment, exp_ids, knowledge_ids) = service.context_fragment_with_refs_for(Some("p1"), 4, &opts).unwrap();
        assert!(fragment.contains("[memory #"), "{fragment}");
        assert!(fragment.contains("数据库迁移规范"));
        assert!(knowledge_ids.contains(&k_db.id));
        assert!(!fragment.contains("界面间距规范"), "non-matching knowledge should be ranked out");
        assert!(exp_ids.contains(&facet_skill.id), "skill facet matched");
        assert!(!exp_ids.contains(&facet_keyword.id), "keyword facet not matched");
        assert!(!exp_ids.contains(&muted_active.id), "muted experience never injected");
        assert!(exp_ids.contains(&pinned_candidate.id), "pinned candidate injected");
        assert!(fragment.contains("pinned, confidence"), "pinned marker present: {fragment}");

        let opts_kw = MemoryBriefOptions { query: "please fix bill page", agent: None, skills: &[] };
        let (_, exp_ids_kw, _) = service.context_fragment_with_refs_for(Some("p1"), 4, &opts_kw).unwrap();
        assert!(exp_ids_kw.contains(&facet_keyword.id));
        assert!(!exp_ids_kw.contains(&facet_skill.id), "skill facet not matched without the skill");
        let (_kw_fragment, _, kw_knowledge_ids) = service.context_fragment_with_refs_for(Some("p1"), 4, &opts_kw).unwrap();
        assert!(kw_knowledge_ids.contains(&k_ui.id) || kw_knowledge_ids.contains(&k_global.id));

        let (brief, _, _) = service.context_fragment_with_refs_for(Some("p1"), 1, &MemoryBriefOptions::default()).unwrap();
        assert!(brief.contains("more memory entries are not inlined") && brief.contains("memory_search"), "{brief}");

        let (dup, _) = service
            .add_experience_candidate("重复经验", "相同命令直接复用上一次输出", json!({"projectId": "p1"}), json!({}))
            .unwrap();
        service.set_experience_status(&dup.id, ExperienceStatus::Active).unwrap();
        let (_, exp_ids_dedupe, _) = service.context_fragment_with_refs_for(Some("p1"), 10, &MemoryBriefOptions::default()).unwrap();
        let auto_injected = exp_ids_dedupe.iter().filter(|id| *id == &auto_active.id).count();
        let dup_injected = exp_ids_dedupe.iter().filter(|id| *id == &dup.id).count();
        assert_eq!(auto_injected + dup_injected, 1, "normalized duplicate rules collapse to one");

        let all_experiences = service.list_experiences(None, 50).unwrap();
        let current = |id: &str| all_experiences.iter().find(|exp| exp.id == id).unwrap().clone();
        let (content, source_ids) = compile_playbook(&[
            current(&auto_active.id),
            current(&pinned_candidate.id),
            current(&muted_active.id),
        ]);
        assert!(content.contains("相同命令直接复用上一次输出"));
        assert!(content.contains("编辑前重新读取文件"));
        assert!(!content.contains("这条经验被停用了"));
        assert_eq!(source_ids.len(), 2);
        assert!(source_ids.contains(&pinned_candidate.id));

        storage
            .insert_playbook_revision(&PlaybookRevision {
                id: "pb-1".into(),
                project_id: "p1".into(),
                revision: 1,
                content: "## 读取与上下文\n- 同一文件不要重复整读。".into(),
                source_ids_json: json!([auto_active.id, pinned_candidate.id]).to_string(),
                created_at: now,
            })
            .unwrap();
        storage
            .set_active_revision(&ActiveRevisionPointer {
                target_kind: "playbook".into(),
                target_id: "p1".into(),
                scope_kind: "global".into(),
                scope_id: "*".into(),
                active_revision: 1,
                previous_revision: None,
                generation: 1,
                updated_at: now,
            })
            .unwrap();
        assert_eq!(service.active_playbook("p1").unwrap().unwrap().revision, 1);
        let (with_playbook, pb_exp_ids, _) = service.context_fragment_with_refs(Some("p1"), 4).unwrap();
        assert!(with_playbook.contains("Project memory playbook") && with_playbook.contains("同一文件不要重复整读"));
        assert!(!pb_exp_ids.contains(&auto_active.id) && !pb_exp_ids.contains(&pinned_candidate.id), "playbook sources are not repeated as raw experiences");
        assert!(!with_playbook.contains("编辑前重新读取文件"), "covered experience rule should come from the playbook only: {with_playbook}");
        let (_, pb_opts_ids, _) = service.context_fragment_with_refs_for(Some("p1"), 4, &opts).unwrap();
        assert!(!pb_opts_ids.contains(&auto_active.id) && !pb_opts_ids.contains(&pinned_candidate.id));
        assert!(pb_opts_ids.contains(&facet_skill.id), "experiences outside playbook source_ids still inline");

        let hits = service.search_memory(Some("p1"), "数据库", None, 5).unwrap();
        assert!(hits.iter().any(|hit| hit.id == k_db.id && hit.kind == "knowledge"));
        assert!(service.search_memory(Some("p1"), "相同命令", Some("experience"), 5).unwrap().iter().all(|hit| hit.kind == "experience"));
        assert!(service.search_memory(Some("p1"), "相同命令", None, 10).unwrap().iter().all(|hit| hit.id != muted_active.id));
        let got = service.get_memory(Some("p1"), &auto_active.id[..8]).unwrap().unwrap();
        assert_eq!(got.id, auto_active.id);
        assert!(service.get_memory(Some("p1"), "abc").is_err());
        assert!(service.get_memory(Some("p1"), "deadbeef").unwrap().is_none());

        let run = Run {
            id: RunId::from("run-mem"),
            project_id: ProjectId::from("p1"),
            request: "x".into(),
            strategy: ExecutionStrategy::Focused,
            status: RunStatus::Completed,
            risk: RiskLevel::Low,
            base_revision: None,
            plan_revision: 0,
            created_at: now,
            updated_at: now,
        };
        storage.insert_run(&run).unwrap();
        service.record_citations("run-mem", Some("p1"), &[k_db.id.clone()], &[auto_active.id.clone()]).unwrap();
        let cited = storage.list_events(Some("run-mem"), 0, 20).unwrap();
        assert!(cited.iter().any(|event| event.event_type == "memory.cited" && event.payload_json.contains(&k_db.id)));
    }
