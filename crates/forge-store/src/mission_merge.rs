//! Immutable working-tree intents live as long as their submitted attempts.
use crate::{ContentId, MissionLease, MissionRow, NewMissionEvent, Storage, StorageError};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeVersion {
    pub content: ContentId,
    pub mode: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MergeFile {
    pub path: String,
    pub before: Option<MergeVersion>,
    pub after: Option<MergeVersion>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorkspaceMerge {
    pub root: PathBuf,
    pub root_identity: Option<(u64, u64)>,
    pub files: Vec<MergeFile>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MissionMerge {
    pub mission_id: String,
    pub attempt_id: String,
    pub project_id: String,
    pub generation: i64,
    pub workspace: WorkspaceMerge,
}

impl MissionMerge {
    pub fn id(&self) -> Result<ContentId, StorageError> {
        let bytes =
            serde_json::to_vec(self).map_err(|e| StorageError::InvalidValue(e.to_string()))?;
        Ok(ContentId::from_bytes(&bytes))
    }
}

impl Storage {
    pub fn mission_merge(
        &self,
        id: &str,
        attempt_id: &str,
    ) -> Result<Option<MissionMerge>, StorageError> {
        let row = self.conn.lock().unwrap().query_row(
            "SELECT merge_id, manifest FROM mission_merges WHERE mission_id=?1 AND attempt_id=?2",
            params![id, attempt_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ).optional()?;
        let Some((digest, json)) = row else {
            return Ok(None);
        };
        let merge: MissionMerge = serde_json::from_str(&json)
            .map_err(|e| StorageError::InvalidValue(format!("invalid merge manifest: {e}")))?;
        if merge.mission_id != id
            || merge.attempt_id != attempt_id
            || merge.id()?.to_hex() != digest
        {
            return Err(StorageError::InvalidValue(format!(
                "merge identity mismatch: {id}/{attempt_id}"
            )));
        }
        Ok(Some(merge))
    }
}

pub(super) fn commit_merges(
    tx: &Transaction<'_>,
    mission: &MissionRow,
    events: &[NewMissionEvent],
    lease: Option<&MissionLease>,
    merge: Option<&MissionMerge>,
) -> Result<(), StorageError> {
    if let Some(m) = merge {
        let generation = lease.map(|l| l.generation).unwrap_or_default();
        let digest = m.id()?.to_hex();
        if m.mission_id != mission.id
            || m.project_id != mission.project_id
            || m.generation <= 0
            || m.generation > generation
        {
            return Err(StorageError::InvalidValue("invalid merge owner".into()));
        }
        let event = events
            .first()
            .filter(|e| e.payload["attempt_id"] == m.attempt_id)
            .ok_or_else(|| StorageError::InvalidValue("merge event mismatch".into()))?;
        match event.event_type.as_str() {
            "attempt.submitted"
                if m.generation == generation && event.payload["merge_id"] == digest =>
            {
                let manifest = serde_json::to_string(m)
                    .map_err(|e| StorageError::InvalidValue(e.to_string()))?;
                tx.execute(
                    "INSERT INTO mission_merges(mission_id,attempt_id,merge_id,manifest) VALUES (?1,?2,?3,?4)",
                    params![mission.id, m.attempt_id, digest, manifest],
                )?;
                let mut retain = tx.prepare(
                    "INSERT OR IGNORE INTO cas_references(owner_kind,owner_id,content_id,created_at)
                     VALUES ('mission_merge',?1,?2,?3)"
                )?;
                for version in m.workspace.files.iter().filter_map(|file| file.after) {
                    retain.execute(params![digest, version.content.to_hex(), event.ts])?;
                }
            }
            "attempt.accepted" => {
                let removed = tx.execute(
                    "DELETE FROM mission_merges WHERE mission_id=?1 AND attempt_id=?2 AND merge_id=?3",
                    params![mission.id, m.attempt_id, digest],
                )?;
                if removed != 1 {
                    return Err(StorageError::InvalidValue(
                        "merge manifest missing or replaced".into(),
                    ));
                }
            }
            _ => {
                return Err(StorageError::InvalidValue(
                    "invalid merge transition".into(),
                ))
            }
        }
    }
    for event in events {
        match event.event_type.as_str() {
            "attempt.rejected" | "attempt.aborted" | "attempt.superseded" => {
                tx.execute(
                    "DELETE FROM mission_merges WHERE mission_id=?1 AND attempt_id=?2",
                    params![mission.id, event.payload["attempt_id"].as_str()],
                )?;
            }
            "attempt.accepted" if merge.is_none() => {
                let pending: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mission_merges WHERE mission_id=?1 AND attempt_id=?2)",
                    params![mission.id, event.payload["attempt_id"].as_str()], |r| r.get(0),
                )?;
                if pending {
                    return Err(StorageError::InvalidValue(
                        "workspace merge still pending".into(),
                    ));
                }
            }
            _ => {}
        }
    }
    if matches!(
        mission.status.as_str(),
        "cancelled" | "failed" | "completed"
    ) {
        tx.execute(
            "DELETE FROM mission_merges WHERE mission_id=?1",
            params![mission.id],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MIGRATIONS;

    #[test]
    fn existing_missions_survive_manifest_migration_and_reopen() {
        let dir =
            std::env::temp_dir().join(format!("forge-merge-migration-{}", uuid::Uuid::new_v4()));
        let path = dir.join("forge.db");
        let db = Storage::open(&path).unwrap();
        db.conn.lock().unwrap().execute_batch(
            "DROP TABLE mission_merges;
             DELETE FROM schema_migrations WHERE version = '0035_mission_merges';
             INSERT INTO missions (id, project_id, title, objective, pipeline, status, created_at, updated_at)
             VALUES ('existing', 'p', 't', 'o', 'quick', 'running', 1, 1);",
        ).unwrap();
        drop(db);
        for _ in 0..2 {
            let db = Storage::open(&path).unwrap();
            assert_eq!(db.applied_migrations().unwrap().len(), MIGRATIONS.len());
            assert!(db.mission_merge("existing", "T1-a1").unwrap().is_none());
            assert_eq!(
                db.mission_get("existing").unwrap().unwrap().status,
                "running"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
