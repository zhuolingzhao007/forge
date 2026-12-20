use forge_application::{default_data_dir, Forge};
use forge_domain::*;
use serde_json::json;
use std::path::PathBuf;

const TEAM_USAGE: &str = "team builder commands (execution still uses: forge team --plan plan.json):
  forge team list [--all] [--data-dir DIR] [--json]
  forge team create --id ID --name NAME [--members a,b] [--coordination adaptive] OR --manifest FILE
  forge team inspect <id> [--revision N] [--data-dir DIR] [--json]
  forge team update <id> --manifest FILE [--data-dir DIR]
  forge team duplicate <id> <new-id> [--name NAME]
  forge team activate <id> <revision> | archive <id> | revisions <id>
  forge team instantiate <team-id> [--project DIR] [--conversation ID] [--data-dir DIR] [--json]
  forge team temporary --agents a,b [--name NAME] [--project DIR] [--conversation ID]
  forge team instances [--limit N] [--data-dir DIR] [--json]
  forge team add-member <instance-id> <agent> [--responsibility TEXT] [--origin user_selected|auto_selected|temporary_specialist|delegated]
  forge team remove-member <instance-id> <agent-or-instance-id> [--mode drain|transfer|cancel] [--replacement AGENT]
  forge team replace-member <instance-id> <old-agent> <new-agent> [--responsibility TEXT]
  forge team save-template <instance-id> [--id ID] [--name NAME]
  forge team post <instance-id> <key> <value...> [--kind fact|decision|contract|...] [--author ID] [--json]
  forge team board <instance-id> [--prefix PREFIX] [--limit N] [--json]
  forge team ask <instance-id> <from> <to> <question...> [--question-id ID] [--contract KEY] [--subject S] [--depth N] [--json]
  forge team answer <from> <to> <question-id> <answer...> [--evidence E]... [--json]
  forge team inbox <recipient> [--all] [--limit N] [--json]
  forge team consume <recipient> <message-id> [--json]
  forge team handoff <instance-id> <agent-or-instance-id> [--objective TEXT] [--remaining TEXT]... [--json]
  forge team recommend --require CAP[:LEVEL]... [--pinned a,b] [--excluded c] [--max-agents N] [--mode minimal|balanced|fastest] [--json]
  (use --data-dir DIR on any command)";

pub fn is_builder_invocation(rest: &[String]) -> bool {
    let Some(first) = rest.first().map(|s| s.as_str()) else {
        return false;
    };
    matches!(
        first,
        "list"
            | "create"
            | "inspect"
            | "show"
            | "update"
            | "duplicate"
            | "activate"
            | "archive"
            | "revisions"
            | "instantiate"
            | "temporary"
            | "instances"
            | "add-member"
            | "remove-member"
            | "replace-member"
            | "save-template"
            | "recommend"
            | "post"
            | "board"
            | "ask"
            | "answer"
            | "inbox"
            | "consume"
            | "handoff"
            | "help"
    )
}

fn parse_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn print_team(def: &TeamDefinition, rev: &TeamRevision) {
    println!("team: {}", def.id);
    println!("name: {}", rev.identity.name);
    println!("version: {}", rev.identity.version);
    println!("status: {}", def.status.as_str());
    println!("active_revision: {} (inspected {})", def.active_revision, rev.revision);
    if !rev.identity.description.is_empty() {
        println!("description: {}", rev.identity.description);
    }
    println!("coordination: {}", rev.coordination.as_str());
    println!(
        "membership: dynamic={} allow_temporary={} max_members={} max_active={}",
        rev.membership_policy.dynamic,
        rev.membership_policy.allow_temporary_agents,
        rev.membership_policy.max_members,
        rev.membership_policy.max_active_agents
    );
    println!("content_hash: {}", rev.content_hash);
    if rev.members.is_empty() {
        println!("members: (none)");
    } else {
        for member in &rev.members {
            println!(
                "  member {} revision={} required={} responsibility={}",
                member.agent_id,
                member.revision.map(|r| r.to_string()).unwrap_or_else(|| "active".into()),
                member.required,
                member.responsibility.as_deref().unwrap_or("-")
            );
        }
    }
}

