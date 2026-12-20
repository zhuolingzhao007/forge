use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};

fn parse_json(value: &str) -> serde_json::Value {
    serde_json::from_str(value).unwrap_or(serde_json::Value::Null)
}

fn map_candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<LabCandidate> {
    Ok(LabCandidate {
        id: row.get::<_, String>(0)?.into(),
        project_id: row.get(1)?,
        base_snapshot_id: row.get(2)?,
        layer_id: row.get(3)?,
        slot_path: row.get(4)?,
        status: row.get(5)?,
        manifest: parse_json(&row.get::<_, String>(6)?),
        build_log_blob: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn map_bundle(row: &rusqlite::Row<'_>) -> rusqlite::Result<RuntimeBundle> {
    Ok(RuntimeBundle {
        id: row.get::<_, String>(0)?.into(),
        candidate_id: row.get(1)?,
        target_id: row.get(2)?,
        revision: row.get::<_, i64>(3)? as u64,
        label: row.get(4)?,
        version: row.get(5)?,
        manifest: parse_json(&row.get::<_, String>(6)?),
        manifest_hash: row.get(7)?,
        status: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

impl Storage {
    pub fn insert_lab_candidate(&self, candidate: &LabCandidate) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO lab_candidates(id, project_id, base_snapshot_id, layer_id, slot_path, status, manifest_json, build_log_blob, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                candidate.id.as_str(),
                candidate.project_id,
                candidate.base_snapshot_id,
                candidate.layer_id,
                candidate.slot_path,
                candidate.status,
                serde_json::to_string(&candidate.manifest).unwrap_or_else(|_| "{}".into()),
                candidate.build_log_blob,
                candidate.created_at,
                candidate.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn update_lab_candidate(&self, candidate: &LabCandidate) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE lab_candidates SET layer_id=?2, slot_path=?3, status=?4, manifest_json=?5, build_log_blob=?6, updated_at=?7 WHERE id=?1",
            params![
                candidate.id.as_str(),
                candidate.layer_id,
                candidate.slot_path,
                candidate.status,
                serde_json::to_string(&candidate.manifest).unwrap_or_else(|_| "{}".into()),
                candidate.build_log_blob,
                candidate.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_lab_candidate(&self, id: &str) -> Result<Option<LabCandidate>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let found = conn
            .query_row(
                "SELECT id, project_id, base_snapshot_id, layer_id, slot_path, status, manifest_json, build_log_blob, created_at, updated_at
                 FROM lab_candidates WHERE id=?1",
                params![id],
                map_candidate,
            )
            .optional()?;
        Ok(found)
    }

    pub fn list_lab_candidates(&self, limit: usize) -> Result<Vec<LabCandidate>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, project_id, base_snapshot_id, layer_id, slot_path, status, manifest_json, build_log_blob, created_at, updated_at
             FROM lab_candidates ORDER BY created_at DESC, rowid DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], map_candidate)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_runtime_bundle(&self, bundle: &RuntimeBundle) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO runtime_bundles(id, candidate_id, target_id, revision, label, version, manifest_json, manifest_hash, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                bundle.id.as_str(),
                bundle.candidate_id,
                bundle.target_id,
                bundle.revision as i64,
                bundle.label,
                bundle.version,
                serde_json::to_string(&bundle.manifest).unwrap_or_else(|_| "{}".into()),
                bundle.manifest_hash,
                bundle.status,
                bundle.created_at,
                bundle.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_runtime_bundle(&self, id: &str) -> Result<Option<RuntimeBundle>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let found = conn
            .query_row(
                "SELECT id, candidate_id, target_id, revision, label, version, manifest_json, manifest_hash, status, created_at, updated_at
                 FROM runtime_bundles WHERE id=?1",
                params![id],
                map_bundle,
            )
            .optional()?;
        Ok(found)
    }

    pub fn get_runtime_bundle_by_revision(
        &self,
        target_id: &str,
        revision: u64,
    ) -> Result<Option<RuntimeBundle>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let found = conn
            .query_row(
                "SELECT id, candidate_id, target_id, revision, label, version, manifest_json, manifest_hash, status, created_at, updated_at
                 FROM runtime_bundles WHERE target_id=?1 AND revision=?2",
                params![target_id, revision as i64],
                map_bundle,
            )
            .optional()?;
        Ok(found)
    }

    pub fn max_runtime_bundle_revision(&self, target_id: &str) -> Result<u64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let max: Option<i64> = conn.query_row(
            "SELECT MAX(revision) FROM runtime_bundles WHERE target_id=?1",
            params![target_id],
            |row| row.get(0),
        )?;
        Ok(max.unwrap_or(0) as u64)
    }

    pub fn list_runtime_bundles(
        &self,
        target_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RuntimeBundle>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, candidate_id, target_id, revision, label, version, manifest_json, manifest_hash, status, created_at, updated_at
             FROM runtime_bundles WHERE (?1 IS NULL OR target_id=?1)
             ORDER BY created_at DESC, revision DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![target_id, limit.max(1) as i64], map_bundle)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn update_runtime_bundle_status(
        &self,
        id: &str,
        status: &str,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE runtime_bundles SET status=?2, updated_at=?3 WHERE id=?1",
            params![id, status, updated_at],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn seed_snapshot(storage: &Storage) -> SnapshotId {
        let root = ContentId::from_bytes(b"lab-root-tree");
        storage.ensure_cas_object(&root, "tree", 13, "uncompressed").unwrap();
        let now = now_millis();
        let snapshot = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: ProjectId::from("p1"),
            root_tree: root,
            parent: None,
            source: SnapshotSource::GitBaseline,
            git: None,
            metadata: json!({}),
            created_at: now,
        };
        storage.insert_project_snapshot(&snapshot).unwrap();
        snapshot.id
    }

    #[test]
    fn lab_candidate_and_runtime_bundle_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let now = now_millis();
        let snapshot = seed_snapshot(&storage).to_string();
        let candidate = LabCandidate {
            id: LabCandidateId::new(),
            project_id: Some("p1".into()),
            base_snapshot_id: snapshot,
            layer_id: Some("layer-1".into()),
            slot_path: "/tmp/slot".into(),
            status: "created".into(),
            manifest: json!({"step": "fork"}),
            build_log_blob: None,
            created_at: now,
            updated_at: now,
        };
        storage.insert_lab_candidate(&candidate).unwrap();
        let mut updated = candidate.clone();
        updated.status = "built".into();
        updated.build_log_blob = Some("b3:log".into());
        updated.updated_at = now + 1;
        storage.update_lab_candidate(&updated).unwrap();
        assert_eq!(storage.get_lab_candidate(candidate.id.as_str()).unwrap().unwrap(), updated);
        assert_eq!(storage.list_lab_candidates(10).unwrap().len(), 1);

        let bundle = RuntimeBundle {
            id: RuntimeBundleId::new(),
            candidate_id: Some(candidate.id.to_string()),
            target_id: "forge".into(),
            revision: 1,
            label: "candidate-1".into(),
            version: "0.1.0".into(),
            manifest: json!({"binary": "/tmp/slot/target/debug/forge"}),
            manifest_hash: "hash".into(),
            status: "candidate".into(),
            created_at: now,
            updated_at: now,
        };
        storage.insert_runtime_bundle(&bundle).unwrap();
        assert_eq!(storage.max_runtime_bundle_revision("forge").unwrap(), 1);
        assert_eq!(storage.get_runtime_bundle_by_revision("forge", 1).unwrap().unwrap(), bundle);
        storage.update_runtime_bundle_status(bundle.id.as_str(), "active", now + 2).unwrap();
        assert_eq!(storage.get_runtime_bundle(bundle.id.as_str()).unwrap().unwrap().status, "active");
        assert_eq!(storage.list_runtime_bundles(Some("forge"), 10).unwrap().len(), 1);
        assert!(storage.list_runtime_bundles(Some("other"), 10).unwrap().is_empty());
    }
}
