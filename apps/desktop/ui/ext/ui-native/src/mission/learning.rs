use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use forge_store::{PlaybookRecord, TriggerRecord};

use super::decide::Command;
use super::events::{MissionEvent, TaskCard};
use super::service::MissionService;
use super::state::MissionState;
use crate::now_ms;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSpec {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub pipeline: String,
    #[serde(default)]
    pub autonomy: u8,
    #[serde(default)]
    pub objective_template: String,
    #[serde(default)]
    pub policy: Value,
    #[serde(default)]
    pub budget: Value,
    #[serde(default)]
    pub rate_limit_per_hour: u32,
    #[serde(default)]
    pub rate_limit_per_day: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybookSkeleton {
    #[serde(default)]
    pub pipeline: String,
    #[serde(default)]
    pub autonomy: u8,
    #[serde(default)]
    pub policy: Value,
    #[serde(default)]
    pub budget: Value,
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub tasks: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationSample {
    pub minutes: f64,
    pub tokens: i64,
    pub cost_usd: f64,
    pub attempts: i64,
}

pub fn validate_trigger_spec(spec: &TriggerSpec) -> Result<(), String> {
    const SOURCES: [&str; 5] = ["ci_failed", "issue_opened", "cron", "file_change", "manual_api"];
    if !spec.source.is_empty() && !SOURCES.contains(&spec.source.as_str()) {
        return Err(format!("unsupported trigger source: {}", spec.source));
    }
    if spec.pipeline.trim().is_empty() {
        return Err("trigger pipeline is required".into());
    }
    super::pipeline::resolve_pipeline(Some(&spec.pipeline))?;
    if spec.autonomy > 3 {
        return Err("trigger autonomy must be L0-L3 (L4 is not allowed to self-trigger)".into());
    }
    if spec.objective_template.trim().is_empty() {
        return Err("objectiveTemplate is required".into());
    }
    Ok(())
}

pub fn check_rate_limit(history: &[i64], now: i64, per_hour: u32, per_day: u32) -> Result<Vec<i64>, String> {
    let kept: Vec<i64> = history.iter().copied().filter(|t| now - *t < 86_400_000).collect();
    if per_hour > 0 {
        let hour = kept.iter().filter(|t| now - **t < 3_600_000).count() as u32;
        if hour >= per_hour {
            return Err(format!("trigger rate limited (hour limit {per_hour})"));
        }
    }
    if per_day > 0 && kept.len() as u32 >= per_day {
        return Err(format!("trigger rate limited (day limit {per_day})"));
    }
    Ok(kept)
}

pub fn render_objective(template: &str, params: &Value) -> String {
    let mut out = template.to_string();
    if let Some(obj) = params.as_object() {
        for (k, v) in obj {
            let text = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
            out = out.replace(&format!("{{{{{}}}}}", k), &text);
        }
    }
    out
}

pub fn calibration_summary(samples: &[CalibrationSample]) -> Value {
    if samples.is_empty() {
        return json!({"n": 0});
    }
    let mut minutes: Vec<f64> = samples.iter().map(|s| s.minutes).collect();
    minutes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let quantile = |q: f64| -> f64 {
        let idx = ((minutes.len() - 1) as f64 * q).round() as usize;
        minutes[idx.min(minutes.len() - 1)]
    };
    let tokens: Vec<i64> = samples.iter().map(|s| s.tokens).collect();
    let retries = samples.iter().filter(|s| s.attempts > 1).count() as f64 / samples.len() as f64;
    json!({
        "n": samples.len(),
        "p50Min": quantile(0.5),
        "p80Min": quantile(0.8),
        "p50Tokens": tokens[tokens.len() / 2],
        "retryRate": retries,
    })
}

fn trigger_json(rec: &TriggerRecord) -> Value {
    let spec: Value = serde_json::from_str(&rec.spec_json).unwrap_or(Value::Null);
    let history: Vec<i64> = serde_json::from_str(&rec.history_json).unwrap_or_default();
    json!({
        "id": rec.id,
        "projectId": rec.project_id,
        "name": rec.name,
        "enabled": rec.enabled,
        "failStreak": rec.fail_streak,
        "lastFiredAt": rec.last_fired_ms,
        "lastDedupeKey": rec.last_dedupe_key,
        "fireCount": history.len(),
        "spec": spec,
        "createdAt": rec.created_at,
        "updatedAt": rec.updated_at,
    })
}

fn playbook_json(rec: &PlaybookRecord) -> Value {
    let skeleton: Value = serde_json::from_str(&rec.skeleton_json).unwrap_or(Value::Null);
    let tags: Value = serde_json::from_str(&rec.tags_json).unwrap_or_else(|_| json!([]));
    json!({
        "id": rec.id,
        "projectId": rec.project_id,
        "name": rec.name,
        "pipeline": rec.pipeline,
        "skeleton": skeleton,
        "tags": tags,
        "uses": rec.uses,
        "success": rec.success,
        "version": rec.version,
        "createdAt": rec.created_at,
        "updatedAt": rec.updated_at,
    })
}

impl MissionService {
    pub fn trigger_list(&self, project_id: Option<&str>) -> Result<Vec<Value>, String> {
        let rows = self.storage().trigger_list(project_id).map_err(|e| e.to_string())?;
        Ok(rows.iter().map(trigger_json).collect())
    }

    pub fn trigger_save(&self, project_id: &str, name: &str, mut spec: TriggerSpec, id: Option<&str>) -> Result<Value, String> {
        if project_id.trim().is_empty() {
            return Err("projectId is required".into());
        }
        if name.trim().is_empty() {
            return Err("name is required".into());
        }
        if spec.pipeline.trim().is_empty() {
            spec.pipeline = "bugfix".into();
        }
        validate_trigger_spec(&spec)?;
        let ts = now_ms();
        let existing = match id {
            Some(id) => self.storage().trigger_get(id).map_err(|e| e.to_string())?,
            None => None,
        };
        let rec = TriggerRecord {
            id: existing.as_ref().map(|r| r.id.clone()).unwrap_or_else(|| format!("trg-{}", ts)),
            project_id: project_id.to_string(),
            name: name.trim().to_string(),
            spec_json: serde_json::to_string(&spec).map_err(|e| e.to_string())?,
            enabled: existing.as_ref().map(|r| r.enabled).unwrap_or(true),
            fail_streak: existing.as_ref().map(|r| r.fail_streak).unwrap_or(0),
            history_json: existing.as_ref().map(|r| r.history_json.clone()).unwrap_or_else(|| "[]".into()),
            last_dedupe_key: existing.as_ref().and_then(|r| r.last_dedupe_key.clone()),
            last_fired_ms: existing.as_ref().and_then(|r| r.last_fired_ms),
            created_at: existing.as_ref().map(|r| r.created_at).unwrap_or(ts),
            updated_at: ts,
        };
        self.storage().trigger_upsert(&rec).map_err(|e| e.to_string())?;
        Ok(trigger_json(&rec))
    }

    pub fn trigger_toggle(&self, id: &str, enabled: bool) -> Result<Value, String> {
        let mut rec = self.storage().trigger_get(id).map_err(|e| e.to_string())?.ok_or_else(|| format!("trigger not found: {id}"))?;
        rec.enabled = enabled;
        if enabled {
            rec.fail_streak = 0;
        }
        rec.updated_at = now_ms();
        self.storage().trigger_upsert(&rec).map_err(|e| e.to_string())?;
        Ok(trigger_json(&rec))
    }

    pub fn trigger_fire(&self, id: &str, dedupe_key: Option<&str>, params: &Value) -> Result<Value, String> {
        let mut rec = self.storage().trigger_get(id).map_err(|e| e.to_string())?.ok_or_else(|| format!("trigger not found: {id}"))?;
        if !rec.enabled {
            return Err("trigger is disabled".into());
        }
        let spec: TriggerSpec = serde_json::from_str(&rec.spec_json).map_err(|e| format!("invalid trigger spec: {e}"))?;
        let now = now_ms();
        if let Some(key) = dedupe_key {
            if rec.last_dedupe_key.as_deref() == Some(key) && rec.last_fired_ms.map(|t| now - t < 3_600_000).unwrap_or(false) {
                return Ok(json!({"skipped": true, "reason": "duplicate", "dedupeKey": key}));
            }
        }
        let history: Vec<i64> = serde_json::from_str(&rec.history_json).unwrap_or_default();
        let kept = check_rate_limit(&history, now, spec.rate_limit_per_hour, spec.rate_limit_per_day)?;
        let objective = render_objective(&spec.objective_template, params);
        match self.create(
            rec.project_id.clone(),
            "".into(),
            objective,
            Some(spec.pipeline.clone()),
            Some(spec.autonomy),
            spec.policy.clone(),
            spec.budget.clone(),
            "trigger",
            None,
        ) {
            Ok(mission) => {
                let mut hist = kept;
                hist.push(now);
                rec.history_json = serde_json::to_string(&hist).map_err(|e| e.to_string())?;
                rec.last_dedupe_key = dedupe_key.map(str::to_string);
                rec.last_fired_ms = Some(now);
                rec.fail_streak = 0;
                rec.updated_at = now;
                self.storage().trigger_upsert(&rec).map_err(|e| e.to_string())?;
                Ok(json!({"skipped": false, "triggerId": id, "mission": mission}))
            }
            Err(err) => {
                rec.fail_streak += 1;
                if rec.fail_streak >= 3 {
                    rec.enabled = false;
                }
                rec.updated_at = now;
                let _ = self.storage().trigger_upsert(&rec);
                Err(err)
            }
        }
    }

    pub fn playbook_save(&self, mission_id: &str, name: &str, tags: Vec<String>) -> Result<Value, String> {
        if name.trim().is_empty() {
            return Err("name is required".into());
        }
        let state = self.load_state(mission_id)?;
        let mut tasks: Vec<Value> = Vec::new();
        for t in &state.tasks {
            if matches!(t.status.as_str(), "stale" | "superseded") {
                continue;
            }
            tasks.push(serde_json::to_value(&t.card).map_err(|e| e.to_string())?);
        }
        let skeleton = PlaybookSkeleton {
            pipeline: state.pipeline.clone(),
            autonomy: state.autonomy,
            policy: state.policy.clone(),
            budget: state.budget.clone(),
            objective: state.title.clone(),
            tasks,
        };
        let ts = now_ms();
        let rec = PlaybookRecord {
            id: format!("pb-{}", ts),
            project_id: state.project_id.clone(),
            name: name.trim().to_string(),
            pipeline: state.pipeline.clone(),
            skeleton_json: serde_json::to_string(&skeleton).map_err(|e| e.to_string())?,
            tags_json: serde_json::to_string(&tags).map_err(|e| e.to_string())?,
            uses: 0,
            success: 0,
            version: 1,
            created_at: ts,
            updated_at: ts,
        };
        self.storage().playbook_insert(&rec).map_err(|e| e.to_string())?;
        Ok(playbook_json(&rec))
    }

    pub fn playbook_list(&self, project_id: Option<&str>) -> Result<Vec<Value>, String> {
        let rows = self.storage().playbook_list(project_id).map_err(|e| e.to_string())?;
        Ok(rows.iter().map(playbook_json).collect())
    }

    pub fn playbook_apply(&self, playbook_id: &str, project_id: Option<&str>, objective: Option<&str>) -> Result<MissionState, String> {
        let rec = self.storage().playbook_get(playbook_id).map_err(|e| e.to_string())?.ok_or_else(|| format!("playbook not found: {playbook_id}"))?;
        let skeleton: PlaybookSkeleton = serde_json::from_str(&rec.skeleton_json).map_err(|e| format!("invalid playbook: {e}"))?;
        let pid = project_id.unwrap_or(&rec.project_id).to_string();
        let obj = objective.map(str::to_string).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| skeleton.objective.clone());
        let mut policy = skeleton.policy.clone();
        if !policy.is_object() {
            policy = json!({});
        }
        policy["playbookId"] = json!(rec.id);
        let state = self.create(pid, "".into(), obj, Some(rec.pipeline.clone()), Some(skeleton.autonomy), policy, skeleton.budget.clone(), "user", None)?;
        let mut state = state;
        if !skeleton.tasks.is_empty() {
            let cards: Vec<TaskCard> = skeleton
                .tasks
                .iter()
                .filter_map(|v| serde_json::from_value::<TaskCard>(v.clone()).ok())
                .collect();
            state = self.execute(&state.id, Command::AddTasks { plan_version: 0, tasks: cards }, "user", None)?;
        }
        let _ = self.storage().playbook_update_stats(&rec.id, false, now_ms());
        Ok(state)
    }

    pub fn calibration_list(&self) -> Result<Vec<Value>, String> {
        let buckets = ["quick", "standard", "full", "bugfix", "refactor"];
        let mut out = Vec::new();
        for b in buckets {
            if let Some(row) = self.storage().calibration_get(b).map_err(|e| e.to_string())? {
                let samples: Vec<CalibrationSample> = serde_json::from_str(&row.samples_json).unwrap_or_default();
                let mut v = calibration_summary(&samples);
                v["bucket"] = json!(b);
                v["updatedAt"] = json!(row.updated_at);
                out.push(v);
            }
        }
        Ok(out)
    }
}

pub(super) fn after_mission_events(svc: &MissionService, state: &MissionState, events: &[MissionEvent]) {
    if !events.iter().any(|e| matches!(e, MissionEvent::MissionCompleted)) {
        return;
    }
    let mut samples: Vec<CalibrationSample> = svc
        .storage()
        .calibration_get(&state.pipeline)
        .ok()
        .flatten()
        .and_then(|r| serde_json::from_str::<Vec<CalibrationSample>>(&r.samples_json).ok())
        .unwrap_or_default();
    let minutes = ((state.finished_at.unwrap_or(state.updated_at) - state.created_at).max(0) as f64) / 60_000.0;
    samples.push(CalibrationSample {
        minutes,
        tokens: state.budget_ledger.spent_tokens,
        cost_usd: state.budget_ledger.spent_cost_usd,
        attempts: state.attempts.len() as i64,
    });
    if samples.len() > 200 {
        let cut = samples.len() - 200;
        samples.drain(0..cut);
    }
    if let Ok(json) = serde_json::to_string(&samples) {
        let _ = svc.storage().calibration_upsert(&state.pipeline, &json, now_ms());
    }
    if let Some(pb) = state.policy.get("playbookId").and_then(|v| v.as_str()) {
        let _ = svc.storage().playbook_update_stats(pb, true, now_ms());
    }
}
