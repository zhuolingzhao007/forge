use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use forge_application::Forge;
use forge_store::{
    AttemptRow, GateRow, InboxRow, MissionLease, MissionMerge, MissionProjections, MissionRow,
    NewMissionEvent, StageRow, Storage, StorageError, StoredMissionEvent, TaskRow,
};
use serde_json::{json, Value};

use super::decide::{decide, Command};
use super::events::MissionEvent;
use super::gates;
use super::scheduler;
use super::state::{
    is_failure_inbox, is_terminal, reduce, replay, MissionState, STATUS_CANCELLED, STATUS_RUNNING,
};
use crate::now_ms;

pub const MISSION_LEASE_TTL_MS: i64 = 30_000;
const SNAPSHOT_INTERVAL: i64 = 200;
const MAX_CACHED_MISSIONS: usize = 128;

static NEXT_MISSION_ID: AtomicU64 = AtomicU64::new(1);

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Validate the cached event sequence against the database, including writes by another host.
static STATE_CACHE: LazyLock<Mutex<HashMap<(usize, String), Arc<MissionState>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn lock_for(id: &str) -> Arc<Mutex<()>> {
    let mut map = LOCKS.lock().unwrap();
    map.entry(id.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn new_mission_id() -> String {
    let n = NEXT_MISSION_ID.fetch_add(1, Ordering::SeqCst);
    format!(
        "mission-{:x}-{:x}-{:x}",
        crate::now_ms(),
        std::process::id(),
        n
    )
}

pub struct MissionService {
    forge: Arc<Forge>,
    lease: Option<MissionLease>,
}

impl Drop for MissionService {
    fn drop(&mut self) {
        if let Some(lease) = &self.lease {
            let _ = self.storage().release_mission_lease(lease);
        }
    }
}

impl MissionService {
    pub fn new(forge: &Arc<Forge>) -> Self {
        Self {
            forge: forge.clone(),
            lease: None,
        }
    }

    /// Bind all worker reads and writes to a single execution generation.
    pub fn claim(forge: &Arc<Forge>, id: &str) -> Result<Option<Self>, String> {
        let Some(lease) = forge
            .storage
            .acquire_mission_lease(id, MISSION_LEASE_TTL_MS)
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let interrupted = lease.interrupted;
        let mut service = Self {
            forge: forge.clone(),
            lease: Some(lease),
        };
        if interrupted {
            match service.recover_interrupted(id) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(error) => {
                    // Preserve the interrupted marker for the next recovery pass.
                    service.lease.take();
                    return Err(error);
                }
            }
        }
        Ok(Some(service))
    }

    pub fn renew(&self) -> Result<bool, String> {
        let lease = self
            .lease
            .as_ref()
            .ok_or("mission has no execution lease")?;
        self.storage()
            .renew_mission_lease(lease, MISSION_LEASE_TTL_MS)
            .map_err(|e| e.to_string())
    }

    pub fn check_execution(&self, id: &str) -> Result<(), String> {
        let lease = self
            .lease
            .as_ref()
            .ok_or("mission has no execution lease")?;
        self.storage()
            .check_mission_lease(id, lease)
            .map_err(|e| e.to_string())
    }

    /// Pin the verified slot contents in the same transaction as AttemptSubmitted.
    pub fn submit_merge(
        &self,
        submit: Command,
        workspace: forge_store::WorkspaceMerge,
    ) -> Result<MissionMerge, String> {
        let lease = self.lease.as_ref().ok_or("missing execution lease")?;
        let Command::SubmitAttempt {
            attempt_id,
            changed_files,
            ..
        } = &submit
        else {
            return Err("expected a submission".into());
        };
        if !workspace
            .files
            .iter()
            .map(|f| &f.path)
            .eq(changed_files.iter())
        {
            return Err("merge paths differ from submission".into());
        }
        let merge = MissionMerge {
            mission_id: lease.mission_id.clone(),
            attempt_id: attempt_id.clone(),
            project_id: self.state(&lease.mission_id)?.project_id,
            generation: lease.generation,
            workspace,
        };
        let state = self.execute_inner(&lease.mission_id, submit, "runner", None, Some(&merge))?;
        self.check_merge(&state, &merge)?;
        Ok(merge)
    }

    pub fn check_merge(&self, state: &MissionState, merge: &MissionMerge) -> Result<(), String> {
        let lease = self.lease.as_ref().ok_or("missing execution lease")?;
        let attempt = state
            .attempts
            .iter()
            .find(|a| a.id == merge.attempt_id)
            .ok_or("merge attempt missing")?;
        let digest = merge.id().map_err(|e| e.to_string())?.to_hex();
        if state.id != lease.mission_id
            || merge.mission_id != state.id
            || merge.project_id != state.project_id
            || merge.generation <= 0
            || merge.generation > lease.generation
            || attempt.merge_id.as_ref() != Some(&digest)
            || !merge
                .workspace
                .files
                .iter()
                .map(|f| &f.path)
                .eq(attempt.changed_files.iter())
        {
            return Err("merge identity mismatch".into());
        }
        let task = state
            .tasks
            .iter()
            .find(|t| Some(&t.id) == attempt.task_id.as_ref())
            .ok_or("merge task missing")?;
        crate::guard::check_changes(
            &attempt.profile,
            &task.card.write_scope,
            &attempt.changed_files,
            &scheduler::locked_patterns(state),
        )?;
        decide(
            Some(state),
            &Command::AcceptAttempt {
                attempt_id: merge.attempt_id.clone(),
            },
        )?;
        Ok(())
    }

    pub fn accept_merge(&self, merge: &MissionMerge) -> Result<MissionState, String> {
        self.execute_inner(
            &merge.mission_id,
            Command::AcceptAttempt {
                attempt_id: merge.attempt_id.clone(),
            },
            "runner",
            None,
            Some(merge),
        )
    }

    pub fn check_attempt(&self, id: &str, attempt_id: &str) -> Result<(), String> {
        let state = self.state(id)?;
        if state.status != STATUS_RUNNING
            || !state
                .attempts
                .iter()
                .any(|a| a.id == attempt_id && matches!(a.status.as_str(), "running" | "takeover"))
        {
            return Err(format!(
                "mission {id} attempt {attempt_id} no longer active"
            ));
        }
        Ok(())
    }

    pub(crate) fn forge(&self) -> &Arc<Forge> {
        &self.forge
    }

    pub(crate) fn storage(&self) -> &Storage {
        self.forge.storage.as_ref()
    }

    pub fn list(&self, project_id: Option<&str>, limit: usize) -> Result<Vec<MissionRow>, String> {
        self.storage()
            .mission_list(project_id, limit)
            .map_err(|e| e.to_string())
    }

    fn cache_key(&self, id: &str) -> (usize, String) {
        (Arc::as_ptr(&self.forge.storage) as usize, id.to_string())
    }

    fn current_seq(&self, id: &str) -> Result<i64, String> {
        if self.lease.is_some() {
            self.check_execution(id)?;
        }
        let seq = self
            .storage()
            .mission_last_seq(id)
            .map_err(|e| e.to_string())?;
        if seq == 0 {
            return Err(format!("mission not found: {id}"));
        }
        Ok(seq)
    }

    fn cached_state(&self, id: &str) -> Result<Option<Arc<MissionState>>, String> {
        let seq = self.current_seq(id)?;
        let map = STATE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        Ok(map
            .get(&self.cache_key(id))
            .filter(|st| st.last_seq == seq)
            .cloned())
    }

    fn cache_put(&self, state: &MissionState) {
        let key = self.cache_key(&state.id);
        let mut map = STATE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= MAX_CACHED_MISSIONS && !map.contains_key(&key) {
            map.clear();
        }
        map.insert(key, Arc::new(state.clone()));
    }

    pub fn invalidate_cache(&self, id: &str) {
        let key = self.cache_key(id);
        if let Ok(mut map) = STATE_CACHE.lock() {
            map.remove(&key);
        }
    }

    pub fn load_state(&self, id: &str) -> Result<MissionState, String> {
        if let Some(cached) = self.cached_state(id)? {
            return Ok((*cached).clone());
        }
        let state = self.load_state_from_storage(id)?;
        self.cache_put(&state);
        Ok(state)
    }

    fn load_state_from_storage(&self, id: &str) -> Result<MissionState, String> {
        let storage = self.storage();
        if storage
            .mission_get(id)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err(format!("mission not found: {id}"));
        }
        let (mut state, after) = match storage
            .mission_latest_snapshot(id)
            .map_err(|e| e.to_string())?
        {
            Some((seq, json)) => {
                let snapshot = serde_json::from_str::<MissionState>(&json)
                    .map_err(|e| format!("invalid mission snapshot: {e}"))?;
                if snapshot.id != id {
                    return Err(format!(
                        "invalid mission snapshot: snapshot id {} does not match {id}",
                        snapshot.id
                    ));
                }
                if snapshot.last_seq != seq {
                    return Err(format!(
                        "invalid mission snapshot: seq {} does not match state {}",
                        seq, snapshot.last_seq
                    ));
                }
                (snapshot, seq)
            }
            None => (MissionState::default(), 0),
        };
        let stored = storage
            .mission_load_events(id, after)
            .map_err(|e| e.to_string())?;
        if after == 0 {
            let Some(first) = stored.first() else {
                return Err(format!("mission not found: {id}"));
            };
            let first_event: MissionEvent = serde_json::from_value(first.payload.clone())
                .map_err(|err| format!("invalid mission event {}: {err}", first.seq))?;
            if !matches!(
                first_event,
                MissionEvent::MissionCreated { .. } | MissionEvent::MissionForked { .. }
            ) {
                return Err(format!(
                    "invalid mission history for {id}: first event is not a mission creation"
                ));
            }
            state.id = id.to_string();
        }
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
        detail_value(&state)
    }

    /// Unchanged polls only read the indexed cursor, even after cache eviction.
    pub fn detail_if_changed(&self, id: &str, since_seq: Option<i64>) -> Result<Value, String> {
        if let Some(seq) = since_seq {
            if self.current_seq(id)? == seq {
                return Ok(json!({ "changed": false, "lastSeq": seq }));
            }
        }
        let mut val = self.detail(id)?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("changed".into(), json!(true));
        }
        Ok(val)
    }

    pub fn events(&self, id: &str, since: i64) -> Result<Vec<StoredMissionEvent>, String> {
        self.current_seq(id)?;
        self.storage()
            .mission_load_events(id, since)
            .map_err(|e| e.to_string())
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
        self.create_inner(project_id, title, objective, pipeline, autonomy, policy, budget, actor, idem_key, false)
    }

    /// Create a mission that is already running, in one commit: no draft can be left behind.
    pub fn create_started(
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
        self.create_inner(project_id, title, objective, pipeline, autonomy, policy, budget, actor, idem_key, true)
    }

    fn create_inner(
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
        start: bool,
    ) -> Result<MissionState, String> {
        if let Some(key) = idem_key {
            if let Some(existing) = self
                .storage()
                .mission_event_by_idem(key)
                .map_err(|e| e.to_string())?
            {
                if existing.event_type != "mission.created" {
                    return Err(format!(
                        "idempotency key already used by {}",
                        existing.event_type
                    ));
                }
                return self.load_state(&existing.mission_id);
            }
        }
        let command = Command::Create {
            project_id,
            title,
            objective,
            pipeline,
            autonomy,
            policy,
            budget,
        };
        let mut events = decide(None, &command)?;
        let id = new_mission_id();
        let lock = lock_for(&id);
        let _guard = lock.lock().unwrap();
        let ts = crate::now_ms();
        let mut state = MissionState {
            id: id.clone(),
            ..MissionState::default()
        };
        let mut next_seq = 1;
        for event in &events {
            reduce(&mut state, event, next_seq, ts);
            next_seq += 1;
        }
        if start {
            let started = decide(Some(&state), &Command::Start)?;
            for event in &started {
                reduce(&mut state, event, next_seq, ts);
                next_seq += 1;
            }
            events.extend(started);
            reconcile(&mut state, &mut events, &mut next_seq, ts);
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
                idem_key: if i == 0 {
                    idem_key.map(str::to_string)
                } else {
                    None
                },
            })
            .collect();
        let stored = self
            .storage()
            .mission_commit(
                &row_from_state(&state, None),
                &new_events,
                &MissionProjections::default(),
            )
            .map_err(|e| e.to_string())?;
        if let Some(last) = stored.last() {
            state.last_seq = last.seq;
        }
        self.cache_put(&state);
        Ok(state)
    }

    pub fn execute(
        &self,
        id: &str,
        command: Command,
        actor: &str,
        idem_key: Option<&str>,
    ) -> Result<MissionState, String> {
        self.execute_inner(id, command, actor, idem_key, None)
    }

    fn execute_inner(
        &self,
        id: &str,
        command: Command,
        actor: &str,
        idem_key: Option<&str>,
        merge: Option<&MissionMerge>,
    ) -> Result<MissionState, String> {
        let lock = lock_for(id);
        let _guard = lock.lock().unwrap();
        // Another host may have answered an Inbox item after we read the state.
        let mut retries = 2;
        loop {
            if let Some(key) = idem_key {
                if let Some(existing) = self
                    .storage()
                    .mission_event_by_idem(key)
                    .map_err(|e| e.to_string())?
                {
                    if existing.mission_id != id {
                        return Err("idempotency key belongs to another mission".into());
                    }
                    return self.load_state(id);
                }
            }
            let state = self.load_state(id)?;
            let mut events = decide(Some(&state), &command)?;
            let mut intent = None;
            let mut rejection = None;
            match (events.first_mut(), merge) {
                (Some(MissionEvent::AttemptSubmitted { merge_id, .. }), Some(m)) => {
                    *merge_id = Some(m.id().map_err(|e| e.to_string())?.to_hex());
                    intent = Some(m);
                }
                (Some(MissionEvent::AttemptRejected { attempt_id, reason }), _)
                    if self.lease.is_some() && matches!(command, Command::SubmitAttempt { .. }) =>
                {
                    // The runner cannot accept or retry a policy rejection. Pause atomically
                    // with it, after releasing this attempt's reservation exactly once.
                    let message = format!("提交 {attempt_id} 被拒绝：{reason}");
                    let mut rejected = state.clone();
                    let ts = now_ms();
                    for (index, event) in events.iter().enumerate() {
                        reduce(&mut rejected, event, state.last_seq + index as i64 + 1, ts);
                    }
                    events.extend(decide(
                        Some(&rejected),
                        &Command::Pause {
                            reason: Some(message.clone()),
                        },
                    )?);
                    rejection = Some(message);
                }
                (Some(MissionEvent::AttemptAccepted { attempt_id }), _) => {
                    if let Some(m) = merge {
                        self.check_merge(&state, m)?;
                        intent = Some(m);
                    } else if state
                        .attempts
                        .iter()
                        .any(|a| a.id == *attempt_id && a.pending_merge())
                    {
                        return Err("workspace merge still pending".into());
                    }
                }
                _ => {}
            }
            match self.commit_events(state, events, actor, idem_key, intent) {
                Err(StorageError::MissionConflict(_)) if retries > 0 => retries -= 1,
                Err(error) => return Err(error.to_string()),
                Ok(post) => return rejection.map_or(Ok(post), Err),
            }
        }
    }

    fn commit_events(
        &self,
        state: MissionState,
        mut events: Vec<MissionEvent>,
        actor: &str,
        idem_key: Option<&str>,
        merge: Option<&MissionMerge>,
    ) -> Result<MissionState, StorageError> {
        let id = &state.id;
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
        reconcile(&mut post, &mut events, &mut next_seq, ts);
        // Gate feedback and reconciliation can also roll back or end a mission.
        // Only explicit cancellation and confirmed installation retire a pending batch.
        for pending in state.attempts.iter().filter(|a| a.pending_merge()) {
            if post.status == STATUS_CANCELLED || merge.is_some_and(|m| m.attempt_id == pending.id)
            {
                continue;
            }
            let submitted = post
                .attempts
                .iter()
                .any(|a| a.id == pending.id && a.pending_merge() && a.merge_id == pending.merge_id);
            let verifying = post
                .tasks
                .iter()
                .any(|t| Some(&t.id) == pending.task_id.as_ref() && t.status == "verifying");
            if is_terminal(&post.status) || !submitted || !verifying {
                return Err(StorageError::InvalidValue(format!(
                    "attempt {} has a pending workspace merge",
                    pending.id
                )));
            }
        }
        let new_events: Vec<NewMissionEvent> = events
            .iter()
            .enumerate()
            .map(|(i, event)| NewMissionEvent {
                ts,
                actor: actor.to_string(),
                event_type: event.event_type().to_string(),
                payload: serde_json::to_value(event).unwrap_or(Value::Null),
                causation: if state.last_seq > 0 {
                    Some(state.last_seq)
                } else {
                    None
                },
                correlation: idem_key.map(str::to_string),
                idem_key: if i == 0 {
                    idem_key.map(str::to_string)
                } else {
                    None
                },
            })
            .collect();
        let pre_event_count = state.event_count;
        let row = row_from_state(&post, None);
        let result = match &self.lease {
            Some(lease) => {
                self.storage()
                    .mission_commit_with_merge(&row, &new_events, lease, merge)
            }
            None => self.storage().mission_commit_existing(
                &row,
                &new_events,
                &MissionProjections::default(),
            ),
        };
        let stored = match result {
            Ok(stored) => stored,
            Err(e) => {
                self.invalidate_cache(id);
                return Err(e);
            }
        };
        if let Some(last) = stored.last() {
            post.last_seq = last.seq;
            self.cache_put(&post);
            super::learning::after_mission_events(self, &post, &events);
            // Persist snapshot whenever event_count crosses a SNAPSHOT_INTERVAL boundary
            // (fixing modulo skip on multi-event batch commits).
            if post.event_count / SNAPSHOT_INTERVAL > pre_event_count / SNAPSHOT_INTERVAL {
                if let Ok(snapshot) = serde_json::to_string(&post) {
                    let _ = self
                        .storage()
                        .mission_save_snapshot(id, post.last_seq, &snapshot);
                }
            }
        } else {
            self.cache_put(&post);
        }
        Ok(post)
    }

    fn recover_interrupted(&self, id: &str) -> Result<bool, String> {
        let lock = lock_for(id);
        let _guard = lock.lock().unwrap();
        let state = self.load_state(id)?;
        if state.status != STATUS_RUNNING
            || !state.attempts.iter().any(|a| {
                matches!(
                    a.status.as_str(),
                    "queued" | "running" | "takeover" | "submitted"
                )
            })
        {
            return Ok(state.status == STATUS_RUNNING);
        }
        // A pre-journal submission with writes may already have reached the root.
        let legacy = state.attempts.iter().any(|a| {
            a.status == "submitted" && a.merge_id.is_none() && !a.changed_files.is_empty()
        });
        let mut events = decide(
            Some(&state),
            &Command::Pause {
                reason: Some(if legacy {
                    "中断的提交缺少合并清单，请检查工作区后继续".into()
                } else {
                    "interrupted".into()
                }),
            },
        )?;
        if state.autonomy >= 2 && !legacy {
            events.push(MissionEvent::MissionResumed);
        }
        let recovered = self
            .commit_events(state, events, "kernel", None, None)
            .map_err(|e| e.to_string())?;
        Ok(recovered.status == STATUS_RUNNING)
    }

    pub fn state(&self, id: &str) -> Result<MissionState, String> {
        self.load_state(id)
    }

    pub fn archive(&self, id: &str) -> Result<(), String> {
        self.invalidate_cache(id);
        self.storage()
            .mission_archive(id, crate::now_ms())
            .map_err(|e| e.to_string())
    }
}

