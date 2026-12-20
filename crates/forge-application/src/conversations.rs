use crate::attachments::{describe_attachment, AttachmentService};
use forge_domain::*;
use forge_store::Storage;
use std::path::Path;
use std::sync::Arc;

/// Long-lived conversation service (Forge 2.0 Batch 02). A Conversation is the
/// user-facing thread; Pi sessions remain the per-agent model context and are
/// linked indirectly through runs/messages.
#[derive(Clone)]
pub struct ConversationService {
    storage: Arc<Storage>,
    attachments: AttachmentService,
}

impl ConversationService {
    pub fn new(storage: Arc<Storage>, data_dir: impl AsRef<Path>) -> Self {
        let attachments = AttachmentService::new(storage.clone(), data_dir);
        Self { storage, attachments }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn attachments(&self) -> &AttachmentService {
        &self.attachments
    }

    pub fn create_conversation(
        &self,
        project_id: Option<ProjectId>,
        title: Option<&str>,
        mode: ConversationMode,
    ) -> Result<Conversation, ForgeError> {
        let now = now_millis();
        let conversation = Conversation {
            id: ConversationId::new(),
            project_id,
            title: title
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "New conversation".into()),
            mode,
            participants: vec![ConversationParticipant {
                participant_id: "user".into(),
                role: "owner".into(),
            }],
            active_team: None,
            active_runs: vec![],
            revision: 1,
            last_message_seq: 0,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_conversation(&conversation)?;
        Ok(conversation)
    }

    pub fn list_conversations(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Conversation>, ForgeError> {
        Ok(self.storage.list_conversations(project_id, limit.max(1))?)
    }

    pub fn get_conversation(&self, id: &str) -> Result<Conversation, ForgeError> {
        self.storage
            .get_conversation(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("conversation not found: {id}")))
    }

    pub fn set_title(&self, id: &str, title: &str) -> Result<Conversation, ForgeError> {
        let mut conversation = self.get_conversation(id)?;
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(ForgeError::InvalidInput("conversation title cannot be empty".into()));
        }
        conversation.title = trimmed.to_string();
        conversation.revision += 1;
        conversation.updated_at = now_millis();
        self.storage.update_conversation_meta(&conversation)?;
        Ok(conversation)
    }

    pub fn link_team(&self, id: &str, team_instance: Option<&TeamInstanceId>) -> Result<Conversation, ForgeError> {
        let mut conversation = self.get_conversation(id)?;
        conversation.active_team = team_instance.cloned();
        conversation.revision += 1;
        conversation.updated_at = now_millis();
        self.storage.update_conversation_meta(&conversation)?;
        Ok(conversation)
    }

    pub fn link_run(&self, id: &str, run_id: &RunId) -> Result<Conversation, ForgeError> {
        let mut conversation = self.get_conversation(id)?;
        if !conversation.active_runs.iter().any(|r| r == run_id) {
            conversation.active_runs.push(run_id.clone());
        }
        conversation.revision += 1;
        conversation.updated_at = now_millis();
        self.storage.update_conversation_meta(&conversation)?;
        Ok(conversation)
    }

    pub fn import_attachment(
        &self,
        path: impl AsRef<Path>,
        display_name: Option<&str>,
    ) -> Result<Attachment, ForgeError> {
        self.attachments.import_file(path, display_name)
    }

    pub fn import_attachment_bytes(
        &self,
        display_name: &str,
        bytes: &[u8],
        media_type: Option<&str>,
    ) -> Result<Attachment, ForgeError> {
        self.attachments.import_bytes(display_name, bytes, media_type)
    }

    pub fn attachment_bytes(&self, attachment: &Attachment) -> Result<Vec<u8>, ForgeError> {
        self.attachments.read_bytes(attachment)
    }

    /// Append a message with an explicit set of content parts. Attachment parts
    /// must reference existing attachments; they are linked for history replay.
    pub fn append_message(
        &self,
        conversation_id: &str,
        sender_kind: SenderKind,
        sender_id: Option<&str>,
        parts: Vec<ContentPart>,
        reply_to: Option<&str>,
        status: &str,
    ) -> Result<Message, ForgeError> {
        if parts.is_empty() {
            return Err(ForgeError::InvalidInput("message has no content".into()));
        }
        let _ = self.get_conversation(conversation_id)?;
        let mut attachment_ids = Vec::new();
        for part in &parts {
            match part {
                ContentPart::Image { attachment_id } | ContentPart::File { attachment_id } => {
                    self.storage
                        .get_attachment(attachment_id.as_str())?
                        .ok_or_else(|| ForgeError::InvalidInput(format!("attachment not found: {attachment_id}")))?;
                    attachment_ids.push(attachment_id.clone());
                }
                _ => {}
            }
        }
        let message = self
            .storage
            .append_message(conversation_id, sender_kind, sender_id, &parts, reply_to, status)?;
        for attachment_id in attachment_ids {
            self.storage.link_message_attachment(message.id.as_str(), attachment_id.as_str())?;
        }
        Ok(message)
    }

