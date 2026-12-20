use super::*;

pub(crate) fn team_post(args: Vec<String>) -> Result<i32, String> {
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

pub(crate) fn team_board(args: Vec<String>) -> Result<i32, String> {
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

pub(crate) fn team_ask(args: Vec<String>) -> Result<i32, String> {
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

pub(crate) fn team_answer(args: Vec<String>) -> Result<i32, String> {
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

pub(crate) fn team_inbox(args: Vec<String>) -> Result<i32, String> {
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

pub(crate) fn team_consume(args: Vec<String>) -> Result<i32, String> {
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

pub(crate) fn team_handoff(args: Vec<String>) -> Result<i32, String> {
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

