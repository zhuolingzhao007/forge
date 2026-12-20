use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CasObjectRecord {
    pub content_id: ContentId,
    pub object_kind: String,
    pub size_bytes: u64,
    pub storage_kind: String,
    pub created_at: i64,
    pub last_accessed_at: Option<i64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CasReferenceRecord {
    pub owner_kind: String,
    pub owner_id: String,
    pub content_id: ContentId,
    pub created_at: i64,
}

fn parse_content_id(value: String) -> rusqlite::Result<ContentId> {
    ContentId::parse_hex(&value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid content id: {value}"),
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

fn map_cas_object(row: &rusqlite::Row<'_>) -> rusqlite::Result<CasObjectRecord> {
    Ok(CasObjectRecord {
        content_id: parse_content_id(row.get(0)?)?,
        object_kind: row.get(1)?,
        size_bytes: row.get::<_, i64>(2)? as u64,
        storage_kind: row.get(3)?,
        created_at: row.get(4)?,
        last_accessed_at: row.get(5)?,
    })
}

fn map_snapshot(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectSnapshot> {
    let source_kind: String = row.get(4)?;
    let source = SnapshotSource::parse(&source_kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid snapshot source: {source_kind}"),
            )),
        )
    })?;
    let git_json: String = row.get(5)?;
    let metadata_json: String = row.get(6)?;
    Ok(ProjectSnapshot {
        id: row.get::<_, String>(0)?.into(),
        project_id: row.get::<_, String>(1)?.into(),
        root_tree: parse_content_id(row.get(2)?)?,
        parent: row.get::<_, Option<String>>(3)?.map(SnapshotId::from),
        source,
        git: parse_json(&git_json, "snapshot git baseline")?,
        metadata: parse_json(&metadata_json, "snapshot metadata")?,
        created_at: row.get(7)?,
    })
}

fn map_observation(row: &rusqlite::Row<'_>) -> rusqlite::Result<Observation> {
    let kind_raw: String = row.get(6)?;
    let kind = ObservationKind::parse(&kind_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid observation kind: {kind_raw}"),
            )),
        )
    })?;
    let fingerprint_raw: String = row.get(7)?;
    let fingerprint = parse_content_id(fingerprint_raw)?;
    let subject_json: String = row.get(8)?;
    let context_json: String = row.get(9)?;
    let metrics_json: String = row.get(10)?;
    let evidence_json: String = row.get(11)?;
    let severity_raw: i64 = row.get(12)?;
    let severity = ObservationSeverity::parse_i64(severity_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Integer,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid observation severity: {severity_raw}"),
            )),
        )
    })?;
    Ok(Observation {
        id: row.get::<_, String>(0)?.into(),
        run_id: row.get::<_, String>(1)?.into(),
        task_id: row.get::<_, Option<String>>(2)?.map(TaskId::from),
        attempt_id: row.get::<_, Option<String>>(3)?.map(AttemptId::from),
        agent_instance_id: row.get::<_, Option<String>>(4)?.map(AgentInstanceId::from),
        agent_genome: row.get(5)?,
        kind,
        fingerprint,
        subject: parse_json(&subject_json, "observation subject")?,
        context: parse_json(&context_json, "observation context")?,
        metrics: parse_json(&metrics_json, "observation metrics")?,
        evidence: parse_json(&evidence_json, "observation evidence")?,
        severity,
        created_at: row.get(13)?,
    })
}