fn print_instance(instance: &TeamInstance, agent_instances: &[AgentInstance]) {
    println!("instance: {}", instance.id);
    println!(
        "team: {} revision={} status={} coordination={} revision={}",
        instance.team_id.as_ref().map(|t| t.as_str()).unwrap_or("-"),
        instance.team_revision.map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
        instance.status.as_str(),
        instance.coordination.as_str(),
        instance.revision
    );
    if let Some(conv) = &instance.conversation_id {
        println!("conversation: {conv}");
    }
    for member in &instance.members {
        let runtime = agent_instances.iter().find(|a| a.id == member.instance_id);
        println!(
            "  member {} agent={}@{} instance={} status={} responsibility={}",
            member.agent_id,
            member.agent_id,
            member.agent_revision,
            member.instance_id,
            runtime.map(|a| a.status.as_str()).unwrap_or("unknown"),
            member.responsibility.as_deref().unwrap_or("-")
        );
    }
}

fn parse_origin(raw: &str) -> Result<MembershipOrigin, String> {
    Ok(match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "user_selected" | "user" => MembershipOrigin::UserSelected,
        "team_template" | "template" => MembershipOrigin::TeamTemplate,
        "auto_selected" | "auto" => MembershipOrigin::AutoSelected,
        "delegated" => MembershipOrigin::Delegated,
        "temporary_specialist" | "temporary" | "specialist" => MembershipOrigin::TemporarySpecialist,
        other => return Err(format!("invalid membership origin: {other}")),
    })
}

fn parse_selection_mode(raw: &str) -> Result<TeamSelectionMode, String> {
    Ok(match raw.trim().to_ascii_lowercase().as_str() {
        "minimal" | "min" => TeamSelectionMode::Minimal,
        "balanced" | "balance" | "default" => TeamSelectionMode::Balanced,
        "fastest" | "fast" => TeamSelectionMode::Fastest,
        other => return Err(format!("invalid selection mode: {other}")),
    })
}

fn parse_require(raw: &str) -> Result<CapabilityRequirement, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("--require needs a capability".into());
    }
    let mut capability = raw.to_string();
    let mut minimum_level = 0.5f32;
    if let Some((cap, level)) = raw.rsplit_once(':') {
        if let Ok(parsed) = level.parse::<f32>() {
            capability = cap.trim().to_string();
            minimum_level = parsed;
        }
    } else if let Some((cap, level)) = raw.rsplit_once('@') {
        if let Ok(parsed) = level.parse::<f32>() {
            capability = cap.trim().to_string();
            minimum_level = parsed;
        }
    }
    if capability.is_empty() {
        return Err(format!("invalid --require value: {raw}"));
    }
    Ok(CapabilityRequirement {
        capability,
        minimum_level,
        importance: 1.0,
        mandatory: true,
        estimated_work_ms: 0,
    })
}

pub fn cmd_team_builder(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{TEAM_USAGE}");
        return Ok(0);
    };
    let rest = args[1..].to_vec();
    match sub {
        "help" | "-h" | "--help" => {
            println!("{TEAM_USAGE}");
            Ok(0)
        }
        "list" => team_list(rest),
        "create" => team_create(rest),
        "inspect" | "show" => team_inspect(rest),
        "update" => team_update(rest),
        "duplicate" => team_duplicate(rest),
        "activate" => team_activate(rest),
        "archive" => team_archive(rest),
        "revisions" => team_revisions(rest),
        "instantiate" => team_instantiate(rest),
        "temporary" => team_temporary(rest),
        "instances" => team_instances(rest),
        "add-member" => team_add_member(rest),
        "remove-member" => team_remove_member(rest),
        "replace-member" => team_replace_member(rest),
        "save-template" => team_save_template(rest),
        "recommend" => team_recommend(rest),
        "post" => team_post(rest),
        "board" => team_board(rest),
        "ask" => team_ask(rest),
        "answer" => team_answer(rest),
        "inbox" => team_inbox(rest),
        "consume" => team_consume(rest),
        "handoff" => team_handoff(rest),
        other => Err(format!("unknown team builder subcommand: {other}\n{TEAM_USAGE}")),
    }
}

