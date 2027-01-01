use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectedNote {
    pub from_slot: Option<String>,
    pub to_slot: String,
    pub text: String,
    pub ts: i64,
}

pub fn push_directed_note(
    state: &mut crate::state::MissionState,
    from_slot: Option<String>,
    to_slot: String,
    text: String,
    ts: i64,
) {
    state.directed_notes.push(DirectedNote {
        from_slot,
        to_slot,
        text,
        ts,
    });
}

pub fn handle(
    state: Option<&crate::state::MissionState>,
    cmd: &crate::decide::Command,
) -> Result<Vec<crate::events::MissionEvent>, String> {
    use crate::decide::Command;
    use crate::events::{InboxSeed, MissionEvent};

    let Command::SendTargetedMessage {
        text,
        from_slot,
        to_slot,
    } = cmd
    else {
        return Err("unexpected command for targeted message handler".to_string());
    };
    let Some(s) = state else {
        return Err("mission not found".into());
    };
    let Some(to) = to_slot
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    else {
        return Err("toSlot is required for targeted message".into());
    };

    let limit = s
        .policy
        .get("org")
        .and_then(|o| o.get("communication"))
        .and_then(|c| c.get("maxFollowupsPerQuestion"))
        .and_then(|v| v.as_u64())
        .unwrap_or(3);
    let prior = s
        .directed_notes
        .iter()
        .filter(|n| n.to_slot == to && n.from_slot.as_deref() == from_slot.as_deref())
        .count() as u64;

    if limit == 0 || prior >= limit {
        return Ok(vec![MissionEvent::InboxOpened {
            item: InboxSeed {
                id: format!(
                    "inbox-peer-limit-{}-{}",
                    s.event_count,
                    s.last_seq + 1 + s.inbox.len() as i64
                ),
                kind: "peer_exchange_limit".to_string(),
                blocking: false,
                payload: serde_json::json!({
                    "fromSlot": from_slot.clone().unwrap_or_default(),
                    "toSlot": to,
                    "limit": limit,
                }),
            },
        }]);
    }

    let mut events: Vec<MissionEvent> = s
        .attempts
        .iter()
        .filter(|a| {
            a.status == "running"
                && a
                    .task_id
                    .as_deref()
                    .and_then(|tid| s.tasks.iter().find(|t| t.id == tid))
                    .and_then(|t| t.card.slot_id.as_deref())
                    == Some(to)
        })
        .map(|a| MissionEvent::AttemptSteered {
            attempt_id: a.id.clone(),
            message: text.clone(),
        })
        .collect();
    events.push(MissionEvent::DirectedMessagePosted {
        from_slot: from_slot.clone(),
        to_slot: to.to_string(),
        text: text.clone(),
    });
    Ok(events)
}

pub fn notes_block_for_slot(state: &crate::state::MissionState, slot_id: &str) -> String {
    let mut notes: Vec<&DirectedNote> = state
        .directed_notes
        .iter()
        .filter(|n| n.to_slot == slot_id && !n.text.is_empty())
        .collect();
    if notes.is_empty() {
        return String::new();
    }
    if notes.len() > 20 {
        notes = notes.split_off(notes.len() - 20);
    }
    let mut out = String::from("\n\n[Targeted instructions from collaborators]\n");
    for n in notes {
        out.push_str(&format!("- {}\n", n.text));
    }
    out
}

pub fn command_from_message(
    text: String,
    model: Option<String>,
    thinking_level: Option<String>,
    approval_policy: Option<String>,
    to_slot: Option<String>,
    from_slot: Option<String>,
) -> crate::decide::Command {
    let to_slot = to_slot
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match to_slot {
        Some(to_slot) => crate::decide::Command::SendTargetedMessage {
            text,
            from_slot,
            to_slot: Some(to_slot),
        },
        None => crate::decide::Command::SendMessage {
            text,
            model,
            thinking_level,
            approval_policy,
        },
    }
}