impl Storage {
    /// Register a content-addressed object if it is not known yet. Returns true
    /// when a new row was inserted.
    pub fn ensure_cas_object(
        &self,
        content_id: &ContentId,
        object_kind: &str,
        size_bytes: u64,
        storage_kind: &str,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO cas_objects(content_id, object_kind, size_bytes, storage_kind, created_at, last_accessed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![
                content_id.to_hex(),
                object_kind,
                size_bytes as i64,
                storage_kind,
                now_millis()
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn get_cas_object(&self, content_id: &ContentId) -> Result<Option<CasObjectRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT content_id, object_kind, size_bytes, storage_kind, created_at, last_accessed_at
             FROM cas_objects WHERE content_id=?1",
            params![content_id.to_hex()],
            map_cas_object,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn touch_cas_object(&self, content_id: &ContentId, at: i64) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE cas_objects SET last_accessed_at=?2 WHERE content_id=?1",
            params![content_id.to_hex(), at],
        )?;
        Ok(changed > 0)
    }

    pub fn list_cas_objects(&self, kind: Option<&str>, limit: usize) -> Result<Vec<CasObjectRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(kind) = kind {
            let mut stmt = conn.prepare(
                "SELECT content_id, object_kind, size_bytes, storage_kind, created_at, last_accessed_at
                 FROM cas_objects WHERE object_kind=?1 ORDER BY created_at ASC, content_id ASC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![kind, limit.max(1) as i64], map_cas_object)?;
            for row in mapped {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT content_id, object_kind, size_bytes, storage_kind, created_at, last_accessed_at
                 FROM cas_objects ORDER BY created_at ASC, content_id ASC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit.max(1) as i64], map_cas_object)?;
            for row in mapped {
                out.push(row?);
            }
        }
        Ok(out)
    }

    /// Delete a CAS object row only when no references point at it.
    pub fn delete_unreferenced_cas_object(&self, content_id: &ContentId) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let refs: i64 = conn.query_row(
            "SELECT COUNT(*) FROM cas_references WHERE content_id=?1",
            params![content_id.to_hex()],
            |row| row.get(0),
        )?;
        if refs > 0 {
            return Ok(false);
        }
        let changed = conn.execute(
            "DELETE FROM cas_objects WHERE content_id=?1",
            params![content_id.to_hex()],
        )?;
        Ok(changed > 0)
    }

    pub fn insert_cas_reference(
        &self,
        owner_kind: &str,
        owner_id: &str,
        content_id: &ContentId,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO cas_references(owner_kind, owner_id, content_id, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![owner_kind, owner_id, content_id.to_hex(), now_millis()],
        )?;
        Ok(())
    }

    pub fn release_cas_reference(
        &self,
        owner_kind: &str,
        owner_id: &str,
        content_id: &ContentId,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "DELETE FROM cas_references WHERE owner_kind=?1 AND owner_id=?2 AND content_id=?3",
            params![owner_kind, owner_id, content_id.to_hex()],
        )?;
        Ok(changed > 0)
    }

    pub fn list_cas_references_for_content(
        &self,
        content_id: &ContentId,
    ) -> Result<Vec<CasReferenceRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT owner_kind, owner_id, content_id, created_at
             FROM cas_references WHERE content_id=?1 ORDER BY owner_kind, owner_id",
        )?;
        let mapped = stmt.query_map(params![content_id.to_hex()], |row| {
            Ok(CasReferenceRecord {
                owner_kind: row.get(0)?,
                owner_id: row.get(1)?,
                content_id: parse_content_id(row.get(2)?)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_cas_references_for_owner(
        &self,
        owner_kind: &str,
        owner_id: &str,
    ) -> Result<Vec<CasReferenceRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT owner_kind, owner_id, content_id, created_at
             FROM cas_references WHERE owner_kind=?1 AND owner_id=?2 ORDER BY content_id",
        )?;
        let mapped = stmt.query_map(params![owner_kind, owner_id], |row| {
            Ok(CasReferenceRecord {
                owner_kind: row.get(0)?,
                owner_id: row.get(1)?,
                content_id: parse_content_id(row.get(2)?)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_project_snapshot(&self, snapshot: &ProjectSnapshot) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        let git_json = serde_json::to_string(&snapshot.git)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        conn.execute(
            "INSERT INTO fabric_snapshots(id, project_id, root_tree, parent_id, source_kind, git_json, metadata_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                snapshot.id.as_str(),
                snapshot.project_id.as_str(),
                snapshot.root_tree.to_hex(),
                snapshot.parent.as_ref().map(|p| p.as_str()),
                snapshot.source.as_str(),
                git_json,
                snapshot.metadata.to_string(),
                snapshot.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get_project_snapshot(&self, id: &str) -> Result<Option<ProjectSnapshot>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, root_tree, parent_id, source_kind, git_json, metadata_json, created_at
             FROM fabric_snapshots WHERE id=?1",
            params![id],
            map_snapshot,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_project_snapshots(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProjectSnapshot>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, root_tree, parent_id, source_kind, git_json, metadata_json, created_at
                 FROM fabric_snapshots WHERE project_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![pid, limit.max(1) as i64], map_snapshot)?;
            for row in mapped {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, root_tree, parent_id, source_kind, git_json, metadata_json, created_at
                 FROM fabric_snapshots ORDER BY created_at DESC, rowid DESC LIMIT ?1",
            )?;
            let mapped = stmt.query_map(params![limit.max(1) as i64], map_snapshot)?;
            for row in mapped {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn latest_project_snapshot(&self, project_id: &str) -> Result<Option<ProjectSnapshot>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, project_id, root_tree, parent_id, source_kind, git_json, metadata_json, created_at
             FROM fabric_snapshots WHERE project_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
            params![project_id],
            map_snapshot,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn upsert_execution_manifest(&self, manifest: &ExecutionManifest) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        let json = serde_json::to_string(manifest)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        conn.execute(
            "INSERT INTO execution_manifests(run_id, manifest_json, fingerprint, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(run_id) DO UPDATE SET manifest_json=excluded.manifest_json, fingerprint=excluded.fingerprint",
            params![
                manifest.run_id.as_str(),
                json,
                manifest.fingerprint,
                manifest.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get_execution_manifest(&self, run_id: &str) -> Result<Option<ExecutionManifest>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let row: Option<String> = conn
            .query_row(
                "SELECT manifest_json FROM execution_manifests WHERE run_id=?1",
                params![run_id],
                |row| row.get(0),
            )
            .optional()?;
        match row {
            Some(json) => Ok(Some(
                serde_json::from_str(&json)
                    .map_err(|e| StorageError::InvalidValue(format!("execution manifest {run_id}: {e}")))?,
            )),
            None => Ok(None),
        }
    }

    pub fn list_execution_manifests(&self, limit: usize) -> Result<Vec<ExecutionManifest>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT manifest_json FROM execution_manifests ORDER BY created_at DESC, rowid DESC LIMIT ?1",
        )?;
        let mapped = stmt.query_map(params![limit.max(1) as i64], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in mapped {
            let json = row?;
            out.push(
                serde_json::from_str(&json)
                    .map_err(|e| StorageError::InvalidValue(format!("execution manifest: {e}")))?,
            );
        }
        Ok(out)
    }

    /// Insert an observation; duplicate `(run_id, fingerprint)` pairs are
    /// ignored idempotently. Returns true when inserted.
    pub fn insert_observation(&self, observation: &Observation) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO observations(id, run_id, task_id, attempt_id, agent_instance_id, agent_genome, kind, fingerprint, subject_json, context_json, metrics_json, evidence_json, severity, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                observation.id.as_str(),
                observation.run_id.as_str(),
                observation.task_id.as_ref().map(|t| t.as_str()),
                observation.attempt_id.as_ref().map(|t| t.as_str()),
                observation.agent_instance_id.as_ref().map(|t| t.as_str()),
                observation.agent_genome,
                observation.kind.as_str(),
                observation.fingerprint.to_hex(),
                observation.subject.to_string(),
                observation.context.to_string(),
                observation.metrics.to_string(),
                serde_json::to_string(&observation.evidence)
                    .map_err(|e| StorageError::InvalidValue(e.to_string()))?,
                observation.severity.as_i64(),
                observation.created_at
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn get_observation(&self, id: &str) -> Result<Option<Observation>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, run_id, task_id, attempt_id, agent_instance_id, agent_genome, kind, fingerprint, subject_json, context_json, metrics_json, evidence_json, severity, created_at
             FROM observations WHERE id=?1",
            params![id],
            map_observation,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_observations(
        &self,
        run_id: Option<&str>,
        kind: Option<ObservationKind>,
        limit: usize,
    ) -> Result<Vec<Observation>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        let kind_text = kind.map(|k| k.as_str().to_string());
        let mut stmt = conn.prepare(
            "SELECT id, run_id, task_id, attempt_id, agent_instance_id, agent_genome, kind, fingerprint, subject_json, context_json, metrics_json, evidence_json, severity, created_at
             FROM observations
             WHERE (?1 IS NULL OR run_id=?1) AND (?2 IS NULL OR kind=?2)
             ORDER BY created_at DESC, rowid DESC LIMIT ?3",
        )?;
        let mapped = stmt.query_map(params![run_id, kind_text, limit.max(1) as i64], map_observation)?;
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_cas(storage: &Storage, data: &[u8], kind: &str) -> ContentId {
        let id = ContentId::from_bytes(data);
        storage.ensure_cas_object(&id, kind, data.len() as u64, "uncompressed").unwrap();
        id
    }

    #[test]
    fn cas_objects_and_references_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let a = sample_cas(&storage, b"hello", "blob");
        let b = sample_cas(&storage, b"hello", "blob");
        assert_eq!(a, b);
        assert_eq!(storage.list_cas_objects(Some("blob"), 10).unwrap().len(), 1);
        assert!(storage.get_cas_object(&a).unwrap().is_some());
        storage.insert_cas_reference("snapshot", "s1", &a).unwrap();
        storage.insert_cas_reference("snapshot", "s1", &a).unwrap();
        assert_eq!(storage.list_cas_references_for_content(&a).unwrap().len(), 1);
        assert!(!storage.delete_unreferenced_cas_object(&a).unwrap());
        assert!(storage.release_cas_reference("snapshot", "s1", &a).unwrap());
        assert!(storage.delete_unreferenced_cas_object(&a).unwrap());
        assert!(storage.get_cas_object(&a).unwrap().is_none());
    }

    #[test]
    fn project_snapshot_manifest_and_observation_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let root = sample_cas(&storage, b"tree-root", "tree");
        let now = now_millis();
        let snapshot = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: ProjectId::from("p1"),
            root_tree: root,
            parent: None,
            source: SnapshotSource::GitBaseline,
            git: Some(GitBaseline { head: Some("abc".into()), dirty: true, dirty_paths: vec!["a.txt".into()], untracked_paths: vec![] }),
            metadata: json!({"file_count": 1}),
            created_at: now,
        };
        storage.insert_project_snapshot(&snapshot).unwrap();
        let loaded = storage.get_project_snapshot(snapshot.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.root_tree, root);
        assert_eq!(loaded.source, SnapshotSource::GitBaseline);
        assert_eq!(loaded.git.unwrap().dirty, true);
        assert_eq!(storage.latest_project_snapshot("p1").unwrap().unwrap().id, snapshot.id);

        let manifest = ExecutionManifest {
            run_id: RunId::from("r1"),
            agent: Some(AgentRevisionRef { agent_id: AgentId::from("builtin:general"), revision: 1, content_hash: "h".into() }),
            agents: vec![],
            model: Some(ModelIdentity { provider: "magpie".into(), id: "m".into() }),
            skills: vec![SkillRevisionRef { skill_id: "implement-feature".into(), version: "1.0.0".into() }],
            knowledge: vec![],
            tools: vec![ToolRevisionRef { name: "read_file".into(), version: "0.1.0".into() }],
            providers: vec![],
            project_snapshot: Some(snapshot.id.clone()),
            policy_fingerprint: "p".into(),
            context_manifest: None,
            pi_sdk_version: Some("0.73.1".into()),
            forge_version: "0.1.0".into(),
            environment: json!({"workspace": "/tmp"}),
            unavailable: vec!["knowledge revisions unavailable".into()],
            created_at: now,
            fingerprint: "f".into(),
        };
        let manifest = manifest.seal();
        storage.upsert_execution_manifest(&manifest).unwrap();
        let loaded_manifest = storage.get_execution_manifest("r1").unwrap().unwrap();
        assert_eq!(loaded_manifest, manifest);
        assert_eq!(storage.list_execution_manifests(5).unwrap().len(), 1);

        let observation = Observation {
            id: ObservationId::new(),
            kind: ObservationKind::RepeatedFileRead,
            run_id: RunId::from("r1"),
            task_id: None,
            attempt_id: None,
            agent_instance_id: None,
            agent_genome: None,
            subject: json!({"path": "a.json"}),
            fingerprint: ContentId::from_bytes(b"fp1"),
            context: json!({}),
            metrics: json!({"count": 3}),
            evidence: vec!["a.json".into()],
            severity: ObservationSeverity::Medium,
            created_at: now,
        };
        assert!(storage.insert_observation(&observation).unwrap());
        let duplicate = Observation { id: ObservationId::new(), ..observation.clone() };
        assert!(!storage.insert_observation(&duplicate).unwrap());
        let list = storage.list_observations(Some("r1"), Some(ObservationKind::RepeatedFileRead), 10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].metrics["count"], 3);
        assert_eq!(storage.list_observations(None, None, 10).unwrap().len(), 1);
    }
}
