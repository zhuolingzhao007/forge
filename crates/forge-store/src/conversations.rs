use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, Connection, OptionalExtension};

fn parse_enum<T>(value: &str, field: &str, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    parse(value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid {field}: {value}"),
            )),
        )
    })
}

fn parse_json<T: serde::de::DeserializeOwned>(value: &str, field: &str) -> rusqlite::Result<T> {
    serde_json::from_str(value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid {field}: {e}"),
            )),
        )
    })
}

fn map_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    let content_json: String = row.get(5)?;
    Ok(Message {
        id: row.get::<_, String>(0)?.into(),
        conversation_id: row.get::<_, String>(1)?.into(),
        sequence: row.get::<_, i64>(2)? as u64,
        sender_kind: parse_enum(&row.get::<_, String>(3)?, "sender_kind", SenderKind::parse)?,
        sender_id: row.get(4)?,
        parts: parse_json(&content_json, "message content")?,
        reply_to: row.get::<_, Option<String>>(6)?.map(MessageId::from),
        status: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn map_attachment(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: row.get::<_, String>(0)?.into(),
        artifact_id: row.get::<_, String>(1)?.into(),
        display_name: row.get(2)?,
        media_type: row.get(3)?,
        size_bytes: row.get::<_, i64>(4)? as u64,
        status: parse_enum(&row.get::<_, String>(5)?, "attachment_status", AttachmentStatus::parse)?,
        representations: parse_json(&row.get::<_, String>(6)?, "attachment representations")?,
        metadata: parse_json(&row.get::<_, String>(7)?, "attachment metadata")?,
        created_at: row.get(8)?,
    })
}

