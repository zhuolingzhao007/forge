use super::*;
use rusqlite::{params, OptionalExtension};

impl Storage {
    pub fn add_knowledge_dependency(&self, knowledge_id: &str, path: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO knowledge_dependencies(knowledge_id, dependency_path, created_at) VALUES (?1,?2,?3)",
            params![knowledge_id, path, now_millis()],
        )?;
        Ok(())
    }

    pub fn invalidate_knowledge_for_path(&self, path: &str) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO knowledge_invalidations(knowledge_id, path, created_at)\n             SELECT knowledge_id, ?1, ?2 FROM knowledge_dependencies WHERE dependency_path=?1",
            params![path, now_millis()],
        )?;
        Ok(changed)
    }

    pub fn clear_knowledge_invalidation(&self, knowledge_id: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM knowledge_invalidations WHERE knowledge_id=?1", params![knowledge_id])? > 0)
    }

    pub fn insert_knowledge(&self, item: &KnowledgeItem) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO knowledge_items(id, project_id, kind, title, content, source, created_at, updated_at, enabled, applied_count, last_applied_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET
                project_id=excluded.project_id, kind=excluded.kind, title=excluded.title, content=excluded.content,
                source=excluded.source, updated_at=excluded.updated_at, enabled=excluded.enabled,
                applied_count=excluded.applied_count, last_applied_at=excluded.last_applied_at",
            params![
                item.id, item.project_id, item.kind, item.title, item.content, item.source,
                item.created_at, item.updated_at, if item.enabled { 1 } else { 0 },
                item.applied_count as i64, item.last_applied_at
            ],
        )?;
        Ok(())
    }

    pub fn save_knowledge_by_title(
        &self,
        project_id: Option<&str>,
        kind: &str,
        title: &str,
        content: &str,
        source: Option<&str>,
    ) -> Result<KnowledgeItem, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!(
                "INSERT INTO knowledge_items({KNOWLEDGE_COLUMNS})
                 VALUES (
                    COALESCE((SELECT id FROM knowledge_items WHERE project_id IS ?2 AND title=?4
                              ORDER BY updated_at DESC, id LIMIT 1), ?1),
                    ?2,?3,?4,?5,?6,?7,?7,1,0,NULL
                 )
                 ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, content=excluded.content,
                    source=COALESCE(excluded.source, knowledge_items.source),
                    enabled=1, updated_at=excluded.updated_at
                 RETURNING {KNOWLEDGE_COLUMNS}"
            ),
            params![
                uuid::Uuid::new_v4().to_string(),
                project_id,
                kind,
                title,
                content,
                source,
                now_millis()
            ],
            map_knowledge,
        )
        .map_err(Into::into)
    }

    pub fn get_knowledge(&self, id: &str) -> Result<Option<KnowledgeItem>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {KNOWLEDGE_COLUMNS} FROM knowledge_items WHERE id=?1"),
            params![id],
            map_knowledge,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn update_knowledge_item(&self, item: &KnowledgeItem) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE knowledge_items
             SET project_id=?2, kind=?3, title=?4, content=?5, source=?6, enabled=?7, updated_at=?8
             WHERE id=?1",
            params![
                item.id, item.project_id, item.kind, item.title, item.content, item.source,
                if item.enabled { 1 } else { 0 }, item.updated_at
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_knowledge(&self, id: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute("DELETE FROM knowledge_items WHERE id=?1", params![id])?;
        Ok(changed > 0)
    }

    pub fn set_knowledge_enabled(&self, id: &str, enabled: bool, updated_at: i64) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE knowledge_items SET enabled=?2, updated_at=?3 WHERE id=?1",
            params![id, if enabled { 1 } else { 0 }, updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn mark_knowledge_applied(&self, id: &str, at: i64) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE knowledge_items SET applied_count = applied_count + 1, last_applied_at=?2 WHERE id=?1",
            params![id, at],
        )?;
        Ok(changed > 0)
    }

    pub fn list_knowledge(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<KnowledgeItem>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(&format!(
                "SELECT {KNOWLEDGE_COLUMNS} FROM knowledge_items
                 WHERE project_id=?1 OR project_id IS NULL ORDER BY updated_at DESC LIMIT ?2"
            ))?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_knowledge)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(&format!(
                "SELECT {KNOWLEDGE_COLUMNS} FROM knowledge_items
                 ORDER BY updated_at DESC LIMIT ?1"
            ))?;
            let mapped = stmt.query_map(params![limit as i64], map_knowledge)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }

    /// Knowledge items that should be injected into prompts: enabled only,
    /// project-scoped rows plus global (`project_id IS NULL`) ones.
    pub fn list_enabled_knowledge(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<KnowledgeItem>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(&format!(
                "SELECT {KNOWLEDGE_COLUMNS} FROM knowledge_items
                 WHERE enabled=1 AND (project_id=?1 OR project_id IS NULL) ORDER BY updated_at DESC LIMIT ?2"
            ))?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_knowledge)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(&format!(
                "SELECT {KNOWLEDGE_COLUMNS} FROM knowledge_items
                 WHERE enabled=1 ORDER BY updated_at DESC LIMIT ?1"
            ))?;
            let mapped = stmt.query_map(params![limit as i64], map_knowledge)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }

    pub fn insert_experience(&self, exp: &Experience) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO experiences(id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at, policy, facets_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                exp.id, exp.title, exp.rule, exp.scope_json, exp.status.as_str(), exp.evidence_json,
                exp.occurrences as i64, exp.confidence as f64, exp.created_at, exp.last_applied_at,
                exp.policy, exp.facets_json
            ],
        )?;
        Ok(())
    }

    pub fn find_experience_by_title(&self, title: &str) -> Result<Option<Experience>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {EXPERIENCE_COLUMNS} FROM experiences WHERE title=?1"),
            params![title],
            map_experience,
        ).optional().map_err(Into::into)
    }

    pub fn bump_experience(&self, id: &str, evidence_json: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE experiences SET occurrences = occurrences + 1, evidence_json = ?2 WHERE id = ?1",
            params![id, evidence_json],
        )?;
        Ok(())
    }

    pub fn get_experience(&self, id: &str) -> Result<Option<Experience>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {EXPERIENCE_COLUMNS} FROM experiences WHERE id=?1"),
            params![id],
            map_experience,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn mark_experience_applied(&self, id: &str, at: i64) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET last_applied_at=?2 WHERE id=?1",
            params![id, at],
        )?;
        Ok(changed > 0)
    }

    pub fn update_experience_feedback(&self, id: &str, status: ExperienceStatus, confidence: f32) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET status=?2, confidence=?3 WHERE id=?1",
            params![id, status.as_str(), confidence as f64],
        )?;
        Ok(changed > 0)
    }

    pub fn set_experience_status(&self, id: &str, status: ExperienceStatus) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET status=?2 WHERE id=?1",
            params![id, status.as_str()],
        )?;
        Ok(changed > 0)
    }

    pub fn list_experiences(&self, status: Option<ExperienceStatus>, limit: usize) -> Result<Vec<Experience>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(status) = status {
            let mut stmt = conn.prepare(
                &format!("SELECT {EXPERIENCE_COLUMNS} FROM experiences WHERE status=?1 ORDER BY confidence DESC, occurrences DESC LIMIT ?2"),
            )?;
            let mapped = stmt.query_map(params![status.as_str(), limit as i64], map_experience)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(
                &format!("SELECT {EXPERIENCE_COLUMNS} FROM experiences ORDER BY confidence DESC, occurrences DESC LIMIT ?1"),
            )?;
            let mapped = stmt.query_map(params![limit as i64], map_experience)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }

    pub fn set_experience_policy(&self, id: &str, policy: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET policy=?2 WHERE id=?1",
            params![id, policy],
        )?;
        Ok(changed > 0)
    }

    pub fn set_experience_facets(&self, id: &str, facets_json: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE experiences SET facets_json=?2 WHERE id=?1",
            params![id, facets_json],
        )?;
        Ok(changed > 0)
    }

    pub fn insert_playbook_revision(&self, revision: &PlaybookRevision) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO memory_playbooks(id, project_id, revision, content, source_ids_json, created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                revision.id,
                revision.project_id,
                revision.revision as i64,
                revision.content,
                revision.source_ids_json,
                revision.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get_playbook_revision(&self, project_id: &str, revision: u64) -> Result<Option<PlaybookRevision>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, revision, content, source_ids_json, created_at FROM memory_playbooks
             WHERE project_id=?1 AND revision=?2",
            params![project_id, revision as i64],
            map_playbook,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn latest_playbook_revision(&self, project_id: &str) -> Result<Option<PlaybookRevision>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, revision, content, source_ids_json, created_at FROM memory_playbooks
             WHERE project_id=?1 ORDER BY revision DESC LIMIT 1",
            params![project_id],
            map_playbook,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn insert_measurement(&self, m: &Measurement) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO measurements(id, project_id, key, value, unit, revision, measured_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![m.id, m.project_id, m.key, m.value, m.unit, m.revision, m.measured_at],
        )?;
        Ok(())
    }

    pub fn list_measurements(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<Measurement>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, key, value, unit, revision, measured_at FROM measurements WHERE project_id=?1 ORDER BY measured_at DESC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![pid, limit as i64], map_measurement)?;
            for r in mapped { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, key, value, unit, revision, measured_at FROM measurements ORDER BY measured_at DESC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit as i64], map_measurement)?;
            for r in mapped { rows.push(r?); }
        }
        Ok(rows)
    }
}