/// Schedule ready tasks and advance gates until the events settle.
fn reconcile(post: &mut MissionState, events: &mut Vec<MissionEvent>, next_seq: &mut i64, ts: i64) {
    for _ in 0..16 {
        let mut extra = scheduler::reconcile_events(post);
        if extra.is_empty() {
            extra = gates::reconcile_events(post);
        }
        if extra.is_empty() {
            break;
        }
        for event in &extra {
            reduce(post, event, *next_seq, ts);
            *next_seq += 1;
        }
        events.extend(extra);
    }
}

fn detail_value(state: &MissionState) -> Result<Value, String> {
    let mut value = serde_json::to_value(state).map_err(|e| e.to_string())?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("blockingInbox".into(), json!(state.blocking_inbox() as i64));
        obj.insert(
            "activeStageId".into(),
            json!(state.active_stage().map(|s| s.id.clone())),
        );
        obj.insert("attention".into(), json!(state.attention()));
        if let Some(items) = obj.get_mut("inbox").and_then(Value::as_array_mut) {
            for (value, item) in items.iter_mut().zip(&state.inbox) {
                if item.status == "open" && is_failure_inbox(&item.kind) {
                    let task = item.payload.get("taskId").and_then(Value::as_str);
                    value["actions"] = match task.is_some_and(|t| state.can_skip(t)) {
                        true => json!(["retry", "skip"]),
                        false => json!(["retry"]),
                    };
                }
            }
        }
    }
    Ok(value)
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

