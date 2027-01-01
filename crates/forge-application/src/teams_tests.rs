use super::*;
use forge_store::Storage;

const TEAM_MANIFEST: &str = r#"
[team]
id = "game-development"
name = "Game Development Team"
version = "1.0.0"
description = "Cross-platform game development team."

[coordination]
mode = "adaptive"

[membership]
dynamic = true
allow_temporary_agents = true
max_members = 8
max_active_agents = 4

[[members]]
agent = "rust-engineer"
responsibility = "Core game implementation"
required = true

[[members]]
agent = "nsh-engineer"
responsibility = "Cross-platform UI"
required = true

[execution]
planning = "adaptive"
workspace = "auto"
integration = "incremental"

[communication]
broadcast = "restricted"
prefer_artifacts = true
prefer_contracts = true

[evolution]
enabled = true
"#;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-teams-{tag}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup(tag: &str) -> (std::path::PathBuf, Arc<Storage>, TeamService) {
    let dir = temp_dir(tag);
    let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
    AgentRegistry::new(storage.clone())
        .ensure_builtins()
        .unwrap();
    let service = TeamService::new(storage.clone());
    (dir, storage, service)
}

#[test]
fn creates_team_template_and_instantiates_lightweight_members() {
    let (dir, storage, service) = setup("template");
    let (def, rev) = service.create_from_toml(TEAM_MANIFEST, None, None).unwrap();
    assert_eq!(def.id.as_str(), "game-development");
    assert_eq!(rev.members.len(), 2);
    assert_eq!(rev.coordination, CoordinationMode::Adaptive);
    assert!(rev.evolution_policy.collect_observations);
    assert!(!rev.content_hash.is_empty());
    assert_eq!(service.get("game-development").unwrap().active_revision, 1);

    let instance = service.instantiate("game-development", None, None).unwrap();
    assert_eq!(
        instance.team_id.as_ref().unwrap().as_str(),
        "game-development"
    );
    assert_eq!(instance.members.len(), 2);
    assert!(instance
        .members
        .iter()
        .all(|m| m.agent_id.as_str().starts_with("builtin:")));
    let agent_instances = service.agent_instances(instance.id.as_str()).unwrap();
    assert_eq!(agent_instances.len(), 2);
    assert!(agent_instances
        .iter()
        .all(|a| a.status == AgentInstanceStatus::Created && a.session_id.is_none()));
    assert_eq!(storage.list_agent_sessions(100).unwrap().len(), 0);

    let resolved = service.member_revisions(instance.id.as_str()).unwrap();
    assert_eq!(resolved.len(), 2);
    assert!(resolved
        .iter()
        .any(|(_, rev)| rev.identity.name == "Rust Engineer"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn temporary_team_dynamic_members_replace_and_save_template() {
    let (dir, _storage, service) = setup("dynamic");
    let instance = service
        .create_temporary(
            &["rust-engineer".into(), "nsh-engineer".into()],
            Some("Sprint Team"),
            None,
            None,
        )
        .unwrap();
    assert_eq!(instance.members.len(), 2);

    let added = service
        .add_member(
            instance.id.as_str(),
            "ui-designer",
            MembershipOrigin::UserSelected,
            Some("UX review"),
            false,
        )
        .unwrap();
    assert_eq!(added.agent_id.as_str(), "builtin:ui-designer");
    assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 3);

    // adding an agent already present is rejected
    assert!(service
        .add_member(
            instance.id.as_str(),
            "ui-designer",
            MembershipOrigin::UserSelected,
            None,
            false
        )
        .is_err());

    let replacement = service
        .replace_member(
            instance.id.as_str(),
            "builtin:ui-designer",
            "reviewer",
            Some("Independent review"),
        )
        .unwrap();
    assert_eq!(replacement.agent_id.as_str(), "builtin:reviewer");
    let active = service.members(instance.id.as_str()).unwrap();
    assert_eq!(active.len(), 3);
    assert!(active
        .iter()
        .all(|m| m.agent_id.as_str() != "builtin:ui-designer"));
    let handoff = _storage
        .latest_team_handoff(instance.id.as_str())
        .unwrap()
        .expect("replacement should persist a structured handoff");
    assert!(handoff.handoff.objective.contains("builtin:ui-designer"));

    // removed instance is marked disposed in agent_instances
    let old_instance = service
        .agent_instances(instance.id.as_str())
        .unwrap()
        .into_iter()
        .find(|a| a.agent_id.as_str() == "builtin:ui-designer")
        .unwrap();
    assert_eq!(old_instance.status, AgentInstanceStatus::Disposed);

    let removed = service
        .remove_member_with_status(
            instance.id.as_str(),
            "builtin:reviewer",
            AgentInstanceStatus::Draining,
        )
        .unwrap();
    assert_eq!(removed.agent_id.as_str(), "builtin:reviewer");
    assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 2);

    let saved = service
        .save_as_template(
            instance.id.as_str(),
            Some("sprint-template"),
            Some("Sprint Template"),
        )
        .unwrap();
    assert_eq!(saved.id.as_str(), "sprint-template");
    let saved_rev = service.active_revision("sprint-template").unwrap();
    assert_eq!(saved_rev.members.len(), 2);
    assert_eq!(saved_rev.identity.name, "Sprint Template");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn instantiate_rejects_duplicate_agents_after_alias_resolution() {
    let (dir, _storage, service) = setup("alias-dup");
    let members = vec![
        TeamMemberDefinition {
            slot_id: None, parent_slot: None, max_swarm: None, overrides: None,
            agent_id: AgentId::from("rust-engineer"),
            revision: None,
            responsibility: None,
            required: true,
        },
        TeamMemberDefinition {
            slot_id: None, parent_slot: None, max_swarm: None, overrides: None,
            agent_id: AgentId::from("builtin:rust-engineer"),
            revision: None,
            responsibility: None,
            required: true,
        },
    ];
    service
        .create_inline("alias-team", "Alias Team", None, members, None)
        .unwrap();
    let err = service
        .instantiate("alias-team", None, None)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("duplicate resolved team member agent"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn membership_and_active_slot_limits_are_enforced() {
    let (dir, storage, service) = setup("limits");
    let manifest = TEAM_MANIFEST.replace("max_members = 8", "max_members = 2");
    service
        .create_from_toml(&manifest, Some("limit-team"), None)
        .unwrap();
    let instance = service.instantiate("limit-team", None, None).unwrap();
    assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 2);
    let before_instances = service.agent_instances(instance.id.as_str()).unwrap().len();

    // Adding a third member fails inside the transaction and leaves no rows.
    assert!(service
        .add_member(
            instance.id.as_str(),
            "ui-designer",
            MembershipOrigin::UserSelected,
            None,
            false,
        )
        .is_err());
    assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 2);
    assert_eq!(
        service.agent_instances(instance.id.as_str()).unwrap().len(),
        before_instances
    );

    // Replacing keeps the member count at the limit.
    let replaced = service
        .replace_member(
            instance.id.as_str(),
            "builtin:rust-engineer",
            "ui-designer",
            None,
        )
        .unwrap();
    assert_eq!(replaced.agent_id.as_str(), "builtin:ui-designer");
    assert_eq!(service.members(instance.id.as_str()).unwrap().len(), 2);

    // Active slots: at most one instance may hold an execution slot.
    let active_ids: Vec<String> = service
        .members(instance.id.as_str())
        .unwrap()
        .into_iter()
        .map(|m| m.instance_id.to_string())
        .collect();
    let first = active_ids[0].as_str();
    let second = active_ids[1].as_str();
    assert!(storage
        .claim_team_slot(instance.id.as_str(), first, 1, Some("T1"), 10)
        .unwrap());
    assert!(!storage
        .claim_team_slot(instance.id.as_str(), second, 1, Some("T2"), 10)
        .unwrap());
    storage
        .update_agent_instance_status(first, AgentInstanceStatus::Idle, None, 11)
        .unwrap();
    assert!(storage
        .claim_team_slot(instance.id.as_str(), second, 1, Some("T2"), 12)
        .unwrap());

    // Templates above max_members are rejected before any instance is written.
    let too_big = TEAM_MANIFEST.replace("max_members = 8", "max_members = 1");
    service
        .create_from_toml(&too_big, Some("too-big"), None)
        .unwrap();
    assert!(service.instantiate("too-big", None, None).is_err());
    assert!(service.list_instances(100).unwrap().iter().all(|i| i
        .team_id
        .as_ref()
        .map(|t| t.as_str())
        != Some("too-big")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn update_team_creates_revision_and_archive_hides_from_default_list() {
    let (dir, _storage, service) = setup("rev");
    service.create_from_toml(TEAM_MANIFEST, None, None).unwrap();
    let updated = TEAM_MANIFEST.replace(
        "Cross-platform game development team.",
        "Updated description",
    );
    let rev2 = service
        .update_from_toml("game-development", &updated)
        .unwrap();
    assert_eq!(rev2.revision, 2);
    assert_eq!(
        service
            .revision("game-development", 1)
            .unwrap()
            .identity
            .description,
        "Cross-platform game development team."
    );
    assert_eq!(
        service
            .active_revision("game-development")
            .unwrap()
            .identity
            .description,
        "Updated description"
    );
    let dup = service
        .duplicate("game-development", "game-development-2", None)
        .unwrap();
    assert_eq!(dup.name, "Game Development Team Copy");
    service.archive("game-development-2").unwrap();
    assert!(service
        .list(false)
        .unwrap()
        .iter()
        .all(|t| t.id.as_str() != "game-development-2"));
    assert_eq!(service.list(true).unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}