fn team_list(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut include_archived = false;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--all" => include_archived = true,
            "--json" => as_json = true,
            other => return Err(format!("unknown team list option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.teams().list(include_archived).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
    } else if list.is_empty() {
        println!("no teams");
    } else {
        for def in list {
            println!(
                "{}\t{}\trev={}\t{}\t{}",
                def.id,
                def.status.as_str(),
                def.active_revision,
                def.name,
                def.description
            );
        }
    }
    Ok(0)
}

fn team_create(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut manifest: Option<PathBuf> = None;
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let mut members: Vec<String> = Vec::new();
    let mut coordination: Option<CoordinationMode> = None;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--manifest" => manifest = Some(PathBuf::from(iter.next().ok_or("missing value for --manifest")?)),
            "--id" => id = Some(iter.next().ok_or("missing value for --id")?),
            "--name" => name = Some(iter.next().ok_or("missing value for --name")?),
            "--description" => description = Some(iter.next().ok_or("missing value for --description")?),
            "--members" => members.extend(parse_csv(&iter.next().ok_or("missing value for --members")?)),
            "--agent" => members.push(iter.next().ok_or("missing value for --agent")?),
            "--coordination" => {
                let raw = iter.next().ok_or("missing value for --coordination")?;
                coordination = Some(CoordinationMode::parse(&raw).ok_or(format!("invalid coordination mode: {raw}"))?);
            }
            "--json" => as_json = true,
            other => return Err(format!("unknown team create option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.teams();
    let (def, rev) = if let Some(path) = manifest {
        let file = if path.is_dir() { path.join("team.toml") } else { path };
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("cannot read team manifest {}: {e}", file.display()))?;
        service
            .create_from_toml(&text, id.as_deref(), name.as_deref())
            .map_err(|e| e.to_string())?
    } else {
        let id = id.ok_or("team create requires --id or --manifest FILE")?;
        let name = name.unwrap_or_else(|| id.clone());
        let members = members
            .into_iter()
            .map(|agent| TeamMemberDefinition {
                agent_id: AgentId::from(agent.as_str()),
                revision: None,
                responsibility: None,
                required: true,
            })
            .collect();
        service
            .create_inline(&id, &name, description.as_deref(), members, coordination)
            .map_err(|e| e.to_string())?
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "definition": def, "revision": rev })).map_err(|e| e.to_string())?
        );
    } else {
        print_team(&def, &rev);
    }
    Ok(0)
}

fn team_inspect(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut revision: Option<u64> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--revision" => {
                let raw = iter.next().ok_or("missing value for --revision")?;
                revision = Some(raw.parse().map_err(|_| format!("invalid revision: {raw}"))?);
            }
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team inspect option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("team inspect requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.teams();
    let def = service.get(id).map_err(|e| e.to_string())?;
    let rev_num = revision.unwrap_or(def.active_revision);
    let rev = service.revision(def.id.as_str(), rev_num).map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "definition": def, "revision": rev })).map_err(|e| e.to_string())?
        );
    } else {
        print_team(&def, &rev);
    }
    Ok(0)
}

fn team_update(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut manifest: Option<PathBuf> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--manifest" => manifest = Some(PathBuf::from(iter.next().ok_or("missing value for --manifest")?)),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team update option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("team update requires <id>")?;
    let manifest = manifest.ok_or("team update requires --manifest FILE")?;
    let file = if manifest.is_dir() { manifest.join("team.toml") } else { manifest };
    let text = std::fs::read_to_string(&file)
        .map_err(|e| format!("cannot read team manifest {}: {e}", file.display()))?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let rev = forge.teams().update_from_toml(id, &text).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&rev).map_err(|e| e.to_string())?);
    } else {
        println!("updated team {} -> revision {}", rev.team_id, rev.revision);
    }
    Ok(0)
}