impl MissionService {
    /// §8.4 what-if fork: copy the parent's event stream into a child mission with an
    /// independent budget share and a variant tag, then continue independently.
    pub fn fork(
        &self,
        parent_id: &str,
        at_stage_id: Option<String>,
        variant: String,
        reason: Option<String>,
    ) -> Result<MissionState, String> {
        if !matches!(
            variant.as_str(),
            "plan_override" | "model_override" | "constraint_change"
        ) {
            return Err(format!("unsupported fork variant: {variant}"));
        }
        let lock = lock_for(parent_id);
        let _guard = lock.lock().unwrap();
        let storage = self.storage();
        let rows = storage
            .mission_list(None, 1000)
            .map_err(|e| e.to_string())?;
        let children: Vec<_> = rows
            .iter()
            .filter(|r| r.parent_id.as_deref() == Some(parent_id))
            .collect();
        let active_children = children.iter().filter(|r| r.archived_at.is_none()).count();
        if active_children >= 3 {
            return Err("fork limit reached (max 3 active forks)".into());
        }
        let parent_state = self.load_state(parent_id)?;
        parent_state.require_forkable()?;
        if let Some(target) = &at_stage_id {
            if !parent_state
                .stages
                .iter()
                .any(|s| &s.id == target && s.status == "passed")
            {
                return Err(format!("fork stage must be a passed stage: {target}"));
            }
        }
        let fork_seq = children
            .iter()
            .filter_map(|r| r.fork_seq)
            .max()
            .unwrap_or(0)
            + 1;
        let parent_events = storage
            .mission_load_events(parent_id, 0)
            .map_err(|e| e.to_string())?;
        if parent_events.is_empty() {
            return Err(format!("parent mission has no events: {parent_id}"));
        }
        if parent_events.last().map(|e| e.seq) != Some(parent_state.last_seq) {
            return Err(format!("parent mission {parent_id} changed while forking"));
        }
        let child_id = new_mission_id();
        let mut child = MissionState {
            id: child_id.clone(),
            ..Default::default()
        };
        for e in &parent_events {
            let ev: MissionEvent = serde_json::from_value(e.payload.clone())
                .map_err(|err| format!("invalid parent event {}: {err}", e.seq))?;
            reduce(&mut child, &ev, e.seq, e.ts);
        }
        child.id = child_id.clone();
        let shared_budget = if let Some(max) = parent_state.budget_ledger.max_cost_usd {
            let remaining = (max
                - parent_state.budget_ledger.spent_cost_usd
                - parent_state.budget_ledger.reserved_cost_usd)
                .max(0.0);
            let share = (remaining * 0.25 * 100.0).round() / 100.0;
            let mut b = if parent_state.budget.is_object() {
                parent_state.budget.clone()
            } else {
                json!({})
            };
            b["maxCostUsd"] = json!(share);
            b["costUsd"] = json!(share);
            b
        } else {
            parent_state.budget.clone()
        };
        let ts = now_ms();
        let fork_event = MissionEvent::MissionForked {
            parent_id: parent_id.to_string(),
            fork_seq,
            variant,
            reason,
            at_stage_id,
            budget: shared_budget,
        };
        let next_seq = parent_events.last().map(|e| e.seq).unwrap_or(0) + 1;
        reduce(&mut child, &fork_event, next_seq, ts);
        child.created_at = ts;
        child.updated_at = ts;
        let mut new_events: Vec<NewMissionEvent> = parent_events
            .iter()
            .map(|e| NewMissionEvent {
                ts: e.ts,
                actor: e.actor.clone(),
                event_type: e.event_type.clone(),
                payload: e.payload.clone(),
                idem_key: None,
                causation: None,
                correlation: None,
            })
            .collect();
        new_events.push(NewMissionEvent {
            ts,
            actor: "user".into(),
            event_type: fork_event.event_type().to_string(),
            payload: serde_json::to_value(&fork_event).map_err(|e| e.to_string())?,
            idem_key: None,
            causation: None,
            correlation: None,
        });
        let row = row_from_state(&child, None);
        let stored = storage
            .mission_commit(&row, &new_events, &MissionProjections::default())
            .map_err(|e| e.to_string())?;
        if let Some(last) = stored.last() {
            child.last_seq = last.seq;
        }
        self.cache_put(&child);
        Ok(child)
    }