const KNOWLEDGE_COLUMNS: &str = "id, project_id, kind, title, content, source, created_at, updated_at, enabled, applied_count, last_applied_at";

fn map_knowledge(row: &rusqlite::Row<'_>) -> rusqlite::Result<KnowledgeItem> {
    Ok(KnowledgeItem {
        id: row.get(0)?,
        project_id: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        content: row.get(4)?,
        source: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        enabled: row.get::<_, i64>(8)? != 0,
        applied_count: row.get::<_, i64>(9)? as u32,
        last_applied_at: row.get(10)?,
    })
}

const EXPERIENCE_COLUMNS: &str =
    "id, title, rule, scope_json, status, evidence_json, occurrences, confidence, created_at, last_applied_at, policy, facets_json";

fn map_experience(row: &rusqlite::Row<'_>) -> rusqlite::Result<Experience> {
    let status_raw: String = row.get(4)?;
    let status = ExperienceStatus::parse(&status_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid experience status: {status_raw}"))),
        )
    })?;
    Ok(Experience {
        id: row.get(0)?,
        title: row.get(1)?,
        rule: row.get(2)?,
        scope_json: row.get(3)?,
        status,
        evidence_json: row.get(5)?,
        occurrences: row.get::<_, i64>(6)? as u32,
        confidence: row.get::<_, f64>(7)? as f32,
        created_at: row.get(8)?,
        last_applied_at: row.get(9)?,
        policy: row.get(10)?,
        facets_json: row.get(11)?,
    })
}

fn map_playbook(row: &rusqlite::Row<'_>) -> rusqlite::Result<PlaybookRevision> {
    Ok(PlaybookRevision {
        id: row.get(0)?,
        project_id: row.get(1)?,
        revision: row.get::<_, i64>(2)? as u64,
        content: row.get(3)?,
        source_ids_json: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn map_measurement(row: &rusqlite::Row<'_>) -> rusqlite::Result<Measurement> {
    Ok(Measurement {
        id: row.get(0)?,
        project_id: row.get(1)?,
        key: row.get(2)?,
        value: row.get(3)?,
        unit: row.get(4)?,
        revision: row.get(5)?,
        measured_at: row.get(6)?,
    })
}