fn team_duplicate(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut new_name: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--name" => new_name = Some(iter.next().ok_or("missing value for --name")?),
            other if other.starts_with('-') => return Err(format!("unknown team duplicate option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team duplicate requires <id> <new-id>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let def = forge
        .teams()
        .duplicate(&positional[0], &positional[1], new_name.as_deref())
        .map_err(|e| e.to_string())?;
    println!("created team {} rev {} ({})", def.id, def.active_revision, def.name);
    Ok(0)
}

fn team_activate(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown team activate option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team activate requires <id> <revision>".into());
    }
    let revision: u64 = positional[1].parse().map_err(|_| "invalid revision".to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let def = forge
        .teams()
        .activate_revision(&positional[0], revision)
        .map_err(|e| e.to_string())?;
    println!("activated team {} -> revision {}", def.id, def.active_revision);
    Ok(0)
}

fn team_archive(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown team archive option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("team archive requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    forge.teams().archive(id).map_err(|e| e.to_string())?;
    println!("archived team {id}");
    Ok(0)
}

fn team_revisions(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team revisions option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("team revisions requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.teams();
    let numbers = service.revision_numbers(id).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for number in numbers {
        if let Ok(rev) = service.revision(id, number) {
            out.push(rev);
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?);
    } else {
        for rev in &out {
            println!("{}\trev={}\t{}\tmembers={}", rev.team_id, rev.revision, rev.identity.name, rev.members.len());
        }
    }
    Ok(0)
}

fn team_instantiate(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut project_root: Option<PathBuf> = None;
    let mut conversation_id: Option<ConversationId> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--project" | "--workspace" => project_root = Some(PathBuf::from(iter.next().ok_or("missing value for --project")?)),
            "--conversation" => conversation_id = Some(ConversationId::from(iter.next().ok_or("missing value for --conversation")? as String)),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team instantiate option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let team_id = positional.first().ok_or("team instantiate requires <team-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    if let Some(cid) = &conversation_id {
        forge.conversations().get_conversation(cid.as_str()).map_err(|e| e.to_string())?;
    }
    let project_id = match project_root {
        Some(root) => Some(forge.projects.open_project(&root).map_err(|e| e.to_string())?.id),
        None => None,
    };
    let instance = forge
        .teams()
        .instantiate(team_id, conversation_id.clone(), project_id)
        .map_err(|e| e.to_string())?;
    if let Some(cid) = &conversation_id {
        let _ = forge.conversations().link_team(cid.as_str(), Some(&instance.id));
    }
    let agents = forge.teams().agent_instances(instance.id.as_str()).map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "instance": instance, "agent_instances": agents })).map_err(|e| e.to_string())?
        );
    } else {
        print_instance(&instance, &agents);
    }
    Ok(0)
}

fn team_temporary(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut project_root: Option<PathBuf> = None;
    let mut conversation_id: Option<ConversationId> = None;
    let mut name: Option<String> = None;
    let mut agents: Vec<String> = Vec::new();
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--project" | "--workspace" => project_root = Some(PathBuf::from(iter.next().ok_or("missing value for --project")?)),
            "--conversation" => conversation_id = Some(ConversationId::from(iter.next().ok_or("missing value for --conversation")? as String)),
            "--name" => name = Some(iter.next().ok_or("missing value for --name")?),
            "--agents" | "--members" => agents.extend(parse_csv(&iter.next().ok_or("missing value for --agents")?)),
            "--agent" => agents.push(iter.next().ok_or("missing value for --agent")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team temporary option: {other}")),
            other => agents.extend(parse_csv(&other)),
        }
    }
    if agents.is_empty() {
        return Err("team temporary requires --agents a,b".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    if let Some(cid) = &conversation_id {
        forge.conversations().get_conversation(cid.as_str()).map_err(|e| e.to_string())?;
    }
    let project_id = match project_root {
        Some(root) => Some(forge.projects.open_project(&root).map_err(|e| e.to_string())?.id),
        None => None,
    };
    let instance = forge
        .teams()
        .create_temporary(&agents, name.as_deref(), conversation_id.clone(), project_id)
        .map_err(|e| e.to_string())?;
    if let Some(cid) = &conversation_id {
        let _ = forge.conversations().link_team(cid.as_str(), Some(&instance.id));
    }
    let agent_instances = forge.teams().agent_instances(instance.id.as_str()).map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "instance": instance, "agent_instances": agent_instances })).map_err(|e| e.to_string())?
        );
    } else {
        print_instance(&instance, &agent_instances);
    }
    Ok(0)
}

