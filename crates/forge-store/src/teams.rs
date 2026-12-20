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

fn map_team_definition(row: &rusqlite::Row<'_>) -> rusqlite::Result<TeamDefinition> {
    Ok(TeamDefinition {
        id: row.get::<_, String>(0)?.into(),
        name: row.get(1)?,
        description: row.get(2)?,
        active_revision: row.get::<_, i64>(3)? as u64,
        status: parse_enum(&row.get::<_, String>(4)?, "team status", TeamDefinitionStatus::parse)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn map_agent_instance(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentInstance> {
    Ok(AgentInstance {
        id: row.get::<_, String>(0)?.into(),
        agent_id: row.get::<_, String>(1)?.into(),
        agent_revision: row.get::<_, i64>(2)? as u64,
        team_instance_id: row.get::<_, Option<String>>(3)?.map(TeamInstanceId::from),
        conversation_id: row.get::<_, Option<String>>(4)?.map(ConversationId::from),
        display_name: row.get(5)?,
        status: parse_enum(&row.get::<_, String>(6)?, "agent instance status", AgentInstanceStatus::parse)?,
        generation: row.get::<_, i64>(7)? as u64,
        current_assignment: row.get(8)?,
        session_id: row.get::<_, Option<String>>(9)?.map(SessionId::from),
        assignment_json: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn map_member_binding(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemberBinding> {
    Ok(MemberBinding {
        instance_id: row.get::<_, String>(0)?.into(),
        agent_id: row.get::<_, String>(1)?.into(),
        agent_revision: row.get::<_, i64>(2)? as u64,
        origin: parse_enum(&row.get::<_, String>(3)?, "membership origin", MembershipOrigin::parse)?,
        pinned: row.get::<_, i64>(4)? != 0,
        responsibility: row.get(5)?,
        joined_at: row.get(6)?,
    })
}

fn load_team_members(
    conn: &Connection,
    team_instance_id: &str,
    active_only: bool,
) -> rusqlite::Result<Vec<MemberBinding>> {
    let mut stmt = conn.prepare(
        "SELECT instance_id, agent_id, agent_revision, origin, pinned, responsibility, joined_at
         FROM team_members
         WHERE team_instance_id=?1 AND (?2=0 OR left_at IS NULL)
         ORDER BY joined_at, rowid",
    )?;
    let rows = stmt.query_map(params![team_instance_id, if active_only { 1 } else { 0 }], map_member_binding)?;
    rows.collect()
}

fn map_team_instance_base(row: &rusqlite::Row<'_>) -> rusqlite::Result<TeamInstance> {
    Ok(TeamInstance {
        id: row.get::<_, String>(0)?.into(),
        team_id: row.get::<_, Option<String>>(1)?.map(TeamId::from),
        team_revision: row.get::<_, Option<i64>>(2)?.map(|r| r as u64),
        conversation_id: row.get::<_, Option<String>>(3)?.map(ConversationId::from),
        project_id: row.get::<_, Option<String>>(4)?.map(ProjectId::from),
        status: parse_enum(&row.get::<_, String>(5)?, "team instance status", TeamStatus::parse)?,
        revision: row.get::<_, i64>(6)? as u64,
        members: Vec::new(),
        coordination: parse_enum(&row.get::<_, String>(7)?, "coordination mode", CoordinationMode::parse)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

const TEAM_INSTANCE_COLUMNS: &str =
    "id, team_id, team_revision, conversation_id, project_id, status, revision, coordination, created_at, updated_at";

impl Storage {
    pub fn insert_team_with_revision(
        &self,
        definition: &TeamDefinition,
        revision: &TeamRevision,
        definition_json: &str,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO team_definitions(id, name, description, active_revision, status, created_at, updated_at)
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
            "INSERT INTO team_revisions(team_id, revision, definition_json, content_hash, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                revision.team_id.as_str(),
                revision.revision as i64,
                definition_json,
                revision.content_hash,
                revision.created_at
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_team_definition(&self, id: &str) -> Result<Option<TeamDefinition>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, name, description, active_revision, status, created_at, updated_at
             FROM team_definitions WHERE id=?1",
            params![id],
            map_team_definition,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_team_definitions(&self, include_archived: bool) -> Result<Vec<TeamDefinition>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        let sql = if include_archived {
            "SELECT id, name, description, active_revision, status, created_at, updated_at
             FROM team_definitions ORDER BY created_at, id"
        } else {
            "SELECT id, name, description, active_revision, status, created_at, updated_at
             FROM team_definitions WHERE status != 'archived' ORDER BY created_at, id"
        };
        let mut stmt = conn.prepare(sql)?;
        let mapped = stmt.query_map([], map_team_definition)?;
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_team_revision(&self, team_id: &str, revision: u64) -> Result<Option<TeamRevision>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT definition_json, content_hash FROM team_revisions WHERE team_id=?1 AND revision=?2",
                params![team_id, revision as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((definition_json, content_hash)) = row else {
            return Ok(None);
        };
        let mut parsed: TeamRevision = serde_json::from_str(&definition_json)
            .map_err(|e| StorageError::InvalidValue(format!("team revision {team_id}@{revision}: {e}")))?;
        if parsed.content_hash.is_empty() {
            parsed.content_hash = content_hash;
        }
        Ok(Some(parsed))
    }

    pub fn list_team_revisions(&self, team_id: &str) -> Result<Vec<u64>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT revision FROM team_revisions WHERE team_id=?1 ORDER BY revision")?;
        let rows = stmt.query_map(params![team_id], |row| row.get::<_, i64>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().map(|r| r as u64).collect())
    }

    pub fn latest_team_revision_number(&self, team_id: &str) -> Result<u64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let max: Option<i64> = conn.query_row(
            "SELECT MAX(revision) FROM team_revisions WHERE team_id=?1",
            params![team_id],
            |row| row.get(0),
        )?;
        Ok(max.unwrap_or(0) as u64)
    }

    /// Insert an immutable team revision without activating it (evolution
    /// candidate).
    pub fn insert_team_revision_only(
        &self,
        revision: &TeamRevision,
        definition_json: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO team_revisions(team_id, revision, definition_json, content_hash, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                revision.team_id.as_str(),
                revision.revision as i64,
                definition_json,
                revision.content_hash,
                revision.created_at
            ],
        )?;
        Ok(())
    }

    pub fn insert_team_revision_and_activate(
        &self,
        revision: &TeamRevision,
        definition_json: &str,
        name: &str,
        description: &str,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO team_revisions(team_id, revision, definition_json, content_hash, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                revision.team_id.as_str(),
                revision.revision as i64,
                definition_json,
                revision.content_hash,
                revision.created_at
            ],
        )?;
        tx.execute(
            "UPDATE team_definitions SET name=?2, description=?3, active_revision=?4, updated_at=?5 WHERE id=?1",
            params![revision.team_id.as_str(), name, description, revision.revision as i64, updated_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_team_active_revision(
        &self,
        team_id: &str,
        revision: u64,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE team_definitions SET active_revision=?2, updated_at=?3 WHERE id=?1",
            params![team_id, revision as i64, updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn set_team_status(
        &self,
        team_id: &str,
        status: TeamDefinitionStatus,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE team_definitions SET status=?2, updated_at=?3 WHERE id=?1",
            params![team_id, status.as_str(), updated_at],
        )?;
        Ok(changed > 0)
    }

    /// Create a TeamInstance with its initial AgentInstances and memberships
    /// atomically. No Pi session is created here (sessions are lazy).
    pub fn create_team_instance(
        &self,
        instance: &TeamInstance,
        agent_instances: &[AgentInstance],
        members: &[MemberBinding],
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO team_instances(id, team_id, team_revision, conversation_id, project_id, status, revision, coordination, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                instance.id.as_str(),
                instance.team_id.as_ref().map(|t| t.as_str()),
                instance.team_revision.map(|r| r as i64),
                instance.conversation_id.as_ref().map(|c| c.as_str()),
                instance.project_id.as_ref().map(|p| p.as_str()),
                instance.status.as_str(),
                instance.revision as i64,
                instance.coordination.as_str(),
                instance.created_at,
                instance.updated_at
            ],
        )?;
        for agent in agent_instances {
            insert_agent_instance_tx(&tx, agent)?;
        }
        for member in members {
            tx.execute(
                "INSERT INTO team_members(team_instance_id, instance_id, agent_id, agent_revision, origin, pinned, responsibility, joined_at, left_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
                params![
                    instance.id.as_str(),
                    member.instance_id.as_str(),
                    member.agent_id.as_str(),
                    member.agent_revision as i64,
                    member.origin.as_str(),
                    if member.pinned { 1 } else { 0 },
                    member.responsibility,
                    member.joined_at
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_team_instance(&self, id: &str) -> Result<Option<TeamInstance>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut instance = conn
            .query_row(
                &format!("SELECT {TEAM_INSTANCE_COLUMNS} FROM team_instances WHERE id=?1"),
                params![id],
                map_team_instance_base,
            )
            .optional()?;
        if let Some(instance_ref) = instance.as_mut() {
            instance_ref.members = load_team_members(&conn, &instance_ref.id.0, true)?;
        }
        Ok(instance)
    }

    pub fn list_team_instances(&self, limit: usize) -> Result<Vec<TeamInstance>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {TEAM_INSTANCE_COLUMNS} FROM team_instances ORDER BY updated_at DESC, created_at DESC LIMIT ?1"
        ))?;
        let mapped = stmt.query_map(params![limit as i64], map_team_instance_base)?;
        let mut out = Vec::new();
        for row in mapped {
            let mut instance = row?;
            instance.members = load_team_members(&conn, &instance.id.0, true)?;
            out.push(instance);
        }
        Ok(out)
    }

    pub fn update_team_instance_status(
        &self,
        id: &str,
        status: TeamStatus,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE team_instances SET status=?2, revision=revision+1, updated_at=?3 WHERE id=?1",
            params![id, status.as_str(), updated_at],
        )?;
        Ok(changed > 0)
    }

    /// Add an AgentInstance and its Team membership in one transaction, bumping
    /// the TeamInstance membership revision.
    pub fn add_team_member_with_instance(
        &self,
        team_instance_id: &str,
        instance: &AgentInstance,
        member: &MemberBinding,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        insert_agent_instance_tx(&tx, instance)?;
        tx.execute(
            "INSERT INTO team_members(team_instance_id, instance_id, agent_id, agent_revision, origin, pinned, responsibility, joined_at, left_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
            params![
                team_instance_id,
                member.instance_id.as_str(),
                member.agent_id.as_str(),
                member.agent_revision as i64,
                member.origin.as_str(),
                if member.pinned { 1 } else { 0 },
                member.responsibility,
                member.joined_at
            ],
        )?;
        let changed = tx.execute(
            "UPDATE team_instances SET revision=revision+1, updated_at=?2 WHERE id=?1",
            params![team_instance_id, updated_at],
        )?;
        if changed == 0 {
            return Err(StorageError::InvalidValue(format!("team instance not found: {team_instance_id}")));
        }
        tx.commit()?;
        Ok(())
    }

    /// Mark a membership as left and update the AgentInstance status atomically.
    pub fn remove_team_member_with_status(
        &self,
        team_instance_id: &str,
        instance_id: &str,
        left_at: i64,
        new_status: AgentInstanceStatus,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "UPDATE team_members SET left_at=?3 WHERE team_instance_id=?1 AND instance_id=?2 AND left_at IS NULL",
            params![team_instance_id, instance_id, left_at],
        )?;
        if changed == 0 {
            return Err(StorageError::InvalidValue(format!(
                "active member not found: {instance_id} in {team_instance_id}"
            )));
        }
        tx.execute(
            "UPDATE agent_instances SET status=?2, current_assignment=NULL, updated_at=?3 WHERE id=?1",
            params![instance_id, new_status.as_str(), updated_at],
        )?;
        tx.execute(
            "UPDATE team_instances SET revision=revision+1, updated_at=?2 WHERE id=?1",
            params![team_instance_id, updated_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_team_members(
        &self,
        team_instance_id: &str,
        active_only: bool,
    ) -> Result<Vec<MemberBinding>, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(load_team_members(&conn, team_instance_id, active_only)?)
    }

    pub fn get_agent_instance(&self, id: &str) -> Result<Option<AgentInstance>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, agent_id, agent_revision, team_instance_id, conversation_id, display_name, status, generation, current_assignment, session_id, assignment_json, created_at, updated_at
             FROM agent_instances WHERE id=?1",
            params![id],
            map_agent_instance,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_agent_instances(&self, team_instance_id: &str) -> Result<Vec<AgentInstance>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, agent_id, agent_revision, team_instance_id, conversation_id, display_name, status, generation, current_assignment, session_id, assignment_json, created_at, updated_at
             FROM agent_instances WHERE team_instance_id=?1 ORDER BY created_at, rowid",
        )?;
        let mapped = stmt.query_map(params![team_instance_id], map_agent_instance)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn update_agent_instance_status(
        &self,
        id: &str,
        status: AgentInstanceStatus,
        current_assignment: Option<&str>,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE agent_instances SET status=?2, current_assignment=?3, updated_at=?4 WHERE id=?1",
            params![id, status.as_str(), current_assignment, updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn set_agent_instance_session(
        &self,
        id: &str,
        session_id: Option<&str>,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE agent_instances SET session_id=?2, updated_at=?3 WHERE id=?1",
            params![id, session_id, updated_at],
        )?;
        Ok(changed > 0)
    }
}

fn insert_agent_instance_tx(tx: &rusqlite::Transaction<'_>, agent: &AgentInstance) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO agent_instances(id, agent_id, agent_revision, team_instance_id, conversation_id, display_name, status, generation, current_assignment, session_id, assignment_json, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            agent.id.as_str(),
            agent.agent_id.as_str(),
            agent.agent_revision as i64,
            agent.team_instance_id.as_ref().map(|t| t.as_str()),
            agent.conversation_id.as_ref().map(|c| c.as_str()),
            agent.display_name,
            agent.status.as_str(),
            agent.generation as i64,
            agent.current_assignment,
            agent.session_id.as_ref().map(|s| s.as_str()),
            agent.assignment_json,
            agent.created_at,
            agent.updated_at
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_agent(storage: &Storage, id: &str) -> AgentDefinition {
        let now = now_millis();
        let agent_id = AgentId::from(id);
        let definition = AgentDefinition {
            id: agent_id.clone(),
            name: format!("Agent {id}"),
            description: String::new(),
            active_revision: 1,
            status: AgentDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let revision = AgentRevision {
            agent_id,
            revision: 1,
            identity: AgentIdentity { name: format!("Agent {id}"), ..Default::default() },
            instructions: "work".into(),
            instructions_source: None,
            capabilities: vec![],
            model_policy: ModelPolicy::default(),
            skills: SkillBinding::default(),
            tools: ToolRequirement::default(),
            knowledge: KnowledgeRequirement::default(),
            behavior: AgentBehavior::default(),
            collaboration: CollaborationPolicy::default(),
            context_policy: ContextPolicy::default(),
            evolution: EvolutionPolicy::default(),
            content_hash: format!("hash-{id}"),
            created_at: now,
            parent_revision: None,
            source: "test".into(),
        };
        let json = serde_json::to_string(&revision).unwrap();
        storage.insert_agent_with_revision(&definition, &revision, &json).unwrap();
        definition
    }

    #[test]
    fn team_template_instance_and_membership_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        create_agent(&storage, "rust");
        create_agent(&storage, "ui");
        let now = now_millis();
        let team_id = TeamId::from("game-team");
        let def = TeamDefinition {
            id: team_id.clone(),
            name: "Game Team".into(),
            description: "desc".into(),
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let revision = TeamRevision {
            team_id: team_id.clone(),
            revision: 1,
            identity: TeamIdentity { name: "Game Team".into(), version: "1.0.0".into(), description: "desc".into() },
            members: vec![
                TeamMemberDefinition { agent_id: AgentId::from("rust"), revision: None, responsibility: Some("core".into()), required: true },
                TeamMemberDefinition { agent_id: AgentId::from("ui"), revision: None, responsibility: Some("ui".into()), required: true },
            ],
            coordination: CoordinationMode::Adaptive,
            membership_policy: MembershipPolicy::default(),
            selection_policy: SelectionPolicy::default(),
            communication_policy: CommunicationPolicy::default(),
            execution_policy: TeamExecutionPolicy::default(),
            evolution_policy: EvolutionPolicy::default(),
            content_hash: "team-hash".into(),
            created_at: now,
        };
        let json = serde_json::to_string(&revision).unwrap();
        storage.insert_team_with_revision(&def, &revision, &json).unwrap();
        assert_eq!(storage.get_team_definition("game-team").unwrap().unwrap().active_revision, 1);
        assert_eq!(storage.get_team_revision("game-team", 1).unwrap().unwrap().members.len(), 2);

        let instance_id = TeamInstanceId::from("team-inst-1");
        let rust_instance = AgentInstance {
            id: AgentInstanceId::from("ai-rust"),
            agent_id: AgentId::from("rust"),
            agent_revision: 1,
            team_instance_id: Some(instance_id.clone()),
            conversation_id: None,
            display_name: "Agent rust".into(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let ui_instance = AgentInstance {
            id: AgentInstanceId::from("ai-ui"),
            agent_id: AgentId::from("ui"),
            agent_revision: 1,
            team_instance_id: Some(instance_id.clone()),
            conversation_id: None,
            display_name: "Agent ui".into(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let members = vec![
            MemberBinding { instance_id: AgentInstanceId::from("ai-rust"), agent_id: AgentId::from("rust"), agent_revision: 1, joined_at: now, origin: MembershipOrigin::TeamTemplate, pinned: false, responsibility: Some("core".into()) },
            MemberBinding { instance_id: AgentInstanceId::from("ai-ui"), agent_id: AgentId::from("ui"), agent_revision: 1, joined_at: now, origin: MembershipOrigin::TeamTemplate, pinned: false, responsibility: Some("ui".into()) },
        ];
        let instance = TeamInstance {
            id: instance_id.clone(),
            team_id: Some(team_id),
            team_revision: Some(1),
            conversation_id: None,
            project_id: None,
            status: TeamStatus::Active,
            revision: 1,
            members: vec![],
            coordination: CoordinationMode::Adaptive,
            created_at: now,
            updated_at: now,
        };
        storage.create_team_instance(&instance, &[rust_instance, ui_instance], &members).unwrap();
        let loaded = storage.get_team_instance("team-inst-1").unwrap().unwrap();
        assert_eq!(loaded.members.len(), 2);
        assert_eq!(storage.list_agent_instances("team-inst-1").unwrap().len(), 2);

        let new_agent_instance = AgentInstance {
            id: AgentInstanceId::from("ai-reviewer"),
            agent_id: AgentId::from("rust"),
            agent_revision: 1,
            team_instance_id: Some(instance_id.clone()),
            conversation_id: None,
            display_name: "Agent rust".into(),
            status: AgentInstanceStatus::Created,
            generation: 0,
            current_assignment: None,
            session_id: None,
            assignment_json: None,
            created_at: now,
            updated_at: now,
        };
        let new_member = MemberBinding {
            instance_id: AgentInstanceId::from("ai-reviewer"),
            agent_id: AgentId::from("rust"),
            agent_revision: 1,
            joined_at: now,
            origin: MembershipOrigin::UserSelected,
            pinned: false,
            responsibility: Some("review".into()),
        };
        storage.add_team_member_with_instance("team-inst-1", &new_agent_instance, &new_member, now).unwrap();
        assert_eq!(storage.get_team_instance("team-inst-1").unwrap().unwrap().members.len(), 3);
        assert_eq!(storage.get_team_instance("team-inst-1").unwrap().unwrap().revision, 2);

        storage
            .remove_team_member_with_status("team-inst-1", "ai-reviewer", now, AgentInstanceStatus::Disposed, now)
            .unwrap();
        assert_eq!(storage.get_team_instance("team-inst-1").unwrap().unwrap().members.len(), 2);
        assert_eq!(storage.list_team_members("team-inst-1", false).unwrap().len(), 3);
        assert_eq!(storage.get_agent_instance("ai-reviewer").unwrap().unwrap().status, AgentInstanceStatus::Disposed);
    }
}
