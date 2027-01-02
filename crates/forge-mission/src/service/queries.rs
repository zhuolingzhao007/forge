//! Reads validate the persisted cursor before reusing the bounded process cache.
use super::{MissionService, views::detail_value};
use crate::events::MissionEvent;
use crate::state::{MissionState, replay};
use forge_store::{MissionRow, StoredMissionEvent};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

const MAX_CACHED_MISSIONS: usize = 128;
// Include storage identity so independent data directories never share state.
static STATE_CACHE: LazyLock<Mutex<HashMap<(usize, String), Arc<MissionState>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl MissionService {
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

    pub(super) fn cache_put(&self, state: &MissionState) {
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
        let mut detail = detail_value(&state)?;
        if let Some((run, thread)) = self.thread_links(&[id])?.get(id) {
            detail["runId"] = json!(run);
            detail["threadId"] = json!(thread);
        }
        Ok(detail)
    }

    pub(crate) fn thread_links(
        &self,
        ids: &[&str],
    ) -> Result<HashMap<String, (String, String)>, String> {
        self.storage()
            .mission_threads(ids)
            .map_err(|e| e.to_string())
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