fn team_instances(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut limit = 50usize;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other => return Err(format!("unknown team instances option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.teams().list_instances(limit).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
    } else if list.is_empty() {
        println!("no team instances");
    } else {
        for inst in &list {
            println!(
                "{}\tstatus={}\tmembers={}\tteam={}\tupdated={}",
                inst.id,
                inst.status.as_str(),
                inst.members.len(),
                inst.team_id.as_ref().map(|t| t.as_str()).unwrap_or("-"),
                inst.updated_at
            );
        }
    }
    Ok(0)
}

fn team_add_member(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut responsibility: Option<String> = None;
    let mut origin = MembershipOrigin::UserSelected;
    let mut pinned = false;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--responsibility" => responsibility = Some(iter.next().ok_or("missing value for --responsibility")?),
            "--origin" => origin = parse_origin(&iter.next().ok_or("missing value for --origin")?)?,
            "--pinned" => pinned = true,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team add-member option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team add-member requires <instance-id> <agent>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let member = forge
        .teams()
        .add_member(&positional[0], &positional[1], origin, responsibility.as_deref(), pinned)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&member).map_err(|e| e.to_string())?);
    } else {
        println!(
            "added member {} agent={} revision={} instance={} origin={}",
            member.agent_id,
            member.agent_id,
            member.agent_revision,
            member.instance_id,
            member.origin.as_str()
        );
    }
    Ok(0)
}

fn team_remove_member(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut mode = "cancel".to_string();
    let mut replacement: Option<String> = None;
    let mut responsibility: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--mode" => mode = iter.next().ok_or("missing value for --mode")?,
            "--replacement" => replacement = Some(iter.next().ok_or("missing value for --replacement")?),
            "--responsibility" => responsibility = Some(iter.next().ok_or("missing value for --responsibility")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team remove-member option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team remove-member requires <instance-id> <agent-or-instance-id>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.teams();
    if let Some(new_agent) = replacement {
        let member = service
            .replace_member(&positional[0], &positional[1], &new_agent, responsibility.as_deref())
            .map_err(|e| e.to_string())?;
        if as_json {
            println!("{}", serde_json::to_string_pretty(&member).map_err(|e| e.to_string())?);
        } else {
            println!(
                "replaced {} with {} (instance={})",
                positional[1], member.agent_id, member.instance_id
            );
        }
        return Ok(0);
    }
    let status = match mode.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "drain" => AgentInstanceStatus::Draining,
        "transfer" => AgentInstanceStatus::Disposed,
        "cancel" | "cancel_and_reconcile" => AgentInstanceStatus::Disposed,
        other => return Err(format!("invalid removal mode: {other}")),
    };
    let member = service
        .remove_member_with_status(&positional[0], &positional[1], status)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "member": member, "status": status.as_str() })).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "removed member {} (instance={}) status={}",
            member.agent_id,
            member.instance_id,
            status.as_str()
        );
    }
    Ok(0)
}

fn team_replace_member(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut responsibility: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--responsibility" => responsibility = Some(iter.next().ok_or("missing value for --responsibility")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team replace-member option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 3 {
        return Err("team replace-member requires <instance-id> <old-agent> <new-agent>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let member = forge
        .teams()
        .replace_member(&positional[0], &positional[1], &positional[2], responsibility.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&member).map_err(|e| e.to_string())?);
    } else {
        println!(
            "replaced {} with {} (instance={})",
            positional[1], member.agent_id, member.instance_id
        );
    }
    Ok(0)
}

