use forge_domain::{LeaseId, now_millis};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{MissionChange, MissionMerge, Storage, StorageError};

#[derive(Debug)]
pub struct MissionLease {
    pub mission_id: String,
    pub owner: String,
    pub generation: i64,
    pub interrupted: bool,
}

fn check_lease(conn: &Connection, id: &str, lease: &MissionLease) -> Result<(), StorageError> {
    let held: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM mission_leases
         WHERE mission_id=?1 AND owner=?2 AND generation=?3 AND expires_at>?4)",
        params![id, lease.owner, lease.generation, now_millis()],
        |r| r.get(0),
    )?;
    if !held || id != lease.mission_id {
        return Err(StorageError::InvalidValue(format!(
            "mission {id} execution lease lost"
        )));
    }
    Ok(())
}

fn last_seq(conn: &Connection, id: &str) -> Result<i64, StorageError> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM mission_events WHERE mission_id=?1",
        params![id],
        |r| r.get(0),
    )?)
}

fn archive_mission(conn: &Connection, id: &str, now: i64) -> Result<bool, StorageError> {
    crate::run_missions::require_standalone(conn, id)?;
    let pending: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM mission_merges WHERE mission_id=?1)",
        params![id],
        |r| r.get(0),
    )?;
    if pending {
        return Err(StorageError::InvalidValue(format!(
            "mission {id} has a pending workspace merge"
        )));
    }
    let changed = conn.execute(
        "UPDATE missions SET archived_at=?2, updated_at=?2 WHERE id=?1 AND archived_at IS NULL",
        params![id, now],
    )?;
    if changed > 0 {
        conn.execute(
            "UPDATE mission_leases SET expires_at=0 WHERE mission_id=?1",
            params![id],
        )?;
    }
    Ok(changed > 0)
}

