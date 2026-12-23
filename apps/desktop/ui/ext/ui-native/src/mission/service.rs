use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use forge_application::Forge;
use forge_store::{
    AttemptRow, GateRow, InboxRow, MissionProjections, MissionRow, NewMissionEvent, StageRow, Storage,
    StoredMissionEvent, TaskRow,
};
use serde_json::{json, Value};

use super::decide::{decide, Command};
use super::events::MissionEvent;
use super::gates;
use super::scheduler;
use super::state::{reduce, replay, MissionState, STATUS_RUNNING};

const SNAPSHOT_INTERVAL: i64 = 200;

static NEXT_MISSION_ID: AtomicU64 = AtomicU64::new(1);

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn lock_for(id: &str) -> Arc<Mutex<()>> {
    let mut map = LOCKS.lock().unwrap();
    map.entry(id.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn new_mission_id() -> String {
    let n = NEXT_MISSION_ID.fetch_add(1, Ordering::SeqCst);
    format!("mission-{:x}-{:x}", crate::now_ms(), n)
}

pub struct MissionService {
    forge: Arc<Forge>,
}

impl MissionService {
    pub fn new(forge: &Arc<Forge>) -> Self {
        Self { forge: forge.clone() }
    }

    fn storage(&self) -> &Storage {
        self.forge.storage.as_ref()
    }

    pub fn list(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<MissionRow>, String> {
        self.storage().mission_list(project_id, limit).map_err(|e| e.to_string())
    }

    pub fn load_state(&self, id: &str) -> Result<MissionState, String> {
        let storage = self.storage();
        let (mut state, after) = match storage.mission_latest_snapshot(id).map_err(|e| e.to_string())? {
            Some((seq, json)) => (
                serde_json::from_str::<MissionState>(&json).map_err(|e| format!("invalid mission snapshot: {e}"))?,
                seq,
            ),
            None => (MissionState::default(), 0),
        };
        if state.id.is_empty() {
            state.id = id.to_string();
        }
        let stored = storage.mission_load_events(id, after).map_err(|e| e.to_string())?;
        let mut events = Vec::with_capacity(stored.len());
        for e in &stored {
            let event: MissionEvent = serde_json::from_value(e.payload.clone())
                .map_err(|err| format!("invalid mission event {}: {err}", e.seq))?;
            events.push((e.seq, e.ts, event));
        }
        state = replay(state, events);
        if state.id.is_empty() {
            return Err(format!("mission not found: {id}"));
        }
        Ok(state)
    }

    pub fn detail(&self, id: &str) -> Result<Value, String> {
        let state = self.load_state(id)?;
        let mut value = serde_json::to_value(&state).map_err(|e| e.to_string())?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert("blockingInbox".into(), json!(state.blocking_inbox() as i64));
            obj.insert("activeStageId".into(), json!(state.active_stage().map(|s| s.id.clone())));
        }
        Ok(value)
    }

    pub fn events(&self, id: &str, since: i64) -> Result<Vec<StoredMissionEvent>, String> {
        self.storage().mission_load_events(id, since).map_err(|e| e.to_string())
    }

    pub fn create(
        &self,
        project_id: String,
        title: String,
        objective: String,
        pipeline: Option<String>,
        autonomy: Option<u8>,
        policy: Value,
        budget: Value,
        actor: &str,
        idem_key: Option<&str>,
    ) -> Result<MissionState, String> {
        if let Some(key) = idem_key {
            if let Some(existing) = self.storage().mission_event_by_idem(key).map_err(|e| e.to_string())? {
                if existing.event_type != "mission.created" {
                    return Err(format!("idempotency key already used by {}", existing.event_type));
                }
                return self.load_state(&existing.mission_id);
            }
        }
        let command = Command::Create { project_id, title, objective, pipeline, autonomy, policy, budget };
        let events = decide(None, &command)?;
        let id = new_mission_id();
        let lock = lock_for(&id);
        let _guard = lock.lock().unwrap();
        let ts = crate::now_ms();
        let mut state = MissionState { id: id.clone(), ..MissionState::default() };
        for (i, event) in events.iter().enumerate() {
            reduce(&mut state, event, (i + 1) as i64, ts);
        }
        let new_events: Vec<NewMissionEvent> = events
            .iter()
            .enumerate()
            .map(|(i, event)| NewMissionEvent {
                ts,
                actor: actor.to_string(),
                event_type: event.event_type().to_string(),
                payload: serde_json::to_value(event).unwrap_or(Value::Null),
                causation: None,
                correlation: idem_key.map(str::to_string),
                idem_key: if i == 0 { idem_key.map(str::to_string) } else { None },
            })
            .collect();
        let stored = self
            .storage()
            .mission_commit(&row_from_state(&state, None), &new_events, &projections_from_state(&state))
            .map_err(|e| e.to_string())?;
        if let Some(last) = stored.last() {
            state.last_seq = last.seq;
        }
        Ok(state)
    }

    pub fn execute(&self, id: &str, command: Command, actor: &str, idem_key: Option<&str>) -> Result<MissionState, String> {
        if let Some(key) = idem_key {
            if let Some(existing) = self.storage().mission_event_by_idem(key).map_err(|e| e.to_string())? {
                if existing.mission_id != id {
                    return Err("idempotency key belongs to another mission".into());
                }
                return self.load_state(id);
            }
        }
        let lock = lock_for(id);
        let _guard = lock.lock().unwrap();
        let state = self.load_state(id)?;
        let mut events = decide(Some(&state), &command)?;
        if events.is_empty() {
            return Ok(state);
        }
        let ts = crate::now_ms();
        let mut post = state.clone();
        let mut next_seq = state.last_seq + 1;
        for event in &events {
            reduce(&mut post, event, next_seq, ts);
            next_seq += 1;
        }
        // Reconcile: schedule ready tasks (and follow-ups unlocked by merges).
        for _ in 0..16 {
            let mut extra = scheduler::reconcile_events(&post);
            if extra.is_empty() {
                extra = gates::reconcile_events(&post);
            }
            if extra.is_empty() {
                break;
            }
            for event in &extra {
                reduce(&mut post, event, next_seq, ts);
                next_seq += 1;
            }
            events.extend(extra);
        }
        let new_events: Vec<NewMissionEvent> = events
            .iter()
            .enumerate()
            .map(|(i, event)| NewMissionEvent {
                ts,
                actor: actor.to_string(),
                event_type: event.event_type().to_string(),
                payload: serde_json::to_value(event).unwrap_or(Value::Null),
                causation: if state.last_seq > 0 { Some(state.last_seq) } else { None },
                correlation: idem_key.map(str::to_string),
                idem_key: if i == 0 { idem_key.map(str::to_string) } else { None },
            })
            .collect();
        let stored = self
            .storage()
            .mission_commit(&row_from_state(&post, None), &new_events, &projections_from_state(&post))
            .map_err(|e| e.to_string())?;
        if let Some(last) = stored.last() {
            post.last_seq = last.seq;
            if post.event_count % SNAPSHOT_INTERVAL == 0 {
                let snapshot = serde_json::to_string(&post).map_err(|e| e.to_string())?;
                let _ = self.storage().mission_save_snapshot(id, post.last_seq, &snapshot);
            }
        }
        Ok(post)
    }

    /// Pause + optionally resume any mission left running by a previous process.
    /// Missions at autonomy >= L2 resume automatically; lower levels stay paused
    /// with reason `interrupted` for the user.
    pub fn recover_running(&self) -> Result<usize, String> {
        let rows = self.list(None, 1000)?;
        let mut recovered = 0;
        for row in rows.into_iter().filter(|r| r.status == STATUS_RUNNING) {
            let lock = lock_for(&row.id);
            let _guard = lock.lock().unwrap();
            let Ok(mut state) = self.load_state(&row.id) else { continue };
            if state.status != STATUS_RUNNING {
                continue;
            }
            let ts = crate::now_ms();
            let mut all_events = vec![MissionEvent::MissionPaused { reason: "interrupted".into() }];
            if state.autonomy >= 2 {
                all_events.push(MissionEvent::MissionResumed);
            }
            let mut post = state.clone();
            let mut next_seq = state.last_seq + 1;
            for event in &all_events {
                reduce(&mut post, event, next_seq, ts);
                next_seq += 1;
            }
            for _ in 0..16 {
                let mut extra = scheduler::reconcile_events(&post);
                if extra.is_empty() {
                    extra = gates::reconcile_events(&post);
                }
                if extra.is_empty() {
                    break;
                }
                for event in &extra {
                    reduce(&mut post, event, next_seq, ts);
                    next_seq += 1;
                }
                all_events.extend(extra);
            }
            let new_events: Vec<NewMissionEvent> = all_events
                .iter()
                .map(|event| NewMissionEvent {
                    ts,
                    actor: "kernel".into(),
                    event_type: event.event_type().to_string(),
                    payload: serde_json::to_value(event).unwrap_or(Value::Null),
                    causation: Some(state.last_seq),
                    correlation: None,
                    idem_key: None,
                })
                .collect();
            let stored = self
                .storage()
                .mission_commit(&row_from_state(&post, None), &new_events, &projections_from_state(&post))
                .map_err(|e| e.to_string())?;
            if let Some(last) = stored.last() {
                state.last_seq = last.seq;
            }
            recovered += 1;
        }
        Ok(recovered)
    }

    pub fn state(&self, id: &str) -> Result<MissionState, String> {
        self.load_state(id)
    }

    pub fn archive(&self, id: &str) -> Result<(), String> {
        self.storage().mission_archive(id, crate::now_ms()).map_err(|e| e.to_string())
    }
}

/// Run crash recovery once per data dir per process.
pub fn ensure_recovered(forge: &Arc<Forge>) -> Result<(), String> {
    static SEEN: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
    let key = forge.data_dir.clone();
    let first = {
        let mut seen = SEEN.lock().unwrap();
        seen.insert(key)
    };
    if first {
        MissionService::new(forge).recover_running()?;
    }
    Ok(())
}

pub fn mission_summary(row: &MissionRow) -> Value {
    json!({
        "id": row.id,
        "projectId": row.project_id,
        "parentId": row.parent_id,
        "title": row.title,
        "objective": row.objective,
        "pipeline": row.pipeline,
        "autonomy": row.autonomy,
        "status": row.status,
        "pauseReason": row.pause_reason,
        "priority": row.priority,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
        "finishedAt": row.finished_at,
    })
}

pub fn event_json(event: &StoredMissionEvent) -> Value {
    json!({
        "seq": event.seq,
        "missionId": event.mission_id,
        "ts": event.ts,
        "actor": event.actor,
        "type": event.event_type,
        "payload": event.payload,
        "causation": event.causation,
        "correlation": event.correlation,
        "idemKey": event.idem_key,
    })
}

pub fn row_from_state(state: &MissionState, archived_at: Option<i64>) -> MissionRow {
    MissionRow {
        id: state.id.clone(),
        project_id: state.project_id.clone(),
        parent_id: state.parent_id.clone(),
        fork_seq: state.fork_seq,
        title: state.title.clone(),
        objective: state.objective.clone(),
        pipeline: state.pipeline.clone(),
        autonomy: state.autonomy as i64,
        status: state.status.clone(),
        pause_reason: state.pause_reason.clone(),
        priority: state.priority,
        policy_json: state.policy.to_string(),
        budget_json: state.budget.to_string(),
        playbook_id: state.playbook_id.clone(),
        trigger_id: state.trigger_id.clone(),
        created_at: state.created_at,
        updated_at: state.updated_at,
        finished_at: state.finished_at,
        archived_at,
    }
}

pub fn projections_from_state(state: &MissionState) -> MissionProjections {
    let mid = &state.id;
    MissionProjections {
        stages: state
            .stages
            .iter()
            .map(|s| StageRow {
                id: s.id.clone(),
                mission_id: mid.clone(),
                kind: s.kind.clone(),
                seq: s.seq,
                status: s.status.clone(),
                iteration: s.iteration,
                checkpoint: s.checkpoint.clone(),
            })
            .collect(),
        tasks: state
            .tasks
            .iter()
            .map(|t| TaskRow {
                id: t.id.clone(),
                mission_id: mid.clone(),
                plan_version: t.plan_version,
                card: serde_json::to_string(&t.card).unwrap_or_default(),
                status: t.status.clone(),
                risk: t.risk.clone(),
                verify_level: t.verify_level,
                attempts: t.attempts,
                branch: t.branch.clone(),
                est: Some(t.est.to_string()),
            })
            .collect(),
        attempts: state
            .attempts
            .iter()
            .map(|a| AttemptRow {
                id: a.id.clone(),
                mission_id: mid.clone(),
                task_id: a.task_id.clone(),
                stage_id: a.stage_id.clone(),
                role: a.role.clone(),
                profile: a.profile.clone(),
                model: a.model.clone(),
                variant: a.variant.clone(),
                status: a.status.clone(),
                run_id: a.run_id.clone(),
                snap_start: a.snap_start.clone(),
                snap_end: a.snap_end.clone(),
                tokens: a.tokens,
                cost: a.cost,
                started_at: a.started_at,
                ended_at: a.ended_at,
            })
            .collect(),
        gates: state
            .gates
            .iter()
            .map(|g| GateRow {
                id: g.id.clone(),
                mission_id: mid.clone(),
                stage_id: g.stage_id.clone(),
                seq: g.seq,
                kind: g.kind.clone(),
                name: g.name.clone(),
                status: g.status.clone(),
                attempt: g.attempt,
                result: Some(g.result.to_string()),
                decided_by: g.decided_by.clone(),
            })
            .collect(),
        inbox: state
            .inbox
            .iter()
            .map(|i| InboxRow {
                id: i.id.clone(),
                mission_id: mid.clone(),
                kind: i.kind.clone(),
                blocking: i.blocking,
                payload: i.payload.to_string(),
                status: i.status.clone(),
                answer: i.answer.as_ref().map(|a| a.to_string()),
                created_at: i.created_at,
                answered_at: i.answered_at,
            })
            .collect(),
    }
}