fn map_conversation(row: &rusqlite::Row<'_>) -> rusqlite::Result<Conversation> {
    let active_runs_json: String = row.get(6)?;
    Ok(Conversation {
        id: row.get::<_, String>(0)?.into(),
        project_id: row.get::<_, Option<String>>(1)?.map(ProjectId::from),
        title: row.get(2)?,
        mode: parse_enum(&row.get::<_, String>(3)?, "conversation mode", ConversationMode::parse)?,
        participants: Vec::new(),
        revision: row.get::<_, i64>(4)? as u64,
        last_message_seq: row.get::<_, i64>(5)? as u64,
        active_runs: parse_json(&active_runs_json, "active runs")?,
        active_team: row.get::<_, Option<String>>(7)?.map(TeamInstanceId::from),
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn load_participants(conn: &Connection, conversation_id: &str) -> rusqlite::Result<Vec<ConversationParticipant>> {
    let mut stmt = conn.prepare(
        "SELECT participant_id, role FROM conversation_participants WHERE conversation_id=?1 ORDER BY rowid",
    )?;
    let rows = stmt.query_map(params![conversation_id], |row| {
        Ok(ConversationParticipant { participant_id: row.get(0)?, role: row.get(1)? })
    })?;
    rows.collect()
}

impl Storage {
    pub fn insert_conversation(&self, conversation: &Conversation) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO conversations(id, project_id, title, mode, revision, last_message_seq, active_team, active_runs_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                conversation.id.as_str(),
                conversation.project_id.as_ref().map(|p| p.as_str()),
                conversation.title,
                conversation.mode.as_str(),
                conversation.revision as i64,
                conversation.last_message_seq as i64,
                conversation.active_team.as_ref().map(|t| t.as_str()),
                serde_json::to_string(&conversation.active_runs).map_err(|e| StorageError::InvalidValue(e.to_string()))?,
                conversation.created_at,
                conversation.updated_at
            ],
        )?;
        for participant in &conversation.participants {
            tx.execute(
                "INSERT OR REPLACE INTO conversation_participants(conversation_id, participant_id, role) VALUES (?1, ?2, ?3)",
                params![conversation.id.as_str(), participant.participant_id, participant.role],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_conversation(&self, id: &str) -> Result<Option<Conversation>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut conversation = conn
            .query_row(
                "SELECT id, project_id, title, mode, revision, last_message_seq, active_runs_json, active_team, created_at, updated_at
                 FROM conversations WHERE id=?1",
                params![id],
                map_conversation,
            )
            .optional()?;
        if let Some(c) = conversation.as_mut() {
            c.participants = load_participants(&conn, &c.id.0)?;
        }
        Ok(conversation)
    }

    pub fn list_conversations(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<Conversation>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, title, mode, revision, last_message_seq, active_runs_json, active_team, created_at, updated_at
                 FROM conversations WHERE project_id=?1 ORDER BY updated_at DESC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_conversation)?;
            for row in mapped {
                let mut c = row?;
                c.participants = load_participants(&conn, &c.id.0)?;
                out.push(c);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, title, mode, revision, last_message_seq, active_runs_json, active_team, created_at, updated_at
                 FROM conversations ORDER BY updated_at DESC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit as i64], map_conversation)?;
            for row in mapped {
                let mut c = row?;
                c.participants = load_participants(&conn, &c.id.0)?;
                out.push(c);
            }
        }
        Ok(out)
    }

    pub fn update_conversation_meta(&self, conversation: &Conversation) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let active_runs_json = serde_json::to_string(&conversation.active_runs)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE conversations
             SET title=?2, mode=?3, revision=?4, active_team=?5, active_runs_json=?6, updated_at=?7
             WHERE id=?1",
            params![
                conversation.id.as_str(),
                conversation.title,
                conversation.mode.as_str(),
                conversation.revision as i64,
                conversation.active_team.as_ref().map(|t| t.as_str()),
                active_runs_json,
                conversation.updated_at
            ],
        )?;
        Ok(changed > 0)
    }

    /// Append a message and bump the conversation sequence/revision in one
    /// transaction. Sequence numbers are gapless per conversation.
    pub fn append_message(
        &self,
        conversation_id: &str,
        sender_kind: SenderKind,
        sender_id: Option<&str>,
        parts: &[ContentPart],
        reply_to: Option<&str>,
        status: &str,
    ) -> Result<Message, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT last_message_seq FROM conversations WHERE id=?1",
                params![conversation_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(last_seq) = current else {
            return Err(StorageError::InvalidValue(format!("conversation not found: {conversation_id}")));
        };
        let sequence = (last_seq.max(0) as u64) + 1;
        let now = now_millis();
        let message = Message {
            id: MessageId::new(),
            conversation_id: ConversationId::from(conversation_id),
            sequence,
            sender_kind,
            sender_id: sender_id.map(|s| s.to_string()),
            parts: parts.to_vec(),
            reply_to: reply_to.map(MessageId::from),
            status: status.to_string(),
            created_at: now,
        };
        let content_json = serde_json::to_string(parts)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        tx.execute(
            "INSERT INTO messages(id, conversation_id, sequence, sender_kind, sender_id, content_json, reply_to, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                message.id.as_str(),
                conversation_id,
                sequence as i64,
                sender_kind.as_str(),
                message.sender_id,
                content_json,
                message.reply_to.as_ref().map(|r| r.as_str()),
                status,
                now
            ],
        )?;
        tx.execute(
            "UPDATE conversations SET last_message_seq=?2, revision=revision+1, updated_at=?3 WHERE id=?1",
            params![conversation_id, sequence as i64, now],
        )?;
        tx.commit()?;
        Ok(message)
    }

    pub fn get_message(&self, id: &str) -> Result<Option<Message>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, conversation_id, sequence, sender_kind, sender_id, content_json, reply_to, status, created_at
             FROM messages WHERE id=?1",
            params![id],
            map_message,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_messages(
        &self,
        conversation_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<Message>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, sequence, sender_kind, sender_id, content_json, reply_to, status, created_at
             FROM messages WHERE conversation_id=?1 AND sequence > ?2 ORDER BY sequence ASC LIMIT ?3",
        )?;
        let mapped = stmt.query_map(params![conversation_id, after_seq as i64, limit as i64], map_message)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_attachment(&self, attachment: &Attachment) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO attachments(id, artifact_id, display_name, media_type, size_bytes, status, representations_json, metadata_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                attachment.id.as_str(),
                attachment.artifact_id.as_str(),
                attachment.display_name,
                attachment.media_type,
                attachment.size_bytes as i64,
                attachment.status.as_str(),
                serde_json::to_string(&attachment.representations)
                    .map_err(|e| StorageError::InvalidValue(e.to_string()))?,
                attachment.metadata.to_string(),
                attachment.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get_attachment(&self, id: &str) -> Result<Option<Attachment>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, artifact_id, display_name, media_type, size_bytes, status, representations_json, metadata_json, created_at
             FROM attachments WHERE id=?1",
            params![id],
            map_attachment,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn link_message_attachment(&self, message_id: &str, attachment_id: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO message_attachments(message_id, attachment_id) VALUES (?1, ?2)",
            params![message_id, attachment_id],
        )?;
        Ok(())
    }

    pub fn list_message_attachments(&self, message_id: &str) -> Result<Vec<Attachment>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT a.id, a.artifact_id, a.display_name, a.media_type, a.size_bytes, a.status, a.representations_json, a.metadata_json, a.created_at
             FROM attachments a JOIN message_attachments ma ON ma.attachment_id = a.id
             WHERE ma.message_id=?1 ORDER BY ma.rowid",
        )?;
        let mapped = stmt.query_map(params![message_id], map_attachment)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_messages_and_attachments_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let now = now_millis();
        let conversation = Conversation {
            id: ConversationId::new(),
            project_id: None,
            title: "demo".into(),
            mode: ConversationMode::Chat,
            participants: vec![ConversationParticipant { participant_id: "user".into(), role: "owner".into() }],
            active_team: None,
            active_runs: vec![],
            revision: 1,
            last_message_seq: 0,
            created_at: now,
            updated_at: now,
        };
        storage.insert_conversation(&conversation).unwrap();
        let loaded = storage.get_conversation(conversation.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.title, "demo");
        assert_eq!(loaded.participants.len(), 1);

        let m1 = storage
            .append_message(conversation.id.as_str(), SenderKind::User, Some("user"), &[ContentPart::Text { text: "hi".into() }], None, "complete")
            .unwrap();
        let m2 = storage
            .append_message(conversation.id.as_str(), SenderKind::Agent, Some("agent-1"), &[ContentPart::Text { text: "hello".into() }], Some(m1.id.as_str()), "complete")
            .unwrap();
        assert_eq!((m1.sequence, m2.sequence), (1, 2));
        let history = storage.list_messages(conversation.id.as_str(), 0, 10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].reply_to, Some(m1.id.clone()));
        let after = storage.list_messages(conversation.id.as_str(), 1, 10).unwrap();
        assert_eq!(after.len(), 1);
        let updated = storage.get_conversation(conversation.id.as_str()).unwrap().unwrap();
        assert_eq!(updated.last_message_seq, 2);
        assert_eq!(updated.revision, 3);

        let attachment = Attachment {
            id: AttachmentId::new(),
            artifact_id: ArtifactId::new(),
            display_name: "notes.md".into(),
            media_type: "text/markdown".into(),
            size_bytes: 5,
            status: AttachmentStatus::Ready,
            representations: vec![AttachmentRepresentation {
                kind: "text".into(),
                text: Some("hello".into()),
                artifact_id: None,
                metadata: serde_json::json!({}),
                truncated: false,
            }],
            metadata: serde_json::json!({}),
            created_at: now,
        };
        storage.insert_attachment(&attachment).unwrap();
        storage.link_message_attachment(m1.id.as_str(), attachment.id.as_str()).unwrap();
        let linked = storage.list_message_attachments(m1.id.as_str()).unwrap();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].display_name, "notes.md");
    }
}
