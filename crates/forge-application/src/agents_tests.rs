use super::*;
use forge_store::Storage;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-agents-{tag}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const MANIFEST: &str = r#"
[agent]
id = "nsh-engineer"
name = "NSH Engineer"
version = "1.0.0"
description = "NSH specialist"

[instructions]
source = "instructions.md"

[model]
strategy = "adaptive"
preferred_tier = "strong"
allow_fallback = true

[capabilities]
provides = ["ui.layout", "ui.reactive", "native.bridge", "platform.ios"]

[skills]
required = ["implement-feature"]
optional = ["diagnose-nsh-canvas"]

[knowledge]
sources = ["framework:nsh", "project:architecture"]

[tools]
required = ["source.context", "source.read", "source.edit", "verification.request", "result.submit"]
optional = ["codegraph.context"]

[context]
max_initial_tokens = 12000

[collaboration]
can_delegate = true

[evolution]
collect_observations = true
"#;

#[test]
fn creates_and_updates_versioned_agent_from_manifest() {
    let dir = temp_dir("crud");
    std::fs::write(dir.join("instructions.md"), "Follow the NSH design guides.").unwrap();
    let manifest = dir.join("agent.toml");
    std::fs::write(&manifest, MANIFEST).unwrap();
    let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
    let registry = AgentRegistry::new(storage.clone());

    let (def, rev, warnings) = registry.create_from_manifest(&manifest, "user").unwrap();
    assert_eq!(def.id.as_str(), "nsh-engineer");
    assert_eq!(rev.revision, 1);
    assert!(rev.instructions.contains("Follow the NSH design guides."));
    assert_eq!(rev.capabilities.len(), 4);
    assert_eq!(rev.context_policy.max_initial_tokens, 12000);
    assert!(!rev.content_hash.is_empty());
    assert!(warnings.is_empty());
    assert_eq!(
        registry.active_revision("nsh-engineer").unwrap().revision,
        1
    );

    let resolution = resolve_agent_tools(
        &rev,
        &[
            "read_file",
            "search_code",
            "list_files",
            "edit_file",
            "run_command",
            "submit_result",
        ],
    );
    assert!(resolution.tools.contains(&"read_file".to_string()));
    assert!(resolution.tools.contains(&"search_code".to_string()));
    assert!(resolution.tools.contains(&"list_files".to_string()));
    assert!(resolution.tools.contains(&"run_command".to_string()));
    assert!(resolution.tools.contains(&"submit_result".to_string()));
    // source.edit maps to both edit_file and write_file so agents can create new files.
    let with_write = resolve_agent_tools(&rev, &["edit_file", "write_file"]);
    assert!(with_write.tools.contains(&"edit_file".to_string()));
    assert!(with_write.tools.contains(&"write_file".to_string()));
    // codegraph.context is optional and unavailable in this build; ignored with warning
    assert!(resolution
        .warnings
        .iter()
        .any(|w| w.contains("codegraph.context")));
    let with_memory = resolve_agent_tools(
        &rev,
        &[
            "read_file",
            "search_code",
            "list_files",
            "edit_file",
            "run_command",
            "submit_result",
            "memory_search",
            "memory_get",
        ],
    );
    assert!(
        with_memory.tools.contains(&"memory_search".to_string())
            && with_memory.tools.contains(&"memory_get".to_string())
    );

    let available = [
        "read_file",
        "search_code",
        "list_files",
        "edit_file",
        "write_file",
        "run_command",
        "submit_result",
        "mcp_list_tools",
        "mcp_call",
        "mcp_list_resources",
        "mcp_read_resource",
    ];
    let writer_rev = AgentRevision {
        tools: forge_domain::agents::ToolRequirement {
            required: vec!["source.edit".into(), "source.read".into()],
            optional: vec![],
        },
        ..rev.clone()
    };
    let writer_tools = resolve_agent_tools(&writer_rev, &available).tools;
    for name in [
        "mcp_list_tools",
        "mcp_call",
        "mcp_list_resources",
        "mcp_read_resource",
    ] {
        assert!(
            writer_tools.iter().any(|t| t == name),
            "writer should keep {name}"
        );
    }
    let reader_rev = AgentRevision {
        tools: forge_domain::agents::ToolRequirement {
            required: vec!["source.read".into()],
            optional: vec![],
        },
        ..rev.clone()
    };
    let reader_tools = resolve_agent_tools(&reader_rev, &available).tools;
    assert!(reader_tools.iter().any(|t| t == "mcp_list_tools"));
    assert!(reader_tools.iter().any(|t| t == "mcp_read_resource"));
    assert!(
        !reader_tools.iter().any(|t| t == "mcp_call"),
        "readonly agent must not get mcp_call"
    );

    // second manifest becomes revision 2 and leaves revision 1 intact
    let updated = MANIFEST.replace("NSH specialist", "NSH specialist v2");
    let (rev2, _) = registry
        .update_from_toml("nsh-engineer", &updated, &dir)
        .unwrap();
    assert_eq!(rev2.revision, 2);
    assert_eq!(rev2.parent_revision, Some(1));
    assert_eq!(
        registry
            .active_revision("nsh-engineer")
            .unwrap()
            .identity
            .description,
        "NSH specialist v2"
    );
    assert_eq!(
        registry
            .revision("nsh-engineer", 1)
            .unwrap()
            .identity
            .description,
        "NSH specialist"
    );
    assert_eq!(
        registry.revision_summaries("nsh-engineer").unwrap().len(),
        2
    );

    let activated = registry.activate_revision("nsh-engineer", 1).unwrap();
    assert_eq!(activated.active_revision, 1);
    assert!(registry.activate_revision("nsh-engineer", 99).is_err());

    let copy = registry
        .duplicate("nsh-engineer", "nsh-engineer-copy", None)
        .unwrap();
    assert_eq!(copy.name, "NSH Engineer Copy");
    assert_eq!(
        registry
            .active_revision("nsh-engineer-copy")
            .unwrap()
            .revision,
        1
    );

    registry.archive("nsh-engineer-copy").unwrap();
    assert!(registry
        .list(false)
        .unwrap()
        .iter()
        .all(|a| a.id.as_str() != "nsh-engineer-copy"));
    assert_eq!(
        registry
            .list(true)
            .unwrap()
            .iter()
            .filter(|a| a.id.as_str() == "nsh-engineer-copy")
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rejects_escape_instruction_paths_and_duplicate_ids() {
    let dir = temp_dir("safety");
    let outside = dir
        .parent()
        .unwrap()
        .join(format!("outside-{}.md", uuid::Uuid::new_v4()));
    std::fs::write(&outside, "secret").unwrap();
    let escaping = MANIFEST.replace("source = \"instructions.md\"", "source = \"../outside.md\"");
    let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
    let registry = AgentRegistry::new(storage);
    let err = registry
        .create_from_toml(&escaping, &dir, None, "user")
        .unwrap_err();
    assert!(
        err.to_string().contains("instructions source")
            || err.to_string().contains("manifest directory")
    );
    let _ = std::fs::remove_file(&outside);

    std::fs::write(dir.join("instructions.md"), "ok").unwrap();
    registry
        .create_from_toml(MANIFEST, &dir, None, "user")
        .unwrap();
    let duplicate = registry
        .create_from_toml(MANIFEST, &dir, None, "user")
        .unwrap_err();
    assert!(duplicate.to_string().contains("already exists"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn seeds_builtin_agents_idempotently_and_resolves_short_alias() {
    let dir = temp_dir("builtins");
    let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
    let registry = AgentRegistry::new(storage);
    assert_eq!(registry.ensure_builtins().unwrap(), 6);
    assert_eq!(registry.ensure_builtins().unwrap(), 0);
    let rust = registry.get("rust-engineer").unwrap();
    assert_eq!(rust.id.as_str(), "builtin:rust-engineer");
    assert_eq!(registry.list(false).unwrap().len(), 6);
    let rev = registry.active_revision("nsh-engineer").unwrap();
    assert!(rev.capabilities.iter().any(|c| c.capability == "ui.layout"));
    let _ = std::fs::remove_dir_all(dir);
}
