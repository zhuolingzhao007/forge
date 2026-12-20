
use super::*;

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

pub(crate) fn parse_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub(crate) fn print_team(def: &TeamDefinition, rev: &TeamRevision) {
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

pub(crate) fn print_instance(instance: &TeamInstance, agent_instances: &[AgentInstance]) {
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

pub(crate) fn parse_origin(raw: &str) -> Result<MembershipOrigin, String> {
    Ok(match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "user_selected" | "user" => MembershipOrigin::UserSelected,
        "team_template" | "template" => MembershipOrigin::TeamTemplate,
        "auto_selected" | "auto" => MembershipOrigin::AutoSelected,
        "delegated" => MembershipOrigin::Delegated,
        "temporary_specialist" | "temporary" | "specialist" => MembershipOrigin::TemporarySpecialist,
        other => return Err(format!("invalid membership origin: {other}")),
    })
}

pub(crate) fn parse_selection_mode(raw: &str) -> Result<TeamSelectionMode, String> {
    Ok(match raw.trim().to_ascii_lowercase().as_str() {
        "minimal" | "min" => TeamSelectionMode::Minimal,
        "balanced" | "balance" | "default" => TeamSelectionMode::Balanced,
        "fastest" | "fast" => TeamSelectionMode::Fastest,
        other => return Err(format!("invalid selection mode: {other}")),
    })
}

pub(crate) fn parse_require(raw: &str) -> Result<CapabilityRequirement, String> {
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
