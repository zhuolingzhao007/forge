use forge_application::{default_data_dir, Forge};
use forge_domain::*;
use serde_json::json;
use std::path::PathBuf;

const CONVERSATION_USAGE: &str = "usage:
  forge conversation create [--title TEXT] [--project DIR] [--mode chat|agent|team|mission] [--data-dir DIR] [--json]
  forge conversation list [--project DIR] [--limit N] [--data-dir DIR] [--json]
  forge conversation show <id> [--limit N] [--data-dir DIR] [--json]
  forge conversation send <id> [--text TEXT] [--file PATH]... [--image PATH]...
      [--from user|system|agent:<id>] [--reply-to MESSAGE_ID] [--data-dir DIR] [--json]
  forge attachment import <path> [--name NAME] [--data-dir DIR] [--json]";

fn parse_sender(raw: &str) -> Result<(SenderKind, Option<String>), String> {
    let raw = raw.trim();
    if raw == "user" || raw == "system" || raw == "team" {
        let kind = SenderKind::parse(raw).unwrap();
        return Ok((kind, None));
    }
    if let Some(id) = raw.strip_prefix("agent:") {
        if id.trim().is_empty() {
            return Err("--from agent:<id> requires an agent id".into());
        }
        return Ok((SenderKind::Agent, Some(id.trim().to_string())));
    }
    if raw == "agent" {
        return Ok((SenderKind::Agent, None));
    }
    Err(format!(
        "invalid --from '{raw}' (expected user, system, agent:<id> or team)"
    ))
}

fn print_conversation(conversation: &Conversation) {
    println!(
        "{}\t{}\tmode={}\tmessages={}\ttitle={}",
        conversation.id,
        conversation.updated_at,
        conversation.mode.as_str(),
        conversation.last_message_seq,
        conversation.title
    );
}

fn print_message(message: &Message, attachments: &[Attachment]) {
    let sender = match (&message.sender_kind, &message.sender_id) {
        (SenderKind::Agent, Some(id)) => format!("agent:{id}"),
        (kind, Some(id)) => format!("{}:{id}", kind.as_str()),
        (kind, None) => kind.as_str().to_string(),
    };
    let mut text_parts = Vec::new();
    let mut attachment_parts = Vec::new();
    for part in &message.parts {
        match part {
            ContentPart::Text { text } => text_parts.push(text.clone()),
            ContentPart::Image { attachment_id } => {
                let name = attachments
                    .iter()
                    .find(|a| &a.id == attachment_id)
                    .map(|a| a.display_name.clone())
                    .unwrap_or_else(|| attachment_id.to_string());
                attachment_parts.push(format!("[image {name}]"));
            }
            ContentPart::File { attachment_id } => {
                let name = attachments
                    .iter()
                    .find(|a| &a.id == attachment_id)
                    .map(|a| a.display_name.clone())
                    .unwrap_or_else(|| attachment_id.to_string());
                attachment_parts.push(format!("[file {name}]"));
            }
            other => attachment_parts.push(format!("[{}]", serde_json::to_string(other).unwrap_or_default())),
        }
    }
    let mut line = format!("#{} {} ({})", message.sequence, sender, message.status);
    if !text_parts.is_empty() {
        line.push_str(": ");
        line.push_str(&text_parts.join("\n"));
    }
    if !attachment_parts.is_empty() {
        line.push(' ');
        line.push_str(&attachment_parts.join(" "));
    }
    println!("{line}");
    for attachment in attachments {
        println!(
            "    attachment {} {} ({}, {} bytes, status={}, artifact={})",
            attachment.id,
            attachment.display_name,
            attachment.media_type,
            attachment.size_bytes,
            attachment.status.as_str(),
            attachment.artifact_id
        );
    }
}

pub fn cmd_conversation(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{CONVERSATION_USAGE}");
        return Ok(0);
    };
    let rest = args[1..].to_vec();
    match sub {
        "-h" | "--help" | "help" => {
            println!("{CONVERSATION_USAGE}");
            Ok(0)
        }
        "create" => conv_create(rest),
        "list" => conv_list(rest),
        "show" | "history" => conv_show(rest),
        "send" | "message" => conv_send(rest),
        other => Err(format!("unknown conversation subcommand: {other}\n{CONVERSATION_USAGE}")),
    }
}

fn conv_create(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut title: Option<String> = None;
    let mut project_root: Option<PathBuf> = None;
    let mut mode = ConversationMode::Chat;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--title" => title = Some(iter.next().ok_or("missing value for --title")?),
            "--project" | "--workspace" => project_root = Some(PathBuf::from(iter.next().ok_or("missing value for --project")?)),
            "--mode" => {
                let value = iter.next().ok_or("missing value for --mode")?;
                mode = ConversationMode::parse(&value).ok_or(format!("invalid mode: {value}"))?;
            }
            "--json" => as_json = true,
            other => return Err(format!("unknown conversation create option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project_id = match project_root {
        Some(root) => Some(forge.projects.open_project(&root).map_err(|e| e.to_string())?.id),
        None => None,
    };
    let conversation = forge
        .conversations()
        .create_conversation(project_id, title.as_deref(), mode)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&conversation).map_err(|e| e.to_string())?);
    } else {
        print_conversation(&conversation);
    }
    Ok(0)
}

