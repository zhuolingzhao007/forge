use super::*;

impl MissionService {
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
        self.create_inner(
            project_id, title, objective, pipeline, autonomy, policy, budget, actor, idem_key,
            false, None,
        )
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
        self.create_inner(
            project_id, title, objective, pipeline, autonomy, policy, budget, actor, idem_key,
            true, None,
        )
    }

    pub(crate) fn create_inner(
        &self,
        project_id: String,
        title: String,
        objective: String,
        pipeline: Option<String>,
        autonomy: Option<u8>,
        mut policy: Value,
        budget: Value,
        actor: &str,
        idem_key: Option<&str>,
        start: bool,
        delegation: Option<crate::delegation::Handoff<'_>>,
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
        policy = crate::org::with_org_snapshot(&self.forge().storage, policy)?;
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
            if let Some(link) = &delegation {
                if !link.cards.is_empty() {
                    let added = decide(
                        Some(&state),
                        &Command::AddTasks {
                            plan_version: 1,
                            tasks: link.cards.clone(),
                        },
                    )?;
                    for event in &added {
                        reduce(&mut state, event, next_seq, ts);
                        next_seq += 1;
                    }
                    events.extend(added);
                }
            }
            reconcile(&mut state, &mut events, &mut next_seq, ts);
            // Reuse a human approval only for an exact import. Replanning and
            // strict confirmation still have an independent review step.
            if delegation
                .as_ref()
                .is_some_and(|link| !link.cards.is_empty())
                && crate::pipeline::confirm_mode(&state) == "key"
            {
                if let Some(gate) = state
                    .gates
                    .iter()
                    .find(|gate| gate.name == "plan_approval" && gate.status == "waiting_human")
                {
                    let approved = decide(
                        Some(&state),
                        &Command::DecideGate {
                            gate_id: gate.id.clone(),
                            decision: "pass".into(),
                            result: Some(json!({"approvedInConversation": true})),
                            decided_by: "user".into(),
                        },
                    )?;
                    for event in &approved {
                        reduce(&mut state, event, next_seq, ts);
                        next_seq += 1;
                    }
                    events.extend(approved);
                    reconcile(&mut state, &mut events, &mut next_seq, ts);
                }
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
                causation: None,
                correlation: idem_key.map(str::to_string),
                idem_key: if i == 0 {
                    idem_key.map(str::to_string)
                } else {
                    None
                },
            })
            .collect();
        let row = row_from_state(&state, None);
        let stored = match delegation {
            Some(link) => self.storage().commit_delegation(
                &row,
                &new_events,
                &projections_from_state(&state),
                link.fence,
                link.source.map(|s| (s.run_id.as_str(), s.revision)),
            ),
            None => {
                self.storage()
                    .mission_commit(&row, &new_events, &MissionProjections::default())
            }
        }
        .map_err(|e| e.to_string())?;
        if let Some(last) = stored.last() {
            state.last_seq = last.seq;
        }
        self.cache_put(&state);
        Ok(state)
    }
}