    /// §8.4 adopt a fork: copy the child's progress into the parent and archive the child.
    pub fn adopt_fork(&self, child_id: &str) -> Result<MissionState, String> {
        let child = self.load_state(child_id)?;
        let parent_id = child
            .parent_id
            .clone()
            .ok_or_else(|| "mission is not a fork".to_string())?;
        let snapshot = serde_json::to_value(&child).map_err(|e| e.to_string())?;
        let result = self.execute(
            &parent_id,
            Command::AdoptFork {
                child_id: child_id.to_string(),
                snapshot,
            },
            "user",
            None,
        );
        // A repeated adoption, including a legacy one without an idempotency key,
        // returns current parent progress. A manually archived fork is different.
        if result.is_err()
            && self
                .storage()
                .mission_fork_adopted(&parent_id, child_id, child.last_seq)
                .map_err(|e| e.to_string())?
        {
            return self.load_state(&parent_id);
        }
        result
    }

    pub fn compare(&self, parent_id: &str, child_id: &str) -> Result<Value, String> {
        let p = self.load_state(parent_id)?;
        let c = self.load_state(child_id)?;
        let summarize = |s: &MissionState| {
            json!({
                "id": s.id,
                "status": s.status,
                "planVersion": s.plan_version,
                "tasks": s.tasks.len(),
                "mergedTasks": s.tasks.iter().filter(|t| t.status == "merged").count(),
                "attempts": s.attempts.len(),
                "spentCostUsd": s.budget_ledger.spent_cost_usd,
                "findings": s.findings.len(),
                "regressionTests": s.regression_tests.len(),
            })
        };
        Ok(json!({
            "parent": summarize(&p),
            "child": summarize(&c),
            "delta": {
                "planVersion": c.plan_version - p.plan_version,
                "tasks": c.tasks.len() as i64 - p.tasks.len() as i64,
                "spentCostUsd": c.budget_ledger.spent_cost_usd - p.budget_ledger.spent_cost_usd,
            }
        }))
    }
}
