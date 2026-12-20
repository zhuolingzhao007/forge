use forge_application::{default_data_dir, Forge};
use forge_domain::*;
use serde_json::json;
use std::path::{Path, PathBuf};

const AGENT_USAGE: &str = "usage:
  forge agent list [--all] [--data-dir DIR] [--json]
  forge agent create --manifest FILE [--id ID] [--data-dir DIR] [--json]
  forge agent inspect <id> [--revision N] [--data-dir DIR] [--json]
  forge agent update <id> --manifest FILE [--data-dir DIR] [--json]
  forge agent duplicate <id> <new-id> [--name NAME] [--data-dir DIR]
  forge agent activate <id> <revision> [--data-dir DIR]
  forge agent archive <id> [--data-dir DIR]
  forge agent revisions <id> [--data-dir DIR] [--json]
  forge agent run <id> [run options] <prompt>   (built-in aliases: rust-engineer, nsh-engineer, ui-designer, reviewer, implementer, general)";

fn load_manifest_text(path: &Path) -> Result<(String, PathBuf), String> {
    let (file, base) = if path.is_dir() {
        (path.join("agent.toml"), path.to_path_buf())
    } else {
        let base = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        (path.to_path_buf(), base)
    };
    let text = std::fs::read_to_string(&file).map_err(|e| format!("cannot read manifest {}: {e}", file.display()))?;
    Ok((text, base))
}

fn print_revision_human(def: &AgentDefinition, rev: &AgentRevision) {
    println!("agent: {}", def.id);
    println!("name: {}", rev.identity.name);
    println!("version: {}", rev.identity.version);
    println!("status: {}", def.status.as_str());
    println!("active_revision: {}", def.active_revision);
    println!("inspected_revision: {}", rev.revision);
    if rev.parent_revision.is_some() {
        println!("parent_revision: {}", rev.parent_revision.unwrap());
    }
    println!("source: {}", rev.source);
    println!("content_hash: {}", rev.content_hash);
    if !rev.identity.description.is_empty() {
        println!("description: {}", rev.identity.description);
    }
    let caps: Vec<String> = rev
        .capabilities
        .iter()
        .map(|c| format!("{}:{:.2}", c.capability, c.declared_level.unwrap_or(1.0)))
        .collect();
    println!("capabilities: {}", caps.join(", "));
    if !rev.skills.is_empty() {
        println!("skills_required: {}", rev.skills.required.join(", "));
        println!("skills_optional: {}", rev.skills.optional.join(", "));
    }
    if !rev.tools.is_empty() {
        println!("tools_required: {}", rev.tools.required.join(", "));
        println!("tools_optional: {}", rev.tools.optional.join(", "));
    }
    if !rev.knowledge.sources.is_empty() {
        println!("knowledge: {}", rev.knowledge.sources.join(", "));
    }
    println!(
        "model_policy: strategy={} tier={} fallback={}{}",
        rev.model_policy.strategy,
        rev.model_policy.preferred_tier,
        rev.model_policy.allow_fallback,
        match (&rev.model_policy.provider, &rev.model_policy.model) {
            (Some(p), Some(m)) => format!(" provider={p} model={m}"),
            _ => String::new(),
        }
    );
    println!("instructions_source: {}", rev.instructions_source.as_deref().unwrap_or("-"));
    println!("instructions_chars: {}", rev.instructions.chars().count());
}

pub async fn cmd_agent(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{AGENT_USAGE}");
        return Ok(0);
    };
    let rest = args[1..].to_vec();
    match sub {
        "-h" | "--help" | "help" => {
            println!("{AGENT_USAGE}");
            Ok(0)
        }
        "list" => cmd_agent_list(rest),
        "create" => cmd_agent_create(rest),
        "inspect" | "show" => cmd_agent_inspect(rest),
        "update" => cmd_agent_update(rest),
        "duplicate" => cmd_agent_duplicate(rest),
        "activate" => cmd_agent_activate(rest),
        "archive" => cmd_agent_archive(rest),
        "revisions" => cmd_agent_revisions(rest),
        "run" => cmd_agent_run(rest).await,
        other => Err(format!("unknown agent subcommand: {other}\n{AGENT_USAGE}")),
    }
}