fn team_save_template(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut new_id: Option<String> = None;
    let mut new_name: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--id" => new_id = Some(iter.next().ok_or("missing value for --id")?),
            "--name" => new_name = Some(iter.next().ok_or("missing value for --name")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team save-template option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let instance_id = positional.first().ok_or("team save-template requires <instance-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.teams();
    let def = service
        .save_as_template(instance_id, new_id.as_deref(), new_name.as_deref())
        .map_err(|e| e.to_string())?;
    let rev = service.active_revision(def.id.as_str()).map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "definition": def, "revision": rev })).map_err(|e| e.to_string())?
        );
    } else {
        println!("saved team template {} rev {} ({})", def.id, rev.revision, def.name);
    }
    Ok(0)
}

fn team_recommend(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut requirements: Vec<CapabilityRequirement> = Vec::new();
    let mut pinned: Vec<String> = Vec::new();
    let mut excluded: Vec<String> = Vec::new();
    let mut max_agents = 4usize;
    let mut mode = TeamSelectionMode::Balanced;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--require" => requirements.push(parse_require(&iter.next().ok_or("missing value for --require")?)?),
            "--pinned" => pinned.extend(parse_csv(&iter.next().ok_or("missing value for --pinned")?)),
            "--excluded" => excluded.extend(parse_csv(&iter.next().ok_or("missing value for --excluded")?)),
            "--max-agents" => {
                let raw = iter.next().ok_or("missing value for --max-agents")?;
                max_agents = raw.parse().map_err(|_| "invalid --max-agents".to_string())?;
            }
            "--mode" => mode = parse_selection_mode(&iter.next().ok_or("missing value for --mode")?)?,
            "--json" => as_json = true,
            other => return Err(format!("unknown team recommend option: {other}")),
        }
    }
    if requirements.is_empty() {
        return Err("team recommend requires at least one --require CAP[:LEVEL]".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let budget = SelectionBudget { max_agents, max_cost: None, max_total_ms: None };
    let result = forge
        .teams()
        .recommend(&requirements, &pinned, &excluded, budget, mode, &SelectionPolicy::default())
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
    } else {
        println!(
            "selection: complete={} members={} confidence={:.2}",
            result.complete,
            result.members.len(),
            result.confidence
        );
        if let Some(ms) = result.estimated_duration_ms {
            println!("estimated_duration_ms: {ms}");
        }
        if let Some(cost) = result.estimated_cost {
            println!("estimated_cost: {cost:.2}");
        }
        for member in &result.members {
            println!(
                "  member {} rev={} ({}) score={:.3} reasons=[{}]",
                member.agent_id,
                member.agent_revision,
                member.display_name,
                member.score,
                member.reasons.join("; ")
            );
        }
        for req in &result.uncovered {
            println!(
                "  uncovered {} minimum_level={:.2} mandatory={}",
                req.capability, req.minimum_level, req.mandatory
            );
        }
        for alt in &result.alternatives {
            let ids: Vec<String> = alt.members.iter().map(|id| id.to_string()).collect();
            println!(
                "  alternative {}: [{}] quality={:.2} makespan_ms={} cost={:.2} score={:.3}",
                alt.label,
                ids.join(", "),
                alt.estimated_quality,
                alt.estimated_makespan_ms,
                alt.estimated_cost,
                alt.score
            );
        }
        for reason in &result.reasons {
            println!("  reason [{}] {}", reason.code, reason.message);
        }
    }
    Ok(0)
}

fn team_post(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut kind = BlackboardEntryKind::Fact;
    let mut author: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--kind" => {
                let raw = iter.next().ok_or("missing value for --kind")?;
                kind = BlackboardEntryKind::parse(&raw).ok_or(format!("invalid blackboard kind: {raw}"))?;
            }
            "--author" => author = Some(iter.next().ok_or("missing value for --author")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team post option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team post requires <instance-id> <key> [value...]".into());
    }
    let instance_id = positional[0].clone();
    let key = positional[1].clone();
    let value_text = positional[2..].join(" ");
    if value_text.trim().is_empty() {
        return Err("team post requires a value".into());
    }
    let payload: serde_json::Value =
        serde_json::from_str(&value_text).unwrap_or(serde_json::Value::String(value_text));
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let entry = forge
        .collaboration()
        .post_entry(&instance_id, &key, kind, payload, author.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?);
    } else {
        println!(
            "{} rev={} kind={} author={} payload={}",
            entry.key,
            entry.revision,
            entry.kind.as_str(),
            entry.author.as_deref().unwrap_or("-"),
            entry.payload
        );
    }
    Ok(0)
}