fn archive_adopted_fork(
    conn: &Connection,
    parent: &MissionRow,
    event: &NewMissionEvent,
) -> Result<(), StorageError> {
    let child = event.payload["child_id"].as_str().unwrap_or_default();
    let expected = event.payload["snapshot"]["lastSeq"].as_i64();
    let related: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM missions WHERE id=?1 AND parent_id=?2 AND project_id=?3)",
        params![child, parent.id, parent.project_id],
        |r| r.get(0),
    )?;
    if !related || expected != Some(last_seq(conn, child)?) {
        return Err(StorageError::InvalidValue(format!(
            "fork {child} changed while adopting"
        )));
    }
    if !archive_mission(conn, child, event.ts)? {
        return Err(StorageError::InvalidValue(format!(
            "fork {child} already archived"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionRow {
    pub id: String,
    pub project_id: String,
    pub parent_id: Option<String>,
    pub fork_seq: Option<i64>,
    pub title: String,
    pub objective: String,
    pub pipeline: String,
    pub autonomy: i64,
    pub status: String,
    pub pause_reason: Option<String>,
    pub priority: i64,
    pub policy_json: String,
    pub budget_json: String,
    pub playbook_id: Option<String>,
    pub trigger_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    pub archived_at: Option<i64>,
}

fn map_mission(r: &rusqlite::Row<'_>) -> rusqlite::Result<MissionRow> {
    Ok(MissionRow {
        id: r.get(0)?,
        project_id: r.get(1)?,
        parent_id: r.get(2)?,
        fork_seq: r.get(3)?,
        title: r.get(4)?,
        objective: r.get(5)?,
        pipeline: r.get(6)?,
        autonomy: r.get(7)?,
        status: r.get(8)?,
        pause_reason: r.get(9)?,
        priority: r.get(10)?,
        policy_json: r.get(11)?,
        budget_json: r.get(12)?,
        playbook_id: r.get(13)?,
        trigger_id: r.get(14)?,
        created_at: r.get(15)?,
        updated_at: r.get(16)?,
        finished_at: r.get(17)?,
        archived_at: r.get(18)?,
    })
}

const MISSION_COLS: &str = "id, project_id, parent_id, fork_seq, title, objective, pipeline, autonomy, status, pause_reason, priority, policy_json, budget_json, playbook_id, trigger_id, created_at, updated_at, finished_at, archived_at";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMissionEvent {
    pub seq: i64,
    pub mission_id: String,
    pub ts: i64,
    pub actor: String,
    #[serde(rename = "type")]
    pub event_type: String,
    pub payload: Value,
    pub causation: Option<i64>,
    pub correlation: Option<String>,
    pub idem_key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewMissionEvent {
    pub ts: i64,
    pub actor: String,
    pub event_type: String,
    pub payload: Value,
    pub causation: Option<i64>,
    pub correlation: Option<String>,
    pub idem_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageRow {
    pub id: String,
    pub mission_id: String,
    pub kind: String,
    pub seq: i64,
    pub status: String,
    pub iteration: i64,
    pub checkpoint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRow {
    pub id: String,
    pub mission_id: String,
    pub plan_version: i64,
    pub card: String,
    pub status: String,
    pub risk: String,
    pub verify_level: i64,
    pub attempts: i64,
    pub branch: Option<String>,
    pub est: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptRow {
    pub id: String,
    pub mission_id: String,
    pub task_id: Option<String>,
    pub stage_id: Option<String>,
    pub role: String,
    pub profile: String,
    pub model: Option<String>,
    pub variant: Option<String>,
    pub status: String,
    pub run_id: Option<String>,
    pub snap_start: Option<String>,
    pub snap_end: Option<String>,
    pub tokens: i64,
    pub cost: f64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateRow {
    pub id: String,
    pub mission_id: String,
    pub stage_id: String,
    pub seq: i64,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub attempt: i64,
    pub result: Option<String>,
    pub decided_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxRow {
    pub id: String,
    pub mission_id: String,
    pub kind: String,
    pub blocking: bool,
    pub payload: String,
    pub status: String,
    pub answer: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct MissionProjections {
    pub stages: Vec<StageRow>,
    pub tasks: Vec<TaskRow>,
    pub attempts: Vec<AttemptRow>,
    pub gates: Vec<GateRow>,
    pub inbox: Vec<InboxRow>,
}

pub(super) struct Delegation<'a> {
    pub fence: &'a forge_domain::RunFence,
    pub source: Option<(&'a str, i64)>,
}

impl Storage {
    pub fn mission_recovery_ids(&self, startup: bool) -> Result<Vec<String>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT m.id FROM missions m LEFT JOIN mission_leases l ON l.mission_id=m.id
             WHERE m.status='running' AND m.archived_at IS NULL
             AND (l.expires_at IS NULL OR (l.expires_at<=?1 AND (?2 OR l.expires_at>0 OR
                  EXISTS(SELECT 1 FROM mission_merges mm WHERE mm.mission_id=m.id))))",
        )?;
        let rows = stmt.query_map(params![now_millis(), startup], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn acquire_mission_lease(
        &self,
        id: &str,
        ttl_ms: i64,
    ) -> Result<Option<MissionLease>, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_millis();
        let previous = tx
            .query_row(
                "SELECT COALESCE(l.generation, 0), COALESCE(l.expires_at, 0)
             FROM missions m LEFT JOIN mission_leases l ON l.mission_id=m.id
             WHERE m.id=?1 AND m.status='running' AND m.archived_at IS NULL",
                params![id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        let Some((generation, expires_at)) = previous else {
            return Ok(None);
        };
        if expires_at > now {
            return Ok(None);
        }
        let lease = MissionLease {
            mission_id: id.to_string(),
            owner: LeaseId::new().to_string(),
            generation: generation + 1,
            interrupted: expires_at > 0,
        };
        tx.execute(
            "INSERT INTO mission_leases(mission_id, owner, generation, expires_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(mission_id) DO UPDATE SET owner=excluded.owner,
             generation=excluded.generation, expires_at=excluded.expires_at",
            params![id, lease.owner, lease.generation, now.saturating_add(ttl_ms.max(1))],
        )?;
        tx.commit()?;
        Ok(Some(lease))
    }

    pub fn renew_mission_lease(
        &self,
        lease: &MissionLease,
        ttl_ms: i64,
    ) -> Result<bool, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_millis();
        let changed = tx.execute(
            "UPDATE mission_leases SET expires_at=?4
             WHERE mission_id=?1 AND owner=?2 AND generation=?3 AND expires_at>?5",
            params![
                lease.mission_id,
                lease.owner,
                lease.generation,
                now.saturating_add(ttl_ms.max(1)),
                now
            ],
        )?;
        tx.commit()?;
        Ok(changed != 0)
    }

    pub fn release_mission_lease(&self, lease: &MissionLease) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        // Keep the generation. Zero denotes a clean release, a positive past deadline a crash.
        let changed = conn.execute(
            "UPDATE mission_leases SET expires_at=0
             WHERE mission_id=?1 AND owner=?2 AND generation=?3 AND expires_at>?4",
            params![
                lease.mission_id,
                lease.owner,
                lease.generation,
                now_millis()
            ],
        )?;
        Ok(changed != 0)
    }

    /// Append events and rewrite the mission's projections in one transaction.
    pub fn mission_commit(
        &self,
        mission: &MissionRow,
        events: &[NewMissionEvent],
        projections: &MissionProjections,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        self.mission_commit_inner(mission, events, projections, true, None, None, None)
    }

    /// Commits to an existing mission only; fails without writing if the mission was deleted.
    pub fn mission_commit_existing(
        &self,
        mission: &MissionRow,
        events: &[NewMissionEvent],
        projections: &MissionProjections,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        self.mission_commit_inner(mission, events, projections, false, None, None, None)
    }

    pub fn mission_commit_owned(
        &self,
        mission: &MissionRow,
        events: &[NewMissionEvent],
        lease: &MissionLease,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        self.mission_commit_with_merge(mission, events, lease, None)
    }

    pub fn mission_commit_with_merge(
        &self,
        mission: &MissionRow,
        events: &[NewMissionEvent],
        lease: &MissionLease,
        merge: Option<&MissionMerge>,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        self.mission_commit_inner(
            mission,
            events,
            &MissionProjections::default(),
            false,
            Some(lease),
            merge,
            None,
        )
    }

    pub(super) fn mission_commit_inner(
        &self,
        mission: &MissionRow,
        events: &[NewMissionEvent],
        projections: &MissionProjections,
        insert_if_missing: bool,
        lease: Option<&MissionLease>,
        merge: Option<&MissionMerge>,
        delegation: Option<Delegation<'_>>,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(lease) = lease {
            check_lease(&tx, &mission.id, lease)?;
        }
        if insert_if_missing {
            tx.execute(
                "INSERT INTO missions (id, project_id, parent_id, fork_seq, title, objective, pipeline, autonomy, status, pause_reason, priority, policy_json, budget_json, playbook_id, trigger_id, created_at, updated_at, finished_at, archived_at)\n                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)\n                 ON CONFLICT(id) DO UPDATE SET title=excluded.title, objective=excluded.objective, pipeline=excluded.pipeline, autonomy=excluded.autonomy, status=excluded.status, pause_reason=excluded.pause_reason, priority=excluded.priority, policy_json=excluded.policy_json, budget_json=excluded.budget_json, updated_at=excluded.updated_at, finished_at=excluded.finished_at, archived_at=excluded.archived_at",
                params![
                    mission.id, mission.project_id, mission.parent_id, mission.fork_seq, mission.title,
                    mission.objective, mission.pipeline, mission.autonomy, mission.status, mission.pause_reason,
                    mission.priority, mission.policy_json, mission.budget_json, mission.playbook_id, mission.trigger_id,
                    mission.created_at, mission.updated_at, mission.finished_at, mission.archived_at,
                ],
            )?;
            if let Some(link) = delegation {
                crate::run_missions::bind(&tx, mission, link.fence, link.source)?;
            }
        } else {
            if let Some(expected) = events.first().and_then(|event| event.causation) {
                if last_seq(&tx, &mission.id)? != expected {
                    return Err(StorageError::MissionConflict(mission.id.clone()));
                }
            }
            // A new fork replays historical adoption events. Only a live adoption
            // can retire its child, under the same write lock as the parent event.
            if let Some(event) = events
                .first()
                .filter(|e| e.event_type == "mission.fork_adopted")
            {
                archive_adopted_fork(&tx, mission, event)?;
            }
            let updated = tx.execute(
                "UPDATE missions SET title=?2, objective=?3, pipeline=?4, autonomy=?5, status=?6, pause_reason=?7, priority=?8, policy_json=?9, budget_json=?10, updated_at=?11, finished_at=?12, archived_at=?13 WHERE id=?1 AND archived_at IS NULL",
                params![
                    mission.id, mission.title, mission.objective, mission.pipeline, mission.autonomy,
                    mission.status, mission.pause_reason, mission.priority, mission.policy_json,
                    mission.budget_json, mission.updated_at, mission.finished_at, mission.archived_at,
                ],
            )?;
            if updated == 0 {
                return Err(StorageError::InvalidValue(format!(
                    "mission not found or already archived: {}",
                    mission.id
                )));
            }
        }
        crate::mission_merge::commit_merges(&tx, mission, events, lease, merge)?;
        if mission.status != "running" {
            tx.execute(
                "UPDATE mission_leases SET expires_at=0 WHERE mission_id=?1",
                params![mission.id],
            )?;
        }
        let mut stored = Vec::with_capacity(events.len());
        for e in events {
            tx.execute(
                "INSERT INTO mission_events (mission_id, ts, actor, type, payload, causation, correlation, idem_key) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    mission.id,
                    e.ts,
                    e.actor,
                    e.event_type,
                    e.payload.to_string(),
                    e.causation,
                    e.correlation,
                    e.idem_key,
                ],
            )?;
            let seq = tx.last_insert_rowid();
            stored.push(StoredMissionEvent {
                seq,
                mission_id: mission.id.clone(),
                ts: e.ts,
                actor: e.actor.clone(),
                event_type: e.event_type.clone(),
                payload: e.payload.clone(),
                causation: e.causation,
                correlation: e.correlation.clone(),
                idem_key: e.idem_key.clone(),
            });
        }
        // Skip rewriting the 5 legacy p_* projection tables (0 production SELECT readers)
        // unless the caller explicitly supplied projection rows.
        let has_projections = !projections.stages.is_empty()
            || !projections.tasks.is_empty()
            || !projections.attempts.is_empty()
            || !projections.gates.is_empty()
            || !projections.inbox.is_empty();
        if has_projections {
            tx.execute(
                "DELETE FROM p_stages WHERE mission_id=?1",
                params![mission.id],
            )?;
            for s in &projections.stages {
                tx.execute(
                    "INSERT INTO p_stages (id, mission_id, kind, seq, status, iteration, checkpoint) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                    params![s.id, s.mission_id, s.kind, s.seq, s.status, s.iteration, s.checkpoint],
                )?;
            }
            tx.execute(
                "DELETE FROM p_tasks WHERE mission_id=?1",
                params![mission.id],
            )?;
            for t in &projections.tasks {
                tx.execute(
                    "INSERT INTO p_tasks (id, mission_id, plan_version, card, status, risk, verify_level, attempts, branch, est) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![t.id, t.mission_id, t.plan_version, t.card, t.status, t.risk, t.verify_level, t.attempts, t.branch, t.est],
                )?;
            }
            tx.execute(
                "DELETE FROM p_attempts WHERE mission_id=?1",
                params![mission.id],
            )?;
            for a in &projections.attempts {
                tx.execute(
                    "INSERT INTO p_attempts (id, mission_id, task_id, stage_id, role, profile, model, variant, status, run_id, snap_start, snap_end, tokens, cost, started_at, ended_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
                    params![a.id, a.mission_id, a.task_id, a.stage_id, a.role, a.profile, a.model, a.variant, a.status, a.run_id, a.snap_start, a.snap_end, a.tokens, a.cost, a.started_at, a.ended_at],
                )?;
            }
            tx.execute(
                "DELETE FROM p_gates WHERE mission_id=?1",
                params![mission.id],
            )?;
            for g in &projections.gates {
                tx.execute(
                    "INSERT INTO p_gates (id, mission_id, stage_id, seq, kind, name, status, attempt, result, decided_by) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![g.id, g.mission_id, g.stage_id, g.seq, g.kind, g.name, g.status, g.attempt, g.result, g.decided_by],
                )?;
            }
            tx.execute(
                "DELETE FROM p_inbox WHERE mission_id=?1",
                params![mission.id],
            )?;
            for i in &projections.inbox {
                tx.execute(
                    "INSERT INTO p_inbox (id, mission_id, kind, blocking, payload, status, answer, created_at, answered_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![i.id, i.mission_id, i.kind, i.blocking as i64, i.payload, i.status, i.answer, i.created_at, i.answered_at],
                )?;
            }
        }
        tx.commit()?;
        drop(conn);
        self.notify_mission_change(MissionChange::State);
        Ok(stored)
    }

    pub fn mission_get(&self, id: &str) -> Result<Option<MissionRow>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {MISSION_COLS} FROM missions WHERE id=?1"),
            params![id],
            map_mission,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn mission_list(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MissionRow>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(&format!(
                "SELECT {MISSION_COLS} FROM missions WHERE project_id=?1 AND archived_at IS NULL ORDER BY updated_at DESC LIMIT ?2"
            ))?;
            let rows = stmt.query_map(params![pid, limit as i64], map_mission)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(&format!(
                "SELECT {MISSION_COLS} FROM missions WHERE archived_at IS NULL ORDER BY updated_at DESC LIMIT ?1"
            ))?;
            let rows = stmt.query_map(params![limit as i64], map_mission)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn mission_load_events(
        &self,
        mission_id: &str,
        after_seq: i64,
    ) -> Result<Vec<StoredMissionEvent>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT seq, mission_id, ts, actor, type, payload, causation, correlation, idem_key FROM mission_events WHERE mission_id=?1 AND seq>?2 ORDER BY seq",
        )?;
        let rows = stmt.query_map(params![mission_id, after_seq], |r| {
            let payload: String = r.get(5)?;
            Ok(StoredMissionEvent {
                seq: r.get(0)?,
                mission_id: r.get(1)?,
                ts: r.get(2)?,
                actor: r.get(3)?,
                event_type: r.get(4)?,
                payload: serde_json::from_str(&payload).unwrap_or(Value::Null),
                causation: r.get(6)?,
                correlation: r.get(7)?,
                idem_key: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn mission_last_seq(&self, mission_id: &str) -> Result<i64, StorageError> {
        last_seq(&self.conn.lock().unwrap(), mission_id)
    }

    pub fn check_mission_lease(&self, id: &str, lease: &MissionLease) -> Result<(), StorageError> {
        check_lease(&self.conn.lock().unwrap(), id, lease)
    }

    pub fn mission_event_by_idem(
        &self,
        idem_key: &str,
    ) -> Result<Option<StoredMissionEvent>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT seq, mission_id, ts, actor, type, payload, causation, correlation, idem_key FROM mission_events WHERE idem_key=?1",
            params![idem_key],
            |r| {
                let payload: String = r.get(5)?;
                Ok(StoredMissionEvent {
                    seq: r.get(0)?,
                    mission_id: r.get(1)?,
                    ts: r.get(2)?,
                    actor: r.get(3)?,
                    event_type: r.get(4)?,
                    payload: serde_json::from_str(&payload).unwrap_or(Value::Null),
                    causation: r.get(6)?,
                    correlation: r.get(7)?,
                    idem_key: r.get(8)?,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn mission_latest_snapshot(
        &self,
        mission_id: &str,
    ) -> Result<Option<(i64, String)>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT seq, state FROM mission_snapshots WHERE mission_id=?1 ORDER BY seq DESC LIMIT 1",
            params![mission_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn mission_save_snapshot(
        &self,
        mission_id: &str,
        seq: i64,
        state_json: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mission_snapshots (mission_id, seq, state) SELECT ?1,?2,?3 WHERE EXISTS (SELECT 1 FROM missions WHERE id=?1) ON CONFLICT(mission_id, seq) DO UPDATE SET state=excluded.state",
            params![mission_id, seq, state_json],
        )?;
        Ok(())
    }

    pub fn mission_delete(&self, mission_id: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let tx = conn.unchecked_transaction()?;
        crate::run_missions::require_standalone(&tx, mission_id)?;
        let changed = delete_mission_tx(&tx, mission_id)?;
        tx.commit()?;
        drop(conn);
        if changed {
            self.notify_mission_change(MissionChange::State);
        }
        Ok(changed)
    }

    pub fn mission_fork_adopted(
        &self,
        parent: &str,
        child: &str,
        seq: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM mission_events e JOIN missions c ON c.parent_id=e.mission_id
             WHERE e.mission_id=?1 AND c.id=?2 AND c.archived_at IS NOT NULL
             AND e.type='mission.fork_adopted' AND json_extract(e.payload,'$.child_id')=?2
             AND json_extract(e.payload,'$.snapshot.lastSeq')=?3)",
            params![parent, child, seq],
            |r| r.get(0),
        )?)
    }

    pub fn mission_archive(&self, mission_id: &str, now: i64) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = archive_mission(&tx, mission_id, now)?;
        tx.commit()?;
        drop(conn);
        if changed {
            self.notify_mission_change(MissionChange::State);
        }
        Ok(())
    }
}

impl Storage {
    pub fn mission_trace_append(
        &self,
        mission_id: &str,
        attempt_id: &str,
        ts: i64,
        kind: &str,
        tool: Option<&str>,
        text: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "INSERT INTO mission_attempt_trace(mission_id, attempt_id, ts, kind, tool, text) SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE EXISTS (SELECT 1 FROM missions WHERE id=?1)",
            params![mission_id, attempt_id, ts, kind, tool, text],
        )?;
        drop(conn);
        if changed > 0 {
            self.notify_mission_change(MissionChange::Trace);
        }
        Ok(())
    }

    pub fn mission_trace_list(
        &self,
        mission_id: &str,
        since: i64,
        limit: usize,
    ) -> Result<Vec<serde_json::Value>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, attempt_id, ts, kind, tool, text FROM mission_attempt_trace WHERE mission_id = ?1 AND id > ?2 ORDER BY id ASC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![mission_id, since, limit as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, attempt_id, ts, kind, tool, text) = r?;
            out.push(serde_json::json!({
                "id": id,
                "attemptId": attempt_id,
                "ts": ts,
                "kind": kind,
                "tool": tool,
                "text": text,
            }));
        }
        Ok(out)
    }
}

pub(super) fn delete_mission_tx(
    tx: &rusqlite::Transaction<'_>,
    mission_id: &str,
) -> Result<bool, StorageError> {
    for table in [
        "mission_events",
        "mission_snapshots",
        "mission_attempt_trace",
        "p_stages",
        "p_tasks",
        "p_attempts",
        "p_gates",
        "p_inbox",
    ] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE mission_id=?1"),
            params![mission_id],
        )?;
    }
    Ok(tx.execute("DELETE FROM missions WHERE id=?1", params![mission_id])? > 0)
}