    /// Convenience: append a message combining text and ordered attachment ids.
    pub fn send_message(
        &self,
        conversation_id: &str,
        sender_kind: SenderKind,
        sender_id: Option<&str>,
        text: &str,
        attachment_ids: &[AttachmentId],
        reply_to: Option<&str>,
    ) -> Result<Message, ForgeError> {
        let mut parts = Vec::new();
        if !text.is_empty() {
            parts.push(ContentPart::Text { text: text.to_string() });
        }
        for id in attachment_ids {
            let attachment = self
                .storage
                .get_attachment(id.as_str())?
                .ok_or_else(|| ForgeError::InvalidInput(format!("attachment not found: {id}")))?;
            if attachment.is_image() {
                parts.push(ContentPart::Image { attachment_id: id.clone() });
            } else {
                parts.push(ContentPart::File { attachment_id: id.clone() });
            }
        }
        self.append_message(conversation_id, sender_kind, sender_id, parts, reply_to, "complete")
    }

    pub fn messages(
        &self,
        conversation_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<Message>, ForgeError> {
        Ok(self.storage.list_messages(conversation_id, after_seq, limit.max(1))?)
    }

    pub fn message_attachments(&self, message_id: &str) -> Result<Vec<Attachment>, ForgeError> {
        Ok(self.storage.list_message_attachments(message_id)?)
    }

    pub fn history(
        &self,
        conversation_id: &str,
        limit: usize,
    ) -> Result<Vec<MessageWithAttachments>, ForgeError> {
        let messages = self.messages(conversation_id, 0, limit)?;
        let mut out = Vec::with_capacity(messages.len());
        for message in messages {
            let attachments = self.message_attachments(message.id.as_str())?;
            out.push(MessageWithAttachments { message, attachments });
        }
        Ok(out)
    }

    /// Render recent conversation history for a model prompt, keeping the tail
    /// within `max_chars` characters. Binary/unsupported attachments are named
    /// but never expanded.
    pub fn context_text(&self, conversation_id: &str, max_chars: usize) -> Result<String, ForgeError> {
        let history = self.history(conversation_id, 200)?;
        let mut blocks = Vec::new();
        for entry in history {
            let sender = match entry.message.sender_kind {
                SenderKind::User => "User".to_string(),
                SenderKind::Agent => {
                    let who = entry.message.sender_id.clone().unwrap_or_else(|| "agent".into());
                    format!("Agent({who})")
                }
                SenderKind::System => "System".to_string(),
                SenderKind::Team => "Team".to_string(),
            };
            let mut lines = Vec::new();
            for part in &entry.message.parts {
                match part {
                    ContentPart::Text { text } => lines.push(text.clone()),
                    ContentPart::Image { attachment_id } | ContentPart::File { attachment_id } => {
                        if let Some(att) = entry.attachments.iter().find(|a| &a.id == attachment_id) {
                            lines.push(describe_attachment(att));
                        } else if let Some(att) = self.storage.get_attachment(attachment_id.as_str())? {
                            lines.push(describe_attachment(&att));
                        }
                    }
                    ContentPart::WorkspaceFile { path, .. } => lines.push(format!("[workspace file {path}]")),
                    ContentPart::CodeSelection { path, start_line, end_line } => {
                        lines.push(format!("[selection {path}:{start_line}-{end_line}]"))
                    }
                    ContentPart::Screenshot { artifact_id } => lines.push(format!("[screenshot artifact {artifact_id}]")),
                    ContentPart::Diff { change_set_id } => lines.push(format!("[diff {change_set_id}]")),
                    ContentPart::Diagnostic { diagnostic_id } => lines.push(format!("[diagnostic {diagnostic_id}]")),
                    ContentPart::TaskReference { task_id } => lines.push(format!("[task {task_id}]")),
                }
            }
            if !lines.is_empty() {
                blocks.push(format!("{sender}: {}", lines.join("\n")));
            }
        }
        let joined = blocks.join("\n\n");
        if joined.chars().count() <= max_chars {
            return Ok(joined);
        }
        let omitted = "... (earlier conversation omitted)\n";
        let budget = max_chars.saturating_sub(omitted.chars().count());
        let count = joined.chars().count();
        let tail: String = joined.chars().skip(count - budget).collect();
        Ok(format!("{omitted}{tail}"))
    }

    /// Image attachments from the trailing user turn (newest first,
    /// deduplicated), used to pass actual multimodal input to the runtime
    /// alongside prompt context. Scanning stops at the last agent message so
    /// old images are not resent on every follow-up request.
    pub fn recent_image_attachments(
        &self,
        conversation_id: &str,
        limit: usize,
    ) -> Result<Vec<Attachment>, ForgeError> {
        let history = self.history(conversation_id, 200)?;
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for entry in history.into_iter().rev() {
            if entry.message.sender_kind == SenderKind::Agent {
                break;
            }
            for part in &entry.message.parts {
                let ContentPart::Image { attachment_id } = part else { continue };
                if !seen.insert(attachment_id.clone()) {
                    continue;
                }
                if let Some(att) = entry.attachments.iter().find(|a| &a.id == attachment_id) {
                    if att.is_image() {
                        out.push(att.clone());
                    }
                }
                if out.len() >= limit {
                    return Ok(out);
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-conv-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn conversation_persists_messages_and_attachment_text_across_reopen() {
        let dir = temp_dir("persist");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = ConversationService::new(storage, &dir);
        let conversation = service
            .create_conversation(None, Some("Requirements"), ConversationMode::Agent)
            .unwrap();
        let note_path = dir.join("requirements.md");
        std::fs::write(&note_path, "Must support offline mode.").unwrap();
        let attachment = service.import_attachment(&note_path, None).unwrap();
        service
            .send_message(
                conversation.id.as_str(),
                SenderKind::User,
                None,
                "Please implement this.",
                &[attachment.id.clone()],
                None,
            )
            .unwrap();
        service
            .append_message(
                conversation.id.as_str(),
                SenderKind::Agent,
                Some("builtin:general"),
                vec![ContentPart::Text { text: "On it.".into() }],
                None,
                "complete",
            )
            .unwrap();

        let context = service.context_text(conversation.id.as_str(), 4000).unwrap();
        assert!(context.contains("User: Please implement this."));
        assert!(context.contains("offline mode"));
        assert!(context.contains("Agent(builtin:general): On it."));

        drop(service);
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let reopened = ConversationService::new(storage, &dir);
        let loaded = reopened.get_conversation(conversation.id.as_str()).unwrap();
        assert_eq!(loaded.last_message_seq, 2);
        let history = reopened.history(conversation.id.as_str(), 10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].attachments.len(), 1);
        assert_eq!(reopened.attachment_bytes(&history[0].attachments[0]).unwrap(), b"Must support offline mode.");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn context_text_keeps_tail_and_marks_truncation() {
        let dir = temp_dir("ctx");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = ConversationService::new(storage, &dir);
        let conversation = service
            .create_conversation(None, Some("Long"), ConversationMode::Chat)
            .unwrap();
        for i in 0..10 {
            service
                .append_message(
                    conversation.id.as_str(),
                    SenderKind::User,
                    None,
                    vec![ContentPart::Text { text: format!("message-{i} {}", "x".repeat(60)) }],
                    None,
                    "complete",
                )
                .unwrap();
        }
        let context = service.context_text(conversation.id.as_str(), 200).unwrap();
        assert!(context.starts_with("... (earlier conversation omitted)"));
        assert!(context.contains("message-9"));
        assert!(context.chars().count() <= 200);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recent_images_are_returned_newest_first() {
        let dir = temp_dir("images");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = ConversationService::new(storage, &dir);
        let conversation = service.create_conversation(None, None, ConversationMode::Agent).unwrap();
        let img = service
            .import_attachment_bytes("a.png", &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some("image/png"))
            .unwrap();
        service
            .send_message(conversation.id.as_str(), SenderKind::User, None, "look", &[img.id.clone()], None)
            .unwrap();
        let images = service.recent_image_attachments(conversation.id.as_str(), 4).unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].display_name, "a.png");
        // once an agent has replied, the old image belongs to history and is not re-sent
        service
            .append_message(
                conversation.id.as_str(),
                SenderKind::Agent,
                Some("assistant"),
                vec![ContentPart::Text { text: "seen it".into() }],
                None,
                "complete",
            )
            .unwrap();
        assert!(service.recent_image_attachments(conversation.id.as_str(), 4).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
