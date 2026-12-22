use super::*;
use forge_domain::AgentMessagePayload;

impl ToolGateway {
    fn team_channel_context(&self) -> Result<(Arc<Storage>, String, String), ToolFailure> {
        let Some(storage) = &self.storage else {
            return Err(ToolFailure::new(
                "TEAM_UNAVAILABLE",
                "team tools require a storage-backed gateway",
            ));
        };
        let Some(channel) = &self.team_channel else {
            return Err(ToolFailure::new(
                "TEAM_UNAVAILABLE",
                "team tools are only available inside a team run",
            ));
        };
        let sender = self.team_sender.clone().unwrap_or_else(|| "worker".to_string());
        Ok((storage.clone(), channel.clone(), sender))
    }

    pub(crate) fn team_publish(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        #[derive(Deserialize)]
        struct PublishArgs {
            message: String,
            #[serde(default)]
            key: Option<String>,
            #[serde(default)]
            priority: Option<i32>,
        }
        let args: PublishArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("team_publish: {e}")))?;
        let text = args.message.trim();
        if text.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "team_publish requires a non-empty message"));
        }
        let bounded: String = text.chars().take(4000).collect();
        let (storage, channel, sender) = self.team_channel_context()?;
        let key = args.key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let message_id = format!("team-{}", uuid::Uuid::new_v4());
        let payload = AgentMessagePayload::Note { text: bounded, key: key.clone() };
        let message = storage
            .deliver_mailbox_message(&channel, &message_id, &sender, args.priority.unwrap_or(0), &payload)
            .map_err(|e| ToolFailure::new("STORE_ERROR", format!("team_publish: {e}")))?;
        Ok(ToolExecuteResult::text(
            json!({"published": true, "messageId": message.message_id, "sender": sender, "key": key}).to_string(),
            json!({"published": true, "messageId": message.message_id, "sequence": message.sequence}),
        ))
    }

    pub(crate) fn team_inbox(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        #[derive(Deserialize)]
        struct InboxArgs {
            #[serde(default)]
            limit: Option<u32>,
            #[serde(default)]
            include_consumed: bool,
        }
        let args: InboxArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("team_inbox: {e}")))?;
        let (storage, channel, sender) = self.team_channel_context()?;
        let limit = args.limit.unwrap_or(50).clamp(1, 200) as usize;
        let messages = storage
            .list_mailbox(&channel, args.include_consumed, limit)
            .map_err(|e| ToolFailure::new("STORE_ERROR", format!("team_inbox: {e}")))?;
        let items: Vec<Value> = messages
            .iter()
            .filter(|m| m.sender_id != sender)
            .map(|m| {
                json!({
                    "id": m.message_id,
                    "sender": m.sender_id,
                    "sequence": m.sequence,
                    "payload": m.payload.clone(),
                    "createdAt": m.created_at,
                })
            })
            .collect();
        let body = if items.is_empty() {
            "No team notes from other tasks yet.".to_string()
        } else {
            serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".to_string())
        };
        Ok(ToolExecuteResult::text(body, json!({"count": items.len()})))
    }
}
