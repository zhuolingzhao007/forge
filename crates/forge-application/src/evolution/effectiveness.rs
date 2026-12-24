//! Effect of promotions measured from stored runs/observations/events: did the
//! targeted waste actually go down after the change became active?

use super::*;
use std::collections::{BTreeSet, HashMap};

const IMPROVED_THRESHOLD: f32 = -20.0;
const REGRESSED_THRESHOLD: f32 = 20.0;
/// Minimum runs after a promotion before a verdict (and rollback suggestion)
/// is reported, so a single noisy run never triggers a rollback recommendation.
const MIN_RUNS_FOR_VERDICT: u32 = 2;

impl EvolutionService {
    /// Before/after effect of recent promotions. For promotions linked to an
    /// observation kind (knowledge scope / auto proposals / evidence snapshot),
    /// compares occurrences per run before and after the promotion timestamp.
    pub fn effectiveness(
        &self,
        limit: usize,
    ) -> Result<Vec<EvolutionEffectivenessRow>, ForgeError> {
        self.effectiveness_for_project(None, limit)
    }

    /// Effect of promotions scoped to a project: only promotions applied to
    /// that project and only observations/events from that project's runs.
    pub fn effectiveness_for_project(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionEffectivenessRow>, ForgeError> {
        let limit = limit.max(1);
        let promotions = self.storage.list_promotions(limit * 3)?;
        let observations = self.storage.list_observations(None, None, 1_000_000)?;
        let events = self.storage.list_events(None, 0, 5_000)?;
        let pid_filter = project_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "global");
        let run_projects: HashMap<String, String> = self
            .storage
            .list_recent_runs_with_project(10_000)
            .unwrap_or_default()
            .into_iter()
            .map(|(run, _, _)| (run.id.to_string(), run.project_id.to_string()))
            .collect();
        let obs_project = |obs: &Observation| -> Option<String> {
            if let Some(p) = obs
                .context
                .get("project_id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty() && *s != "global")
            {
                return Some(p.to_string());
            }
            run_projects.get(obs.run_id.as_str()).cloned()
        };
        let experiences: HashMap<String, Experience> = self
            .storage
            .list_experiences(None, 1_000)?
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();
        let scoped_events: Vec<&forge_store::EventRecord> = events
            .iter()
            .filter(|ev| {
                pid_filter
                    .map(|pid| {
                        ev.project_id.as_deref() == Some(pid)
                            || ev
                                .run_id
                                .as_deref()
                                .and_then(|rid| run_projects.get(rid))
                                .map(|p| p.as_str())
                                == Some(pid)
                    })
                    .unwrap_or(true)
            })
            .collect();
        let scoped_obs: Vec<&Observation> = observations
            .iter()
            .filter(|o| {
                pid_filter
                    .map(|pid| obs_project(o).as_deref() == Some(pid))
                    .unwrap_or(true)
            })
            .collect();
        let mut applied_counts: HashMap<String, u32> = HashMap::new();
        for event in &scoped_events {
            if event.event_type != "evolution.applied" {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(&event.payload_json) {
                for id in value
                    .get("experienceIds")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                {
                    *applied_counts.entry(id.to_string()).or_insert(0) += 1;
                }
            }
        }

        let mut rows = Vec::new();
        for promotion in promotions.into_iter().filter(|p| p.decision == "promoted") {
            if rows.len() >= limit {
                break;
            }
            let experience = experiences.get(&promotion.target_id);
            if let Some(pid) = pid_filter {
                let scope_pid = if promotion
                    .evidence_json
                    .get("scope_kind")
                    .and_then(|v| v.as_str())
                    == Some("project")
                {
                    promotion
                        .evidence_json
                        .get("scope_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                } else {
                    experience
                        .and_then(|e| serde_json::from_str::<Value>(&e.scope_json).ok())
                        .and_then(|s| {
                            s.get("projectId")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                        })
                        .filter(|s| !s.is_empty() && s != "global")
                };
                if scope_pid.as_deref().is_some() && scope_pid.as_deref() != Some(pid) {
                    continue;
                }
            }
            let title = experience
                .map(|e| e.title.clone())
                .or_else(|| {
                    promotion
                        .evidence_json
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| promotion.target_id.clone());
            let observation_kind = promotion
                .evidence_json
                .get("observation_kind")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    experience
                        .and_then(|e| serde_json::from_str::<Value>(&e.scope_json).ok())
                        .and_then(|scope| {
                            scope
                                .get("observation_kind")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                        })
                })
                .unwrap_or_default();

            let start = promotion.created_at;
            let end = promotion.rolled_back_at.unwrap_or(i64::MAX);
            // Denominator: distinct runs that actually produced observation
            // data in the window (not all DB runs, which mixes unobserved runs,
            // other projects, and in-flight runs).
            let mut observed_before: BTreeSet<&str> = BTreeSet::new();
            let mut observed_after: BTreeSet<&str> = BTreeSet::new();
            for observation in &scoped_obs {
                if observation.created_at < start {
                    observed_before.insert(observation.run_id.as_str());
                } else if observation.created_at <= end {
                    observed_after.insert(observation.run_id.as_str());
                }
            }
            let runs_before = observed_before.len() as u32;
            let runs_after = observed_after.len() as u32;
            let mut occurrences_before = 0u32;
            let mut occurrences_after = 0u32;
            // Runs after promotion in which the promoted knowledge/skill
            // actually reached model context (injection trace).
            let mut applied_run_ids: BTreeSet<String> = BTreeSet::new();
            let is_knowledge = promotion.target_kind == EvolutionTargetKind::Knowledge.as_str()
                || experience.is_some();
            let is_skill = promotion.target_kind == EvolutionTargetKind::Skill.as_str();
            if is_knowledge || is_skill {
                for event in &scoped_events {
                    if !event.run_id.as_deref().is_some_and(|id| !id.is_empty()) {
                        continue;
                    }
                    if event.created_at < start || event.created_at > end {
                        continue;
                    }
                    if is_knowledge && event.event_type == "evolution.applied" {
                        if let Ok(value) = serde_json::from_str::<Value>(&event.payload_json) {
                            let hit = value
                                .get("experienceIds")
                                .and_then(|v| v.as_array())
                                .into_iter()
                                .flatten()
                                .filter_map(|v| v.as_str())
                                .any(|id| id == promotion.target_id);
                            if hit {
                                if let Some(rid) = &event.run_id {
                                    applied_run_ids.insert(rid.clone());
                                }
                            }
                        }
                    } else if is_skill && event.event_type == "context.manifest" {
                        if let Ok(value) = serde_json::from_str::<Value>(&event.payload_json) {
                            let hit = value
                                .get("items")
                                .and_then(|v| v.as_array())
                                .into_iter()
                                .flatten()
                                .filter_map(|item| item.get("id").and_then(|v| v.as_str()))
                                .any(|id| id == promotion.target_id);
                            if hit {
                                if let Some(rid) = &event.run_id {
                                    applied_run_ids.insert(rid.clone());
                                }
                            }
                        }
                    }
                }
            }
            let applied_runs_after = applied_run_ids.len() as u32;
            let mut applied_occurrences_after = 0u32;
            if !observation_kind.is_empty() {
                for observation in &scoped_obs {
                    if observation.kind.as_str() != observation_kind {
                        continue;
                    }
                    if observation.created_at < start {
                        occurrences_before += 1;
                    } else if observation.created_at <= end {
                        occurrences_after += 1;
                        if applied_run_ids.contains(observation.run_id.as_str()) {
                            applied_occurrences_after += 1;
                        }
                    }
                }
            }
            let applied_rate_after = if applied_runs_after > 0 {
                Some(applied_occurrences_after as f32 / applied_runs_after as f32)
            } else {
                None
            };
            let rate_before = if runs_before > 0 {
                occurrences_before as f32 / runs_before as f32
            } else {
                0.0
            };
            let rate_after = if runs_after > 0 {
                occurrences_after as f32 / runs_after as f32
            } else {
                0.0
            };
            let (verdict, change_pct) = if observation_kind.is_empty()
                || runs_before == 0
                || runs_after < MIN_RUNS_FOR_VERDICT
            {
                ("no_data".to_string(), None)
            } else if rate_before == 0.0 {
                ("neutral".to_string(), None)
            } else {
                let pct = ((rate_after - rate_before) / rate_before) * 100.0;
                let verdict = if pct <= IMPROVED_THRESHOLD {
                    "improved"
                } else if pct >= REGRESSED_THRESHOLD {
                    "regressed"
                } else {
                    "neutral"
                };
                (verdict.to_string(), Some(pct))
            };
            rows.push(EvolutionEffectivenessRow {
                target_kind: promotion.target_kind.clone(),
                target_id: promotion.target_id.clone(),
                title,
                observation_kind,
                promoted_at: promotion.created_at,
                rolled_back_at: promotion.rolled_back_at,
                occurrences_before,
                occurrences_after,
                runs_before,
                runs_after,
                rate_before,
                rate_after,
                change_pct,
                verdict: verdict.clone(),
                applied_count: applied_counts
                    .get(&promotion.target_id)
                    .copied()
                    .unwrap_or(0),
                confidence: experience.map(|e| e.confidence),
                status: experience.map(|e| e.status.as_str().to_string()),
                rollback_recommended: verdict == "regressed" && promotion.rolled_back_at.is_none(),
                applied_runs_after,
                applied_occurrences_after,
                applied_rate_after,
            });
        }
        Ok(rows)
    }
}
