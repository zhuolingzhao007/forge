use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};

fn parse_artifact_kind(value: &str) -> rusqlite::Result<ArtifactKind> {
    ArtifactKind::parse(value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid artifact kind: {value}"),
            )),
        )
    })
}

fn parse_metadata(value: String) -> rusqlite::Result<serde_json::Value> {
    serde_json::from_str(&value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })
}

fn map_artifact(row: &rusqlite::Row<'_>) -> rusqlite::Result<Artifact> {
    Ok(Artifact {
        id: row.get::<_, String>(0)?.into(),
        content_id: row.get(1)?,
        kind: parse_artifact_kind(&row.get::<_, String>(2)?)?,
        media_type: row.get(3)?,
        size_bytes: row.get::<_, i64>(4)? as u64,
        metadata: parse_metadata(row.get(5)?)?,
        created_at: row.get(6)?,
    })
}

impl Storage {
    pub fn insert_artifact(&self, artifact: &Artifact) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO artifacts(id, content_id, kind, media_type, size_bytes, metadata_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                artifact.id.as_str(),
                artifact.content_id,
                artifact.kind.as_str(),
                artifact.media_type,
                artifact.size_bytes as i64,
                artifact.metadata.to_string(),
                artifact.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get_artifact(&self, id: &str) -> Result<Option<Artifact>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, content_id, kind, media_type, size_bytes, metadata_json, created_at
             FROM artifacts WHERE id=?1",
            params![id],
            map_artifact,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn find_artifact_by_content(
        &self,
        content_id: &str,
        kind: ArtifactKind,
    ) -> Result<Option<Artifact>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, content_id, kind, media_type, size_bytes, metadata_json, created_at
             FROM artifacts WHERE content_id=?1 AND kind=?2 LIMIT 1",
            params![content_id, kind.as_str()],
            map_artifact,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_artifacts(&self, limit: usize) -> Result<Vec<Artifact>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, content_id, kind, media_type, size_bytes, metadata_json, created_at
             FROM artifacts ORDER BY created_at DESC LIMIT ?1",
        )?;
        let mapped = stmt.query_map(params![limit as i64], map_artifact)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn retain_artifact(
        &self,
        artifact_id: &str,
        owner_kind: &str,
        owner_id: &str,
        created_at: i64,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO artifact_references(artifact_id, owner_kind, owner_id, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![artifact_id, owner_kind, owner_id, created_at],
        )?;
        Ok(())
    }

    pub fn release_artifact(
        &self,
        artifact_id: &str,
        owner_kind: &str,
        owner_id: &str,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "DELETE FROM artifact_references WHERE artifact_id=?1 AND owner_kind=?2 AND owner_id=?3",
            params![artifact_id, owner_kind, owner_id],
        )?;
        Ok(changed > 0)
    }

    pub fn list_artifact_references(&self, artifact_id: &str) -> Result<Vec<ArtifactReference>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT artifact_id, owner_kind, owner_id, created_at
             FROM artifact_references WHERE artifact_id=?1 ORDER BY created_at, owner_kind, owner_id",
        )?;
        let mapped = stmt.query_map(params![artifact_id], |row| {
            Ok(ArtifactReference {
                artifact_id: row.get::<_, String>(0)?.into(),
                owner_kind: row.get(1)?,
                owner_id: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn artifact_reference_count(&self, artifact_id: &str) -> Result<u64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM artifact_references WHERE artifact_id=?1",
            params![artifact_id],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }
}
