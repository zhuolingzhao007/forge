use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};

fn map_mailbox(row: &rusqlite::Row<'_>) -> rusqlite::Result<MailboxMessage> {
    let payload_json: String = row.get(5)?;
    let payload: AgentMessagePayload = serde_json::from_str(&payload_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid mailbox payload: {e}"),
            )),
        )
    })?;
    Ok(MailboxMessage {
        recipient_id: row.get(0)?,
        message_id: row.get(1)?,
        sequence: row.get::<_, i64>(2)? as u64,
        sender_id: row.get(3)?,
        priority: row.get(4)?,
        payload,
        delivery_status: row.get(6)?,
        created_at: row.get(7)?,
        consumed_at: row.get(8)?,
    })
}

fn parse_blackboard(row: &rusqlite::Row<'_>, team_instance_id: &str) -> rusqlite::Result<BlackboardEntry> {
    let kind_raw: String = row.get(3)?;
    let kind = BlackboardEntryKind::parse(&kind_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid blackboard kind: {kind_raw}"),
            )),
        )
    })?;
    let payload_json: String = row.get(4)?;
    let payload: serde_json::Value = serde_json::from_str(&payload_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })?;
    Ok(BlackboardEntry {
        team_instance_id: TeamInstanceId::from(team_instance_id),
        key: row.get(1)?,
        revision: row.get::<_, i64>(2)? as u64,
        kind,
        payload,
        author: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn parse_handoff_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredHandoff> {
    let id: String = row.get(0)?;
    let team_instance_id: String = row.get(1)?;
    let payload_json: String = row.get(2)?;
    let handoff: Handoff = serde_json::from_str(&payload_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid handoff payload: {e}"),
            )),
        )
    })?;
    Ok(StoredHandoff {
        id,
        team_instance_id: TeamInstanceId::from(team_instance_id),
        handoff,
    })
}

