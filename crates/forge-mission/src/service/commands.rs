//! Commands commit their events atomically before updating caches or learning.
use super::projections::{event_rows, row_from_state};
use super::{MissionService, lock_for};
use crate::decide::{Command, decide};
use crate::events::MissionEvent;
use crate::state::{MissionState, STATUS_CANCELLED, STATUS_RUNNING, is_terminal, reduce};
use crate::{gates, now_ms, scheduler};
use forge_store::{MissionMerge, MissionProjections, StorageError};

const SNAPSHOT_INTERVAL: i64 = 200;

impl MissionService {
    pub fn execute(
        &self,
        id: &str,
        command: Command,
        actor: &str,
        idem_key: Option<&str>,
    ) -> Result<MissionState, String> {
        self.execute_inner(id, command, actor, idem_key, None)
    }

    pub(super) fn execute_inner(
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
            // A follow-up after delivery belongs to a new conversation turn. A
            // late steering event must not reopen a terminal child in parallel.
            if is_terminal(&state.status) && !self.thread_links(&[id])?.is_empty() {
                return Err("continue a delegated task through its conversation".into());
            }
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

    pub(super) fn commit_events(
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
        let new_events = event_rows(
            &events,
            actor,
            ts,
            (state.last_seq > 0).then_some(state.last_seq),
            idem_key,
        );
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
            crate::learning::after_mission_events(self, &post, &events);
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

    pub(super) fn recover_interrupted(&self, id: &str) -> Result<bool, String> {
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
}

/// Schedule ready tasks and advance gates until the events settle.
pub(super) fn reconcile(
    post: &mut MissionState,
    events: &mut Vec<MissionEvent>,
    next_seq: &mut i64,
    ts: i64,
) {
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
