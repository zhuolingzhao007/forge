//! Durable ownership of a delegated execution. The parent thread comes from
//! runs.thread_id. Mission policy, forks and client input cannot change it.
use super::*;
use rusqlite::Transaction;
use std::collections::HashMap;

pub(super) fn unfinished(tx: &Transaction<'_>, thread: &str) -> Result<bool, StorageError> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs r JOIN run_missions d ON d.run_id=r.id
         JOIN missions m ON m.id=d.mission_id WHERE r.thread_id=?1
         AND m.status NOT IN ('completed','cancelled','failed'))",
        [thread],
        |row| row.get(0),
    )?)
}

pub(super) fn bind(
    tx: &Transaction<'_>,
    mission: &MissionRow,
    fence: &RunFence,
    source: Option<(&str, i64)>,
) -> Result<(), StorageError> {
    crate::resume::verify_run_fence_tx(
        tx,
        &fence.run_id,
        &fence.owner,
        fence.generation,
        now_millis(),
    )?;
    let thread: String = tx.query_row(
        "SELECT thread_id FROM runs WHERE id=?1 AND project_id=?2 AND status='executing'",
        params![fence.run_id, mission.project_id],
        |row| row.get(0),
    )?;
    if let Some((run, revision)) = source {
        read_plan(tx, &mission.project_id, &thread, run, revision)?;
    }
    tx.execute(
        "INSERT INTO run_missions (run_id, mission_id, plan_run_id, plan_revision)
         VALUES (?1,?2,?3,?4)",
        params![
            fence.run_id,
            mission.id,
            source.map(|s| s.0),
            source.map(|s| s.1)
        ],
    )?;
    tx.execute(
        "UPDATE runs SET strategy='parallel' WHERE id=?1",
        [&fence.run_id],
    )?;
    Ok(())
}

fn read_plan(
    conn: &Connection,
    project: &str,
    thread: &str,
    run: &str,
    revision: i64,
) -> Result<String, StorageError> {
    conn.query_row(
        "SELECT p.proposal_json FROM plan_revisions p JOIN runs r ON r.id=p.run_id
         WHERE r.project_id=?1 AND COALESCE(r.thread_id,r.id)=?2 AND p.run_id=?3 AND p.revision=?4
           AND p.revision=(SELECT MAX(revision) FROM plan_revisions WHERE run_id=?3)
           AND NOT EXISTS(SELECT 1 FROM run_missions WHERE plan_run_id=?3 AND plan_revision=?4)",
        params![project, thread, run, revision],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| {
        StorageError::InvalidValue(
            "plan is unavailable, superseded, already delegated or belongs to another conversation"
                .into(),
        )
    })
}

impl Storage {
    pub fn commit_delegation(
        &self,
        mission: &MissionRow,
        events: &[NewMissionEvent],
        projections: &MissionProjections,
        fence: &RunFence,
        source: Option<(&str, i64)>,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        let link = crate::mission_store::Delegation { fence, source };
        self.mission_commit_inner(mission, events, projections, true, None, None, Some(link))
    }

    pub fn plan_for_delegation(
        &self,
        project: &str,
        thread: &str,
        run: &str,
        revision: i64,
    ) -> Result<String, StorageError> {
        read_plan(&self.conn.lock().unwrap(), project, thread, run, revision)
    }

    pub fn mission_status(&self, id: &str) -> Result<String, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(
            conn.query_row("SELECT status FROM missions WHERE id=?1", [id], |row| {
                row.get(0)
            })?,
        )
    }

    pub fn mission_for_run(&self, id: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT mission_id FROM run_missions WHERE run_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn thread_missions(&self, thread: &str) -> Result<Vec<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT d.mission_id FROM runs r JOIN run_missions d ON d.run_id=r.id
             WHERE r.thread_id=?1",
        )?;
        let ids = stmt.query_map([thread], |row| row.get(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    pub fn delegated_plan(&self, run: &str, revision: i64) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM run_missions WHERE plan_run_id=?1 AND plan_revision=?2)",
            params![run, revision],
            |row| row.get(0),
        )?)
    }

    pub fn latest_thread_mission(
        &self,
        project: &str,
        thread: &str,
    ) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.query_row(
            "SELECT d.mission_id FROM runs r JOIN run_missions d ON d.run_id=r.id
             WHERE r.thread_id=?1 AND r.project_id=?2 ORDER BY r.created_at DESC, r.id DESC LIMIT 1",
            params![thread, project], |row| row.get(0),
        ).optional()?)
    }

    /// Resolve a bounded history page in one query, including parents outside the recent-run window.
    pub fn mission_threads(
        &self,
        ids: &[&str],
    ) -> Result<HashMap<String, (String, String)>, StorageError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let conn = self.conn.lock().unwrap();
        let markers = vec!["?"; ids.len()].join(",");
        let mut stmt = conn.prepare(&format!(
            "SELECT d.mission_id, r.id, r.thread_id FROM run_missions d JOIN runs r ON r.id=d.run_id
             WHERE d.mission_id IN ({markers})"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ids), |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

pub(super) fn require_standalone(conn: &Connection, id: &str) -> Result<(), StorageError> {
    let linked: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_missions WHERE mission_id=?1)",
        [id],
        |row| row.get(0),
    )?;
    if linked {
        return Err(StorageError::InvalidValue(
            "manage this execution through its conversation".into(),
        ));
    }
    Ok(())
}

pub(super) fn delete_owned(tx: &Transaction<'_>, run: &str) -> Result<bool, StorageError> {
    let linked: Option<(String, bool)> = tx
        .query_row(
            "SELECT m.id, m.status IN ('completed','cancelled','failed') AND
         NOT EXISTS(SELECT 1 FROM mission_merges WHERE mission_id=m.id)
         FROM run_missions d JOIN missions m ON m.id=d.mission_id WHERE d.run_id=?1",
            [run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, settled)) = linked else {
        return Ok(false);
    };
    if !settled {
        return Err(StorageError::InvalidValue(
            "stop the delegated execution before deleting the conversation".into(),
        ));
    }
    crate::mission_store::delete_mission_tx(tx, &id)
}