impl Storage {
    /// At-least-once, idempotent mailbox delivery: delivering the same
    /// `(recipient, message_id)` again returns the existing row without
    /// assigning a new sequence number.
    pub fn deliver_mailbox_message(
        &self,
        recipient_id: &str,
        message_id: &str,
        sender_id: &str,
        priority: i32,
        payload: &AgentMessagePayload,
    ) -> Result<MailboxMessage, StorageError> {
        let payload_json = serde_json::to_string(payload)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let existing = tx
            .query_row(
                "SELECT recipient_id, message_id, sequence, sender_id, priority, payload_json, delivery_status, created_at, consumed_at
                 FROM agent_mailbox WHERE recipient_id=?1 AND message_id=?2",
                params![recipient_id, message_id],
                map_mailbox,
            )
            .optional()?;
        if let Some(existing) = existing {
            tx.commit()?;
            return Ok(existing);
        }
        let sequence: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM agent_mailbox WHERE recipient_id=?1",
            params![recipient_id],
            |row| row.get(0),
        )?;
        let now = now_millis();
        if let Err(err) = tx.execute(
            "INSERT INTO agent_mailbox(recipient_id, message_id, sequence, sender_id, priority, payload_json, delivery_status, created_at, consumed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', ?7, NULL)",
            params![recipient_id, message_id, sequence, sender_id, priority, payload_json, now],
        ) {
            drop(tx);
            // A concurrent delivery of the same message id won the race.
            if let Some(existing) = conn
                .query_row(
                    "SELECT recipient_id, message_id, sequence, sender_id, priority, payload_json, delivery_status, created_at, consumed_at
                     FROM agent_mailbox WHERE recipient_id=?1 AND message_id=?2",
                    params![recipient_id, message_id],
                    map_mailbox,
                )
                .optional()?
            {
                return Ok(existing);
            }
            return Err(err.into());
        }
        tx.commit()?;
        Ok(MailboxMessage {
            recipient_id: recipient_id.to_string(),
            message_id: message_id.to_string(),
            sequence: sequence as u64,
            sender_id: sender_id.to_string(),
            priority,
            payload: payload.clone(),
            delivery_status: "queued".into(),
            created_at: now,
            consumed_at: None,
        })
    }

    pub fn get_mailbox_message(
        &self,
        recipient_id: &str,
        message_id: &str,
    ) -> Result<Option<MailboxMessage>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT recipient_id, message_id, sequence, sender_id, priority, payload_json, delivery_status, created_at, consumed_at
             FROM agent_mailbox WHERE recipient_id=?1 AND message_id=?2",
            params![recipient_id, message_id],
            map_mailbox,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_mailbox(
        &self,
        recipient_id: &str,
        include_consumed: bool,
        limit: usize,
    ) -> Result<Vec<MailboxMessage>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT recipient_id, message_id, sequence, sender_id, priority, payload_json, delivery_status, created_at, consumed_at
             FROM agent_mailbox WHERE recipient_id=?1 AND (?2=1 OR consumed_at IS NULL)
             ORDER BY sequence ASC LIMIT ?3",
        )?;
        let mapped = stmt.query_map(
            params![recipient_id, if include_consumed { 1 } else { 0 }, limit.max(1) as i64],
            map_mailbox,
        )?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_all_mailbox(&self, limit: usize) -> Result<Vec<MailboxMessage>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT recipient_id, message_id, sequence, sender_id, priority, payload_json, delivery_status, created_at, consumed_at
             FROM agent_mailbox ORDER BY created_at ASC, rowid ASC LIMIT ?1",
        )?;
        let mapped = stmt.query_map(params![limit.max(1) as i64], map_mailbox)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    /// Idempotent consumption: only the first call transitions the row.
    pub fn consume_mailbox_message(
        &self,
        recipient_id: &str,
        message_id: &str,
        consumed_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE agent_mailbox SET delivery_status='consumed', consumed_at=?3
             WHERE recipient_id=?1 AND message_id=?2 AND consumed_at IS NULL",
            params![recipient_id, message_id, consumed_at],
        )?;
        Ok(changed > 0)
    }

    pub fn put_blackboard_entry(
        &self,
        team_instance_id: &str,
        key: &str,
        kind: BlackboardEntryKind,
        payload: &serde_json::Value,
        author: Option<&str>,
    ) -> Result<BlackboardEntry, StorageError> {
        let payload_json = payload.to_string();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let revision: i64 = tx.query_row(
            "SELECT COALESCE(MAX(revision), 0) + 1 FROM blackboard_entries WHERE team_instance_id=?1 AND key=?2",
            params![team_instance_id, key],
            |row| row.get(0),
        )?;
        let now = now_millis();
        tx.execute(
            "INSERT INTO blackboard_entries(team_instance_id, key, revision, kind, payload_json, author, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![team_instance_id, key, revision, kind.as_str(), payload_json, author, now],
        )?;
        tx.commit()?;
        Ok(BlackboardEntry {
            team_instance_id: TeamInstanceId::from(team_instance_id),
            key: key.to_string(),
            revision: revision as u64,
            kind,
            payload: payload.clone(),
            author: author.map(|s| s.to_string()),
            created_at: now,
        })
    }

    pub fn get_blackboard_entry(
        &self,
        team_instance_id: &str,
        key: &str,
    ) -> Result<Option<BlackboardEntry>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT team_instance_id, key, revision, kind, payload_json, author, created_at
             FROM blackboard_entries WHERE team_instance_id=?1 AND key=?2
             ORDER BY revision DESC LIMIT 1",
            params![team_instance_id, key],
            |row| parse_blackboard(row, team_instance_id),
        )
        .optional()
        .map_err(Into::into)
    }

    /// Latest revision per key, optionally restricted to a key prefix.
    pub fn list_blackboard_entries(
        &self,
        team_instance_id: &str,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<BlackboardEntry>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT team_instance_id, key, revision, kind, payload_json, author, created_at
             FROM blackboard_entries
             WHERE team_instance_id=?1 AND (?2='' OR substr(key, 1, length(?2)) = ?2)
             ORDER BY key ASC, revision DESC",
        )?;
        let mapped = stmt.query_map(params![team_instance_id, prefix], |row| parse_blackboard(row, team_instance_id))?;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for row in mapped {
            let entry = row?;
            if seen.insert(entry.key.clone()) {
                out.push(entry);
                if out.len() >= limit.max(1) {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn insert_team_handoff(
        &self,
        team_instance_id: &str,
        handoff: &Handoff,
    ) -> Result<StoredHandoff, StorageError> {
        let id = uuid::Uuid::new_v4().to_string();
        let payload_json = serde_json::to_string(handoff)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO team_handoffs(id, team_instance_id, source_instance_id, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, team_instance_id, handoff.source_instance.as_str(), payload_json, handoff.created_at],
        )?;
        Ok(StoredHandoff {
            id,
            team_instance_id: TeamInstanceId::from(team_instance_id),
            handoff: handoff.clone(),
        })
    }

    pub fn latest_team_handoff(&self, team_instance_id: &str) -> Result<Option<StoredHandoff>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, team_instance_id, payload_json FROM team_handoffs
             WHERE team_instance_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
            params![team_instance_id],
            parse_handoff_row,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_team_handoffs(
        &self,
        team_instance_id: &str,
        limit: usize,
    ) -> Result<Vec<StoredHandoff>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, team_instance_id, payload_json FROM team_handoffs
             WHERE team_instance_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2",
        )?;
        let mapped = stmt.query_map(params![team_instance_id, limit.max(1) as i64], parse_handoff_row)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn team_instance(storage: &Storage) -> TeamInstance {
        let now = now_millis();
        let instance = TeamInstance {
            id: TeamInstanceId::new(),
            team_id: None,
            team_revision: None,
            conversation_id: None,
            project_id: None,
            status: TeamStatus::Active,
            revision: 1,
            members: vec![],
            coordination: CoordinationMode::Adaptive,
            created_at: now,
            updated_at: now,
        };
        storage.create_team_instance(&instance, &[], &[]).unwrap();
        instance
    }

    #[test]
    fn mailbox_delivery_is_idempotent_and_sequences_per_recipient() {
        let storage = Storage::open_in_memory().unwrap();
        let payload = AgentMessagePayload::Question {
            question_id: "q1".into(),
            subject: "api".into(),
            question: "does it exist?".into(),
            references: vec![],
            depth: 0,
        };
        let first = storage
            .deliver_mailbox_message("agent-b", "m1", "agent-a", 0, &payload)
            .unwrap();
        let duplicate = storage
            .deliver_mailbox_message("agent-b", "m1", "agent-a", 0, &payload)
            .unwrap();
        assert_eq!(first.sequence, 1);
        assert_eq!(duplicate.sequence, 1);
        let second = storage
            .deliver_mailbox_message(
                "agent-b",
                "m2",
                "agent-a",
                1,
                &AgentMessagePayload::DependencyReady { task_id: "t1".into() },
            )
            .unwrap();
        assert_eq!(second.sequence, 2);
        assert_eq!(storage.list_mailbox("agent-b", false, 10).unwrap().len(), 2);
        assert!(storage.consume_mailbox_message("agent-b", "m1", now_millis()).unwrap());
        assert!(!storage.consume_mailbox_message("agent-b", "m1", now_millis()).unwrap());
        assert_eq!(storage.list_mailbox("agent-b", false, 10).unwrap().len(), 1);
        assert_eq!(storage.list_mailbox("agent-b", true, 10).unwrap().len(), 2);
        assert_eq!(storage.get_mailbox_message("agent-b", "m1").unwrap().unwrap().delivery_status, "consumed");
    }

    #[test]
    fn blackboard_keeps_latest_revision_and_prefix_filter() {
        let storage = Storage::open_in_memory().unwrap();
        let instance = team_instance(&storage);
        let e1 = storage
            .put_blackboard_entry(instance.id.as_str(), "contract.api", BlackboardEntryKind::Contract, &json!({"v": 1}), Some("planner"))
            .unwrap();
        let e2 = storage
            .put_blackboard_entry(instance.id.as_str(), "contract.api", BlackboardEntryKind::Contract, &json!({"v": 2}), Some("planner"))
            .unwrap();
        storage
            .put_blackboard_entry(instance.id.as_str(), "fact.ui", BlackboardEntryKind::Fact, &json!({"ok": true}), None)
            .unwrap();
        assert_eq!(e1.revision, 1);
        assert_eq!(e2.revision, 2);
        let latest = storage.get_blackboard_entry(instance.id.as_str(), "contract.api").unwrap().unwrap();
        assert_eq!(latest.payload["v"], 2);
        let contracts = storage.list_blackboard_entries(instance.id.as_str(), "contract.", 10).unwrap();
        assert_eq!(contracts.len(), 1);
        assert_eq!(contracts[0].revision, 2);
        assert_eq!(storage.list_blackboard_entries(instance.id.as_str(), "", 10).unwrap().len(), 2);
    }

    #[test]
    fn structured_handoff_roundtrips() {
        let storage = Storage::open_in_memory().unwrap();
        let instance = team_instance(&storage);
        let handoff = Handoff {
            source_instance: AgentInstanceId::new(),
            objective: "finish UI".into(),
            completed_items: vec!["panel".into()],
            remaining_items: vec!["tests".into()],
            decisions: vec![],
            contracts: vec![],
            changes: vec!["src/ui.tsx".into()],
            evidence: vec![],
            diagnostics: vec![],
            unresolved_questions: vec![],
            workspace_snapshot: Some("snap".into()),
            created_at: now_millis(),
        };
        let stored = storage.insert_team_handoff(instance.id.as_str(), &handoff).unwrap();
        assert!(!stored.id.is_empty());
        let latest = storage.latest_team_handoff(instance.id.as_str()).unwrap().unwrap();
        assert_eq!(latest.handoff, handoff);
        assert_eq!(storage.list_team_handoffs(instance.id.as_str(), 5).unwrap().len(), 1);
    }
}