fn team_board(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut prefix = String::new();
    let mut limit = 100usize;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--prefix" => prefix = iter.next().ok_or("missing value for --prefix")?,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team board option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let instance_id = positional.first().ok_or("team board requires <instance-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let entries = forge
        .collaboration()
        .entries(instance_id, &prefix, limit)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?);
    } else if entries.is_empty() {
        println!("blackboard is empty");
    } else {
        for entry in &entries {
            println!(
                "{}\trev={}\tkind={}\tauthor={}\t{}",
                entry.key,
                entry.revision,
                entry.kind.as_str(),
                entry.author.as_deref().unwrap_or("-"),
                entry.payload
            );
        }
    }
    Ok(0)
}

fn team_ask(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut question_id: Option<String> = None;
    let mut contract: Option<String> = None;
    let mut subject = String::new();
    let mut depth = 0u32;
    let mut max_depth: Option<u32> = None;
    let mut max_pending: Option<u32> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--question-id" => question_id = Some(iter.next().ok_or("missing value for --question-id")?),
            "--contract" => contract = Some(iter.next().ok_or("missing value for --contract")?),
            "--subject" => subject = iter.next().ok_or("missing value for --subject")?,
            "--depth" => depth = iter.next().ok_or("missing value for --depth")?.parse().map_err(|_| "invalid --depth".to_string())?,
            "--max-depth" => max_depth = Some(iter.next().ok_or("missing value for --max-depth")?.parse().map_err(|_| "invalid --max-depth".to_string())?),
            "--max-pending" => max_pending = Some(iter.next().ok_or("missing value for --max-pending")?.parse().map_err(|_| "invalid --max-pending".to_string())?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team ask option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 4 {
        return Err("team ask requires <instance-id> <from> <to> <question...>".into());
    }
    let instance_id = positional[0].clone();
    let from = positional[1].clone();
    let to = positional[2].clone();
    let question = positional[3..].join(" ");
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let outcome = forge
        .collaboration()
        .ask(
            &instance_id,
            &from,
            &to,
            question_id.as_deref(),
            &subject,
            &question,
            contract.as_deref(),
            depth,
            &forge_application::AskOptions { max_depth, max_pending },
        )
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&outcome).map_err(|e| e.to_string())?);
    } else {
        match &outcome {
            forge_application::AskOutcome::Answered { answer, source, .. } => {
                println!("answered ({source}): {answer}");
            }
            forge_application::AskOutcome::Queued { message_id, question_id, recipient } => {
                println!("queued {question_id} -> {recipient} (message {message_id})");
            }
            forge_application::AskOutcome::Escalated { question_id, reason } => {
                println!("escalated {question_id}: {reason}");
            }
        }
    }
    Ok(0)
}

fn team_answer(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut evidence: Vec<String> = Vec::new();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--evidence" => evidence.push(iter.next().ok_or("missing value for --evidence")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team answer option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 4 {
        return Err("team answer requires <from> <to> <question-id> <answer...>".into());
    }
    let from = positional[0].clone();
    let to = positional[1].clone();
    let question_id = positional[2].clone();
    let answer = positional[3..].join(" ");
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let message = forge
        .collaboration()
        .answer(&from, &to, &question_id, &answer, evidence)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&message).map_err(|e| e.to_string())?);
    } else {
        println!("delivered answer {} to {} (message {})", question_id, to, message.message_id);
    }
    Ok(0)
}

