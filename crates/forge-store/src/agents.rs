use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};

fn parse_agent_status(value: &str) -> rusqlite::Result<AgentDefinitionStatus> {
    AgentDefinitionStatus::parse(value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid agent status: {value}"),
            )),
        )
    })
}

fn map_agent_definition(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentDefinition> {
    Ok(AgentDefinition {
        id: row.get::<_, String>(0)?.into(),
        name: row.get(1)?,
        description: row.get(2)?,
        active_revision: row.get::<_, i64>(3)? as u64,
        status: parse_agent_status(&row.get::<_, String>(4)?)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

impl Storage {
    /// Insert a new agent definition and its first revision atomically.
    pub fn insert_agent_with_revision(
        &self,
        definition: &AgentDefinition,
        revision: &AgentRevision,
        manifest_json: &str,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO agent_definitions(id, name, description, active_revision, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                definition.id.as_str(),
                definition.name,
                definition.description,
                definition.active_revision as i64,
                definition.status.as_str(),
                definition.created_at,
                definition.updated_at
            ],
        )?;
        tx.execute(
            "INSERT INTO agent_revisions(agent_id, revision, manifest_json, content_hash, parent_revision, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                revision.agent_id.as_str(),
                revision.revision as i64,
                manifest_json,
                revision.content_hash,
                revision.parent_revision.map(|r| r as i64),
                revision.source,
                revision.created_at
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_agent_definition(&self, id: &str) -> Result<Option<AgentDefinition>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, name, description, active_revision, status, created_at, updated_at
             FROM agent_definitions WHERE id=?1",
            params![id],
            map_agent_definition,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_agent_definitions(&self, include_archived: bool) -> Result<Vec<AgentDefinition>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        let sql = if include_archived {
            "SELECT id, name, description, active_revision, status, created_at, updated_at
             FROM agent_definitions ORDER BY created_at, id"
        } else {
            "SELECT id, name, description, active_revision, status, created_at, updated_at
             FROM agent_definitions WHERE status != 'archived' ORDER BY created_at, id"
        };
        let mut stmt = conn.prepare(sql)?;
        let mapped = stmt.query_map([], map_agent_definition)?;
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_agent_revision(&self, agent_id: &str, revision: u64) -> Result<Option<AgentRevision>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT manifest_json, content_hash FROM agent_revisions WHERE agent_id=?1 AND revision=?2",
                params![agent_id, revision as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((manifest_json, content_hash)) = row else {
            return Ok(None);
        };
        let mut parsed: AgentRevision = serde_json::from_str(&manifest_json)
            .map_err(|e| StorageError::InvalidValue(format!("agent revision {agent_id}@{revision}: {e}")))?;
        if parsed.content_hash.is_empty() {
            parsed.content_hash = content_hash;
        }
        Ok(Some(parsed))
    }

    pub fn list_agent_revisions(&self, agent_id: &str) -> Result<Vec<u64>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT revision FROM agent_revisions WHERE agent_id=?1 ORDER BY revision",
        )?;
        let rows = stmt.query_map(params![agent_id], |row| row.get::<_, i64>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().map(|r| r as u64).collect())
    }

    pub fn latest_agent_revision_number(&self, agent_id: &str) -> Result<u64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let max: Option<i64> = conn.query_row(
            "SELECT MAX(revision) FROM agent_revisions WHERE agent_id=?1",
            params![agent_id],
            |row| row.get(0),
        )?;
        Ok(max.unwrap_or(0) as u64)
    }

    /// Insert an immutable revision without activating it (used for evolution
    /// candidates that must be evaluated before promotion).
    pub fn insert_agent_revision_only(
        &self,
        revision: &AgentRevision,
        manifest_json: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO agent_revisions(agent_id, revision, manifest_json, content_hash, parent_revision, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                revision.agent_id.as_str(),
                revision.revision as i64,
                manifest_json,
                revision.content_hash,
                revision.parent_revision.map(|r| r as i64),
                revision.source,
                revision.created_at
            ],
        )?;
        Ok(())
    }

    /// Append a new immutable revision and point the definition at it.
    pub fn insert_agent_revision_and_activate(
        &self,
        revision: &AgentRevision,
        manifest_json: &str,
        name: &str,
        description: &str,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO agent_revisions(agent_id, revision, manifest_json, content_hash, parent_revision, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                revision.agent_id.as_str(),
                revision.revision as i64,
                manifest_json,
                revision.content_hash,
                revision.parent_revision.map(|r| r as i64),
                revision.source,
                revision.created_at
            ],
        )?;
        tx.execute(
            "UPDATE agent_definitions SET name=?2, description=?3, active_revision=?4, updated_at=?5 WHERE id=?1",
            params![revision.agent_id.as_str(), name, description, revision.revision as i64, updated_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_agent_active_revision(
        &self,
        agent_id: &str,
        revision: u64,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE agent_definitions SET active_revision=?2, updated_at=?3 WHERE id=?1",
            params![agent_id, revision as i64, updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn set_agent_status(
        &self,
        agent_id: &str,
        status: AgentDefinitionStatus,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE agent_definitions SET status=?2, updated_at=?3 WHERE id=?1",
            params![agent_id, status.as_str(), updated_at],
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_agent(id: &str) -> (AgentDefinition, AgentRevision) {
        let now = now_millis();
        let agent_id = AgentId::from(id);
        let def = AgentDefinition {
            id: agent_id.clone(),
            name: "Test Agent".into(),
            description: "desc".into(),
            active_revision: 1,
            status: AgentDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let rev = AgentRevision {
            role_write: None, output_kind: None, thinking_level: None,
            agent_id,
            revision: 1,
            identity: AgentIdentity {
                name: "Test Agent".into(),
                version: "1.0.0".into(),
                description: "desc".into(),
                role: None,
                avatar: None,
            },
            instructions: "do work".into(),
            instructions_source: None,
            capabilities: vec![CapabilityBinding {
                capability: "engineering.implementation".into(),
                declared_level: Some(0.9),
                measured_level: None,
                confidence: 0.6,
                evaluation_count: 0,
                evidence: vec![],
            }],
            model_policy: ModelPolicy::default(),
            skills: SkillBinding::default(),
            tools: ToolRequirement::default(),
            knowledge: KnowledgeRequirement::default(),
            behavior: AgentBehavior::default(),
            collaboration: CollaborationPolicy::default(),
            context_policy: ContextPolicy::default(),
            evolution: EvolutionPolicy::default(),
            content_hash: "hash-1".into(),
            created_at: now,
            parent_revision: None,
            source: "test".into(),
        };
        (def, rev)
    }

    #[test]
    fn agent_definition_and_revision_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let (def, rev) = sample_agent("agent-1");
        let json = serde_json::to_string(&rev).unwrap();
        storage.insert_agent_with_revision(&def, &rev, &json).unwrap();
        let loaded = storage.get_agent_definition("agent-1").unwrap().unwrap();
        assert_eq!(loaded.name, "Test Agent");
        assert_eq!(loaded.active_revision, 1);
        let loaded_rev = storage.get_agent_revision("agent-1", 1).unwrap().unwrap();
        assert_eq!(loaded_rev.instructions, "do work");
        assert_eq!(loaded_rev.capabilities[0].capability, "engineering.implementation");
        assert_eq!(storage.list_agent_revisions("agent-1").unwrap(), vec![1]);
        assert!(storage.get_agent_revision("agent-1", 2).unwrap().is_none());
        assert_eq!(storage.list_agent_definitions(false).unwrap().len(), 1);
    }

    #[test]
    fn inserting_second_revision_activates_and_archive_hides_from_default_list() {
        let storage = Storage::open_in_memory().unwrap();
        let (def, rev) = sample_agent("agent-2");
        let json = serde_json::to_string(&rev).unwrap();
        storage.insert_agent_with_revision(&def, &rev, &json).unwrap();
        let now = now_millis();
        let mut rev2 = rev.clone();
        rev2.revision = 2;
        rev2.parent_revision = Some(1);
        rev2.instructions = "do better work".into();
        rev2.content_hash = "hash-2".into();
        rev2.created_at = now;
        let json2 = serde_json::to_string(&rev2).unwrap();
        storage
            .insert_agent_revision_and_activate(&rev2, &json2, "Test Agent", "desc", now)
            .unwrap();
        let loaded = storage.get_agent_definition("agent-2").unwrap().unwrap();
        assert_eq!(loaded.active_revision, 2);
        assert_eq!(storage.list_agent_revisions("agent-2").unwrap(), vec![1, 2]);
        assert!(storage.set_agent_active_revision("agent-2", 1, now).unwrap());
        assert_eq!(storage.get_agent_definition("agent-2").unwrap().unwrap().active_revision, 1);
        assert!(storage.set_agent_status("agent-2", AgentDefinitionStatus::Archived, now).unwrap());
        assert!(storage.list_agent_definitions(false).unwrap().is_empty());
        assert_eq!(storage.list_agent_definitions(true).unwrap().len(), 1);
    }
}