fn cmd_agent_list(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut include_archived = false;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--all" => include_archived = true,
            "--json" => as_json = true,
            other => return Err(format!("unknown agent list option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let agents = forge.agents();
    let list = agents.list(include_archived).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
        return Ok(0);
    }
    if list.is_empty() {
        println!("no agents");
        return Ok(0);
    }
    for def in list {
        let rev = agents.active_revision(def.id.as_str()).ok();
        println!(
            "{}\t{}\t{}\trev={}\t{}",
            def.id,
            def.status.as_str(),
            def.name,
            def.active_revision,
            rev.map(|r| r.identity.description).unwrap_or_else(|| def.description.clone())
        );
    }
    Ok(0)
}

fn cmd_agent_create(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut manifest: Option<PathBuf> = None;
    let mut id_override: Option<String> = None;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--manifest" => manifest = Some(PathBuf::from(iter.next().ok_or("missing value for --manifest")?)),
            "--id" => id_override = Some(iter.next().ok_or("missing value for --id")?),
            "--json" => as_json = true,
            other => return Err(format!("unknown agent create option: {other}")),
        }
    }
    let manifest = manifest.ok_or("agent create requires --manifest FILE")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let agents = forge.agents();
    let (text, base) = load_manifest_text(&manifest)?;
    let (def, rev, warnings) = agents
        .create_from_toml(&text, &base, id_override.as_deref(), "user")
        .map_err(|e| e.to_string())?;
    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    if as_json {
        let value = json!({
            "definition": def,
            "revision": rev,
            "warnings": warnings,
        });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        println!("created agent {} rev {} ({})", def.id, rev.revision, rev.identity.name);
        if !warnings.is_empty() {
            for warning in &warnings {
                println!("warning: {warning}");
            }
        }
    }
    Ok(0)
}

fn cmd_agent_inspect(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut revision: Option<u64> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--revision" => {
                let value = iter.next().ok_or("missing value for --revision")?;
                revision = Some(value.parse().map_err(|_| format!("invalid revision: {value}"))?);
            }
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown agent inspect option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("agent inspect requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let agents = forge.agents();
    let def = agents.get(id).map_err(|e| e.to_string())?;
    let rev_num = revision.unwrap_or(def.active_revision);
    let rev = agents.revision(def.id.as_str(), rev_num).map_err(|e| e.to_string())?;
    if as_json {
        let value = json!({ "definition": def, "revision": rev });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        print_revision_human(&def, &rev);
    }
    Ok(0)
}

fn cmd_agent_update(args: Vec<String>) -> Result<i32, String> {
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
            other if other.starts_with('-') => return Err(format!("unknown agent update option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("agent update requires <id>")?;
    let manifest = manifest.ok_or("agent update requires --manifest FILE")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let agents = forge.agents();
    let (text, base) = load_manifest_text(&manifest)?;
    let (rev, warnings) = agents
        .update_from_toml(id, &text, &base)
        .map_err(|e| e.to_string())?;
    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    if as_json {
        let value = json!({ "revision": rev, "warnings": warnings });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        println!("updated agent {} -> revision {}", rev.agent_id, rev.revision);
    }
    Ok(0)
}

fn cmd_agent_duplicate(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut new_name: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--name" => new_name = Some(iter.next().ok_or("missing value for --name")?),
            other if other.starts_with('-') => return Err(format!("unknown agent duplicate option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("agent duplicate requires <id> <new-id>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let def = forge
        .agents()
        .duplicate(&positional[0], &positional[1], new_name.as_deref())
        .map_err(|e| e.to_string())?;
    println!("created agent {} rev {} ({})", def.id, def.active_revision, def.name);
    Ok(0)
}

fn cmd_agent_activate(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown agent activate option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("agent activate requires <id> <revision>".into());
    }
    let revision: u64 = positional[1].parse().map_err(|_| "invalid revision".to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let def = forge
        .agents()
        .activate_revision(&positional[0], revision)
        .map_err(|e| e.to_string())?;
    println!("activated agent {} -> revision {}", def.id, def.active_revision);
    Ok(0)
}

fn cmd_agent_archive(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown agent archive option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("agent archive requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    forge.agents().archive(id).map_err(|e| e.to_string())?;
    println!("archived agent {id}");
    Ok(0)
}

fn cmd_agent_revisions(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown agent revisions option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("agent revisions requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let summaries = forge.agents().revision_summaries(id).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&summaries).map_err(|e| e.to_string())?);
    } else {
        for s in summaries {
            println!(
                "{}\trev={}\t{}\t{}\tsource={}\thash={}",
                s.agent_id, s.revision, s.name, s.version, s.source, s.content_hash
            );
        }
    }
    Ok(0)
}

async fn cmd_agent_run(args: Vec<String>) -> Result<i32, String> {
    if args.is_empty() {
        return Err("agent run requires <id> <prompt>".into());
    }
    let id = args[0].clone();
    if id.starts_with('-') {
        return Err(format!("unknown agent run option: {id}"));
    }
    let mut forwarded = vec!["--agent".to_string(), id];
    forwarded.extend(args[1..].iter().cloned());
    super::cmd_run(forwarded).await
}