fn team_inbox(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut include_consumed = false;
    let mut limit = 50usize;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--all" => include_consumed = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team inbox option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let recipient = positional.first().ok_or("team inbox requires <recipient>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let messages = forge
        .collaboration()
        .inbox(recipient, include_consumed, limit)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&messages).map_err(|e| e.to_string())?);
    } else if messages.is_empty() {
        println!("inbox is empty");
    } else {
        for m in &messages {
            println!(
                "#{}\t{}\t{}\tfrom={}\tkind={}\t{}",
                m.sequence,
                m.message_id,
                m.delivery_status,
                m.sender_id,
                m.payload.kind(),
                serde_json::to_string(&m.payload).unwrap_or_default()
            );
        }
    }
    Ok(0)
}

fn team_consume(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team consume option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team consume requires <recipient> <message-id>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let changed = forge
        .collaboration()
        .consume(&positional[0], &positional[1])
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", json!({ "recipient": positional[0], "messageId": positional[1], "consumed": changed }));
    } else if changed {
        println!("consumed {} for {}", positional[1], positional[0]);
    } else {
        println!("already consumed or not found: {}", positional[1]);
    }
    Ok(0)
}

fn team_handoff(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut objective: Option<String> = None;
    let mut remaining: Vec<String> = Vec::new();
    let mut completed: Vec<String> = Vec::new();
    let mut workspace_snapshot: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--objective" => objective = Some(iter.next().ok_or("missing value for --objective")?),
            "--remaining" => remaining.push(iter.next().ok_or("missing value for --remaining")?),
            "--completed" => completed.push(iter.next().ok_or("missing value for --completed")?),
            "--workspace" => workspace_snapshot = Some(iter.next().ok_or("missing value for --workspace")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown team handoff option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("team handoff requires <instance-id> <agent-or-instance-id>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let instance = forge.teams().get_instance(&positional[0]).map_err(|e| e.to_string())?;
    let target = &positional[1];
    let member = instance
        .members
        .iter()
        .find(|m| m.agent_id.as_str() == target || m.instance_id.as_str() == target)
        .ok_or_else(|| format!("active member not found in {}: {target}", instance.id))?
        .clone();
    let handoff = Handoff {
        source_instance: member.instance_id.clone(),
        objective: objective.unwrap_or_else(|| {
            format!(
                "Continue work previously assigned to {}",
                member
                    .responsibility
                    .as_deref()
                    .map(|r| format!("{} ({})", member.agent_id, r))
                    .unwrap_or_else(|| member.agent_id.to_string())
            )
        }),
        completed_items: completed,
        remaining_items: if remaining.is_empty() {
            vec!["Continue the unfinished work using the current workspace, contracts and evidence.".into()]
        } else {
            remaining
        },
        decisions: vec![],
        contracts: vec![],
        changes: vec![],
        evidence: vec![],
        diagnostics: vec![],
        unresolved_questions: vec![],
        workspace_snapshot,
        created_at: 0,
    };
    let stored = forge
        .collaboration()
        .record_handoff(instance.id.as_str(), handoff)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&stored).map_err(|e| e.to_string())?);
    } else {
        println!("stored handoff {} for {} (source instance {})", stored.id, member.agent_id, member.instance_id);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_dispatch_does_not_capture_plan_execution() {
        assert!(is_builder_invocation(&["create".into(), "--id".into(), "x".into()]));
        assert!(is_builder_invocation(&["recommend".into(), "--require".into(), "ui.layout".into()]));
        assert!(!is_builder_invocation(&["--plan".into(), "plan.json".into()]));
        assert!(!is_builder_invocation(&["--workspace".into(), "/tmp/x".into()]));
        assert!(!is_builder_invocation(&[]));
    }

    #[test]
    fn require_parser_accepts_capability_with_optional_level() {
        let req = parse_require("ui.layout").unwrap();
        assert_eq!(req.capability, "ui.layout");
        assert!((req.minimum_level - 0.5).abs() < 1e-6);
        assert!(req.mandatory);
        let req = parse_require("language.rust:0.8").unwrap();
        assert_eq!(req.capability, "language.rust");
        assert!((req.minimum_level - 0.8).abs() < 1e-6);
        let req = parse_require("framework.nsh@0.7").unwrap();
        assert_eq!(req.capability, "framework.nsh");
        assert!((req.minimum_level - 0.7).abs() < 1e-6);
        assert!(parse_require(":0.7").is_err());
    }
}
