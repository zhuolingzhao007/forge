use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};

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

fn map_layer(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkspaceLayer> {
    let status_raw: String = row.get(6)?;
    let status = LayerStatus::parse(&status_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid layer status: {status_raw}"),
            )),
        )
    })?;
    let overlay_json: String = row.get(4)?;
    let overlay: std::collections::BTreeMap<String, OverlayEntry> =
        serde_json::from_str(&overlay_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid layer overlay: {e}"),
                )),
            )
        })?;
    let root_tree = match row.get::<_, Option<String>>(3)? {
        Some(hex) => Some(parse_content_id(hex)?),
        None => None,
    };
    Ok(WorkspaceLayer {
        id: row.get::<_, String>(0)?.into(),
        project_id: row.get::<_, String>(1)?.into(),
        base_snapshot: row.get::<_, String>(2)?.into(),
        root_tree,
        overlay,
        owner: row.get(5)?,
        status,
        revision: row.get::<_, i64>(7)? as u64,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

const LAYER_COLUMNS: &str =
    "id, project_id, base_snapshot, root_tree, overlay_json, owner, status, revision, created_at, updated_at";

impl Storage {
    pub fn insert_workspace_layer(&self, layer: &WorkspaceLayer) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        let overlay_json = serde_json::to_string(&layer.overlay)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        conn.execute(
            "INSERT INTO workspace_layers(id, project_id, base_snapshot, root_tree, overlay_json, owner, status, revision, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                layer.id.as_str(),
                layer.project_id.as_str(),
                layer.base_snapshot.as_str(),
                layer.root_tree.map(|r| r.to_hex()),
                overlay_json,
                layer.owner,
                layer.status.as_str(),
                layer.revision as i64,
                layer.created_at,
                layer.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_workspace_layer(&self, id: &str) -> Result<Option<WorkspaceLayer>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {LAYER_COLUMNS} FROM workspace_layers WHERE id=?1"),
            params![id],
            map_layer,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_workspace_layers(
        &self,
        base_snapshot: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WorkspaceLayer>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        let mut stmt = conn.prepare(&format!(
            "SELECT {LAYER_COLUMNS} FROM workspace_layers
             WHERE (?1 IS NULL OR base_snapshot=?1)
             ORDER BY updated_at DESC, rowid DESC LIMIT ?2"
        ))?;
        let mapped = stmt.query_map(params![base_snapshot, limit.max(1) as i64], map_layer)?;
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    /// Compare-and-swap update of a layer's overlay/root/status. Returns false on
    /// revision conflict or if the layer is not active.
    pub fn update_workspace_layer(
        &self,
        id: &str,
        expected_revision: u64,
        overlay: &std::collections::BTreeMap<String, OverlayEntry>,
        root_tree: Option<ContentId>,
        status: LayerStatus,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let overlay_json = serde_json::to_string(overlay)
            .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE workspace_layers
             SET overlay_json=?3, root_tree=?4, status=?5, revision=revision+1, updated_at=?6
             WHERE id=?1 AND revision=?2 AND status='active'",
            params![
                id,
                expected_revision as i64,
                overlay_json,
                root_tree.map(|r| r.to_hex()),
                status.as_str(),
                updated_at
            ],
        )?;
        Ok(changed > 0)
    }

    /// Record a checkpoint root tree without changing the layer revision.
    pub fn set_workspace_layer_root_tree(
        &self,
        id: &str,
        root_tree: &ContentId,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE workspace_layers SET root_tree=?2, updated_at=?3 WHERE id=?1 AND status='active'",
            params![id, root_tree.to_hex(), updated_at],
        )?;
        Ok(changed > 0)
    }
}

impl WorkspaceRepository for Storage {
    fn insert_workspace_layer(&self, layer: &WorkspaceLayer) -> Result<(), ForgeError> {
        Ok(Storage::insert_workspace_layer(self, layer)?)
    }

    fn get_workspace_layer(&self, id: &str) -> Result<Option<WorkspaceLayer>, ForgeError> {
        Ok(Storage::get_workspace_layer(self, id)?)
    }

    fn update_workspace_layer(
        &self,
        id: &str,
        expected_revision: u64,
        overlay: &std::collections::BTreeMap<String, OverlayEntry>,
        root_tree: Option<ContentId>,
        status: LayerStatus,
        updated_at: i64,
    ) -> Result<bool, ForgeError> {
        Ok(Storage::update_workspace_layer(
            self,
            id,
            expected_revision,
            overlay,
            root_tree,
            status,
            updated_at,
        )?)
    }

    fn set_workspace_layer_root_tree(
        &self,
        id: &str,
        root_tree: &ContentId,
        updated_at: i64,
    ) -> Result<bool, ForgeError> {
        Ok(Storage::set_workspace_layer_root_tree(
            self,
            id,
            root_tree,
            updated_at,
        )?)
    }

    fn insert_project_snapshot(&self, snapshot: &ProjectSnapshot) -> Result<(), ForgeError> {
        Ok(Storage::insert_project_snapshot(self, snapshot)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup_layer(storage: &Storage) -> WorkspaceLayer {
        let tree = ContentId::from_bytes(b"tree");
        storage.ensure_cas_object(&tree, "tree", 4, "uncompressed").unwrap();
        let snapshot = ProjectSnapshot {
            id: SnapshotId::new(),
            project_id: ProjectId::from("p1"),
            root_tree: tree,
            parent: None,
            source: SnapshotSource::Full,
            git: None,
            metadata: json!({"file_count": 0}),
            created_at: now_millis(),
        };
        storage.insert_project_snapshot(&snapshot).unwrap();
        let now = now_millis();
        let layer = WorkspaceLayer {
            id: LayerId::new(),
            project_id: ProjectId::from("p1"),
            base_snapshot: snapshot.id,
            root_tree: Some(tree),
            overlay: Default::default(),
            owner: Some("tester".into()),
            status: LayerStatus::Active,
            revision: 1,
            created_at: now,
            updated_at: now,
        };
        storage.insert_workspace_layer(&layer).unwrap();
        layer
    }

    #[test]
    fn workspace_layer_roundtrip_and_cas_update() {
        let storage = Storage::open_in_memory().unwrap();
        let mut layer = setup_layer(&storage);
        let content = ContentId::from_bytes(b"hello");
        storage.ensure_cas_object(&content, "blob", 5, "uncompressed").unwrap();
        layer.overlay.insert("a.txt".into(), OverlayEntry::File { content, size: 5, mode: 0o644 });
        let updated = storage
            .update_workspace_layer(layer.id.as_str(), 1, &layer.overlay, None, LayerStatus::Active, now_millis())
            .unwrap();
        assert!(updated);
        let loaded = storage.get_workspace_layer(layer.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.revision, 2);
        assert_eq!(loaded.overlay.len(), 1);
        assert_eq!(storage.list_workspace_layers(None, 10).unwrap().len(), 1);
        // stale revision fails
        assert!(!storage
            .update_workspace_layer(layer.id.as_str(), 1, &layer.overlay, None, LayerStatus::Active, now_millis())
            .unwrap());
        // root tree checkpoint can be recorded without bumping revision
        let tree = ContentId::from_bytes(b"tree2");
        storage.ensure_cas_object(&tree, "tree", 5, "uncompressed").unwrap();
        assert!(storage.set_workspace_layer_root_tree(layer.id.as_str(), &tree, now_millis()).unwrap());
        let loaded = storage.get_workspace_layer(layer.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.root_tree, Some(tree));
        assert_eq!(loaded.revision, 2);
        // discard is a terminal CAS transition
        assert!(storage
            .update_workspace_layer(layer.id.as_str(), 2, &loaded.overlay, loaded.root_tree, LayerStatus::Discarded, now_millis())
            .unwrap());
        let loaded = storage.get_workspace_layer(layer.id.as_str()).unwrap().unwrap();
        assert_eq!(loaded.status, LayerStatus::Discarded);
        assert!(!storage
            .update_workspace_layer(layer.id.as_str(), 3, &loaded.overlay, loaded.root_tree, LayerStatus::Active, now_millis())
            .unwrap());
    }
}