fn conv_list(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut project_root: Option<PathBuf> = None;
    let mut limit = 50usize;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--project" | "--workspace" => project_root = Some(PathBuf::from(iter.next().ok_or("missing value for --project")?)),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other => return Err(format!("unknown conversation list option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project_id = match project_root {
        Some(root) => Some(forge.projects.open_project(&root).map_err(|e| e.to_string())?.id),
        None => None,
    };
    let list = forge
        .conversations()
        .list_conversations(project_id.as_ref().map(|p| p.as_str()), limit)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
    } else if list.is_empty() {
        println!("no conversations");
    } else {
        for c in &list {
            print_conversation(c);
        }
    }
    Ok(0)
}

fn conv_show(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut limit = 200usize;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown conversation show option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("conversation show requires <id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.conversations();
    let conversation = service.get_conversation(id).map_err(|e| e.to_string())?;
    let history = service.history(id, limit).map_err(|e| e.to_string())?;
    if as_json {
        let value = json!({ "conversation": conversation, "messages": history });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        print_conversation(&conversation);
        for entry in &history {
            print_message(&entry.message, &entry.attachments);
        }
    }
    Ok(0)
}

fn conv_send(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut text_flag: Option<String> = None;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut images: Vec<PathBuf> = Vec::new();
    let mut sender_raw = "user".to_string();
    let mut reply_to: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--text" => text_flag = Some(iter.next().ok_or("missing value for --text")?),
            "--file" => files.push(PathBuf::from(iter.next().ok_or("missing value for --file")?)),
            "--image" => images.push(PathBuf::from(iter.next().ok_or("missing value for --image")?)),
            "--attach" => {
                let path = PathBuf::from(iter.next().ok_or("missing value for --attach")?);
                let is_image = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "svg"))
                    .unwrap_or(false);
                if is_image {
                    images.push(path);
                } else {
                    files.push(path);
                }
            }
            "--from" => sender_raw = iter.next().ok_or("missing value for --from")?,
            "--reply-to" => reply_to = Some(iter.next().ok_or("missing value for --reply-to")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown conversation send option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("conversation send requires <id>")?.clone();
    let mut positional_text = positional[1..].join(" ");
    if let Some(flag) = text_flag {
        if positional_text.is_empty() {
            positional_text = flag;
        } else {
            positional_text = format!("{flag}\n{positional_text}");
        }
    }
    let (sender_kind, sender_id) = parse_sender(&sender_raw)?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.conversations();
    let _ = service.get_conversation(&id).map_err(|e| e.to_string())?;
    let mut attachment_ids: Vec<AttachmentId> = Vec::new();
    for path in files {
        let attachment = service
            .attachments()
            .import_file(&path, None)
            .map_err(|e| e.to_string())?;
        attachment_ids.push(attachment.id);
    }
    for path in images {
        let attachment = service
            .attachments()
            .import_file(&path, None)
            .map_err(|e| e.to_string())?;
        if !attachment.is_image() {
            return Err(format!(
                "--image expects an image file; {} was detected as {}",
                attachment.display_name, attachment.media_type
            ));
        }
        attachment_ids.push(attachment.id);
    }
    if positional_text.trim().is_empty() && attachment_ids.is_empty() {
        return Err("conversation send requires --text, positional text or an attachment".into());
    }
    let message = service
        .send_message(
            &id,
            sender_kind,
            sender_id.as_deref(),
            &positional_text,
            &attachment_ids,
            reply_to.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    if as_json {
        let attachments = service.message_attachments(message.id.as_str()).map_err(|e| e.to_string())?;
        let value = json!({ "message": message, "attachments": attachments });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        println!(
            "message {} seq={} attachments={}",
            message.id,
            message.sequence,
            attachment_ids.len()
        );
    }
    Ok(0)
}

pub fn cmd_attachment(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{CONVERSATION_USAGE}");
        return Ok(0);
    };
    if sub == "-h" || sub == "--help" || sub == "help" {
        println!("{CONVERSATION_USAGE}");
        return Ok(0);
    }
    if sub != "import" {
        return Err(format!("unknown attachment subcommand: {sub}\n{CONVERSATION_USAGE}"));
    }
    let mut data_dir = default_data_dir();
    let mut display_name: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args[1..].iter().cloned();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--name" => display_name = Some(iter.next().ok_or("missing value for --name")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown attachment import option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let path = positional.first().ok_or("attachment import requires <path>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let attachment = forge
        .conversations()
        .attachments()
        .import_file(path, display_name.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&attachment).map_err(|e| e.to_string())?);
    } else {
        println!(
            "attachment {} {} ({}, {} bytes, status={}, artifact={})",
            attachment.id,
            attachment.display_name,
            attachment.media_type,
            attachment.size_bytes,
            attachment.status.as_str(),
            attachment.artifact_id
        );
    }
    Ok(0)
}
