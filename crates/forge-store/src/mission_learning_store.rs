use rusqlite::params;

use crate::{Storage, StorageError};

#[derive(Debug, Clone)]
pub struct TriggerRecord {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub spec_json: String,
    pub enabled: bool,
    pub fail_streak: i64,
    pub history_json: String,
    pub last_dedupe_key: Option<String>,
    pub last_fired_ms: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct PlaybookRecord {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub pipeline: String,
    pub skeleton_json: String,
    pub tags_json: String,
    pub uses: i64,
    pub success: i64,
    pub version: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct CalibrationRow {
    pub bucket: String,
    pub samples_json: String,
    pub updated_at: i64,
}

fn map_trigger(row: &rusqlite::Row<'_>) -> rusqlite::Result<TriggerRecord> {
    Ok(TriggerRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        spec_json: row.get(3)?,
        enabled: row.get::<_, i64>(4)? != 0,
        fail_streak: row.get(5)?,
        history_json: row.get(6)?,
        last_dedupe_key: row.get(7)?,
        last_fired_ms: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn map_playbook(row: &rusqlite::Row<'_>) -> rusqlite::Result<PlaybookRecord> {
    Ok(PlaybookRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        pipeline: row.get(3)?,
        skeleton_json: row.get(4)?,
        tags_json: row.get(5)?,
        uses: row.get(6)?,
        success: row.get(7)?,
        version: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

impl Storage {
    pub fn trigger_list(&self, project_id: Option<&str>) -> Result<Vec<TriggerRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare("SELECT id,project_id,name,spec_json,enabled,fail_streak,fired_history_json,last_dedupe_key,last_fired_ms,created_at,updated_at FROM mission_triggers WHERE project_id=?1 ORDER BY updated_at DESC")?;
            let iter = stmt.query_map(params![pid], map_trigger)?;
            for r in iter { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare("SELECT id,project_id,name,spec_json,enabled,fail_streak,fired_history_json,last_dedupe_key,last_fired_ms,created_at,updated_at FROM mission_triggers ORDER BY updated_at DESC")?;
            let iter = stmt.query_map([], map_trigger)?;
            for r in iter { rows.push(r?); }
        }
        Ok(rows)
    }

    pub fn trigger_get(&self, id: &str) -> Result<Option<TriggerRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT id,project_id,name,spec_json,enabled,fail_streak,fired_history_json,last_dedupe_key,last_fired_ms,created_at,updated_at FROM mission_triggers WHERE id=?1", params![id], map_trigger).ok().map_or(Ok(None), |r| Ok(Some(r))).or_else(|_: StorageError| Ok(None))
    }

    pub fn trigger_upsert(&self, rec: &TriggerRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mission_triggers (id,project_id,name,spec_json,enabled,fail_streak,fired_history_json,last_dedupe_key,last_fired_ms,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET name=excluded.name, spec_json=excluded.spec_json, enabled=excluded.enabled, fail_streak=excluded.fail_streak, fired_history_json=excluded.fired_history_json, last_dedupe_key=excluded.last_dedupe_key, last_fired_ms=excluded.last_fired_ms, updated_at=excluded.updated_at",
            params![rec.id, rec.project_id, rec.name, rec.spec_json, if rec.enabled { 1 } else { 0 }, rec.fail_streak, rec.history_json, rec.last_dedupe_key, rec.last_fired_ms, rec.created_at, rec.updated_at],
        )?;
        Ok(())
    }

    pub fn playbook_list(&self, project_id: Option<&str>) -> Result<Vec<PlaybookRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut rows = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare("SELECT id,project_id,name,pipeline,skeleton_json,tags_json,uses,success,version,created_at,updated_at FROM mission_playbooks WHERE project_id=?1 ORDER BY updated_at DESC")?;
            let iter = stmt.query_map(params![pid], map_playbook)?;
            for r in iter { rows.push(r?); }
        } else {
            let mut stmt = conn.prepare("SELECT id,project_id,name,pipeline,skeleton_json,tags_json,uses,success,version,created_at,updated_at FROM mission_playbooks ORDER BY updated_at DESC")?;
            let iter = stmt.query_map([], map_playbook)?;
            for r in iter { rows.push(r?); }
        }
        Ok(rows)
    }

    pub fn playbook_get(&self, id: &str) -> Result<Option<PlaybookRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        match conn.query_row("SELECT id,project_id,name,pipeline,skeleton_json,tags_json,uses,success,version,created_at,updated_at FROM mission_playbooks WHERE id=?1", params![id], map_playbook) {
            Ok(r) => Ok(Some(r)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn playbook_insert(&self, rec: &PlaybookRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mission_playbooks (id,project_id,name,pipeline,skeleton_json,tags_json,uses,success,version,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET name=excluded.name, pipeline=excluded.pipeline, skeleton_json=excluded.skeleton_json, tags_json=excluded.tags_json, version=excluded.version, updated_at=excluded.updated_at",
            params![rec.id, rec.project_id, rec.name, rec.pipeline, rec.skeleton_json, rec.tags_json, rec.uses, rec.success, rec.version, rec.created_at, rec.updated_at],
        )?;
        Ok(())
    }

    pub fn playbook_update_stats(&self, id: &str, success: bool, now: i64) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE mission_playbooks SET uses=uses+1, success=success+?1, updated_at=?2 WHERE id=?3",
            params![if success { 1 } else { 0 }, now, id],
        )?;
        Ok(())
    }

    pub fn calibration_get(&self, bucket: &str) -> Result<Option<CalibrationRow>, StorageError> {
        let conn = self.conn.lock().unwrap();
        match conn.query_row("SELECT bucket,samples_json,updated_at FROM mission_calibration WHERE bucket=?1", params![bucket], |row| Ok(CalibrationRow { bucket: row.get(0)?, samples_json: row.get(1)?, updated_at: row.get(2)? })) {
            Ok(r) => Ok(Some(r)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn calibration_upsert(&self, bucket: &str, samples_json: &str, now: i64) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mission_calibration (bucket,samples_json,updated_at) VALUES (?1,?2,?3) ON CONFLICT(bucket) DO UPDATE SET samples_json=excluded.samples_json, updated_at=excluded.updated_at",
            params![bucket, samples_json, now],
        )?;
        Ok(())
    }
}
