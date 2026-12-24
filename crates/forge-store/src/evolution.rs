use super::{Storage, StorageError};
use forge_domain::*;
use rusqlite::{params, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};

fn parse_content(value: String, field: &str) -> rusqlite::Result<ContentId> {
    ContentId::parse_hex(&value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid {field}: {value}"),
            )),
        )
    })
}

fn parse_json<T: serde::de::DeserializeOwned>(value: &str, field: &str) -> rusqlite::Result<T> {
    serde_json::from_str(value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid {field}: {e}"),
            )),
        )
    })
}

fn map_opportunity(row: &rusqlite::Row<'_>) -> rusqlite::Result<ImprovementOpportunity> {
    let status_raw: String = row.get(9)?;
    let status = OpportunityStatus::parse(&status_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid opportunity status: {status_raw}"),
            )),
        )
    })?;
    Ok(ImprovementOpportunity {
        id: row.get::<_, String>(0)?.into(),
        key: row.get(1)?,
        category: row.get(2)?,
        observation_kind: row.get(3)?,
        fingerprint: parse_content(row.get(4)?, "fingerprint")?,
        occurrence_count: row.get::<_, i64>(5)? as u32,
        distinct_runs: row.get::<_, i64>(6)? as u32,
        confidence: row.get::<_, f64>(7)? as f32,
        estimated_benefit: parse_json(&row.get::<_, String>(8)?, "estimated benefit")?,
        status,
        revision: row.get::<_, i64>(10)? as u64,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        project_id: row.get(13)?,
    })
}

fn map_proposal(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvolutionProposal> {
    let target_raw: String = row.get(2)?;
    let target_kind = EvolutionTargetKind::parse(&target_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid evolution target: {target_raw}"),
            )),
        )
    })?;
    Ok(EvolutionProposal {
        id: row.get::<_, String>(0)?.into(),
        opportunity_id: row.get::<_, Option<String>>(1)?.map(OpportunityId::from),
        target_kind,
        target_id: row.get(3)?,
        baseline_revision: row.get::<_, Option<i64>>(4)?.map(|r| r as u64),
        candidate_revision: row.get::<_, Option<i64>>(5)?.map(|r| r as u64),
        hypothesis: row.get(6)?,
        proposed_change: parse_json(&row.get::<_, String>(7)?, "proposed change")?,
        risk: row.get(8)?,
        status: row.get(9)?,
        revision: row.get::<_, i64>(10)? as u64,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

const PROPOSAL_COLUMNS: &str = "id, opportunity_id, target_kind, target_id, baseline_revision, candidate_revision, hypothesis, proposed_change_json, risk, status, revision, created_at, updated_at";

fn map_experiment(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvolutionExperiment> {
    Ok(EvolutionExperiment {
        id: row.get::<_, String>(0)?.into(),
        proposal_id: row.get::<_, String>(1)?.into(),
        specification: parse_json(&row.get::<_, String>(2)?, "experiment specification")?,
        baseline_fingerprint: row.get(3)?,
        evaluator_fingerprint: row.get(4)?,
        status: row.get(5)?,
        started_at: row.get(6)?,
        finished_at: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

const EXPERIMENT_COLUMNS: &str =
    "id, proposal_id, specification_json, baseline_fingerprint, evaluator_fingerprint, status, started_at, finished_at, created_at, updated_at";

fn map_sample(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvolutionSampleRecord> {
    Ok(EvolutionSampleRecord {
        id: row.get(0)?,
        experiment_id: row.get::<_, String>(1)?.into(),
        fixture_id: row.get(2)?,
        variant_id: row.get(3)?,
        repetition: row.get::<_, i64>(4)? as u32,
        execution_success: row.get::<_, i64>(5)? != 0,
        checks_passed: row.get::<_, i64>(6)? != 0,
        task_success: row.get::<_, i64>(7)? != 0,
        duration_ms: row.get::<_, i64>(8)? as u64,
        metrics: parse_json(&row.get::<_, String>(9)?, "sample metrics")?,
        environment_fingerprint: row.get(10)?,
        runtime_fingerprint: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn map_active(row: &rusqlite::Row<'_>) -> rusqlite::Result<ActiveRevisionPointer> {
    Ok(ActiveRevisionPointer {
        target_kind: row.get(0)?,
        target_id: row.get(1)?,
        scope_kind: row.get(2)?,
        scope_id: row.get(3)?,
        active_revision: row.get::<_, i64>(4)? as u64,
        previous_revision: row.get::<_, Option<i64>>(5)?.map(|r| r as u64),
        generation: row.get::<_, i64>(6)? as u64,
        updated_at: row.get(7)?,
    })
}

fn map_promotion(row: &rusqlite::Row<'_>) -> rusqlite::Result<PromotionRecord> {
    Ok(PromotionRecord {
        id: row.get::<_, String>(0)?.into(),
        target_kind: row.get(1)?,
        target_id: row.get(2)?,
        old_revision: row.get::<_, Option<i64>>(3)?.map(|r| r as u64),
        new_revision: row.get::<_, Option<i64>>(4)?.map(|r| r as u64),
        decision: row.get(5)?,
        approved_by: row.get(6)?,
        created_at: row.get(7)?,
        rolled_back_at: row.get(8)?,
        override_reason: row.get(9)?,
        evidence_json: parse_json(&row.get::<_, String>(10)?, "promotion evidence")?,
    })
}

impl Storage {
    /// Aggregate stored observations into opportunities keyed by
    /// `(project_id, observation_kind, normalized fingerprint)` so observations
    /// from one project never inflate another project's evidence. Idempotent.
    pub fn aggregate_opportunities(&self) -> Result<Vec<ImprovementOpportunity>, StorageError> {
        let observations = self.list_observations(None, None, 1_000_000)?;
        let run_projects: BTreeMap<String, String> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, project_id FROM runs")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<BTreeMap<_, _>, _>>()?
        };
        struct Group {
            project_id: String,
            category: String,
            kind: String,
            fingerprint: ContentId,
            observation_ids: Vec<String>,
            runs: BTreeSet<String>,
            occurrences: u32,
            avoided_ms: u64,
            max_severity: u32,
        }
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        for obs in observations {
            let project_id = obs
                .context
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "global")
                .map(str::to_string)
                .or_else(|| run_projects.get(obs.run_id.as_str()).cloned())
                .unwrap_or_default();
            let key = format!(
                "{}\u{1f}{}\u{1f}{}",
                project_id,
                obs.kind.as_str(),
                obs.fingerprint.to_hex()
            );
            let entry = groups.entry(key).or_insert_with(|| Group {
                project_id: project_id.clone(),
                category: opportunity_category(obs.kind).to_string(),
                kind: obs.kind.as_str().to_string(),
                fingerprint: obs.fingerprint,
                observation_ids: Vec::new(),
                runs: BTreeSet::new(),
                occurrences: 0,
                avoided_ms: 0,
                max_severity: 0,
            });
            entry.occurrences += 1;
            entry.runs.insert(obs.run_id.to_string());
            entry.observation_ids.push(obs.id.to_string());
            let avoided = obs
                .metrics
                .get("estimated_ms")
                .and_then(|v| v.as_u64())
                .or_else(|| obs.metrics.get("resource_wait_ms").and_then(|v| v.as_u64()))
                .unwrap_or(0);
            entry.avoided_ms = entry.avoided_ms.saturating_add(avoided);
            entry.max_severity = entry.max_severity.max(obs.severity.as_i64() as u32);
        }
        let now = now_millis();
        let mut out = Vec::new();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        for (_map_key, group) in groups {
            let opportunity_key = if group.project_id.is_empty() {
                format!("{}:{}", group.kind, group.fingerprint.to_hex())
            } else {
                format!(
                    "project:{}:{}:{}",
                    group.project_id,
                    group.kind,
                    group.fingerprint.to_hex()
                )
            };
            let distinct_runs = group.runs.len() as u32;
            let confidence =
                (0.4 + 0.12 * distinct_runs as f32 + 0.03 * group.max_severity as f32).min(0.95);
            let benefit = serde_json::json!({
                "avoided_ms": group.avoided_ms,
                "observations": group.occurrences,
                "severity": group.max_severity,
            });
            let existing: Option<String> = tx
                .query_row(
                    "SELECT id FROM improvement_opportunities WHERE opportunity_key=?1",
                    params![opportunity_key],
                    |row| row.get(0),
                )
                .optional()?;
            let id = match existing {
                Some(id) => {
                    tx.execute(
                        "UPDATE improvement_opportunities
                         SET category=?2, observation_kind=?3, fingerprint=?4, occurrence_count=?5, distinct_runs=?6,
                             confidence=?7, estimated_benefit_json=?8, updated_at=?9, revision=revision+1, project_id=?10
                         WHERE id=?1",
                        params![
                            id,
                            group.category,
                            group.kind,
                            group.fingerprint.to_hex(),
                            group.occurrences as i64,
                            distinct_runs as i64,
                            confidence as f64,
                            benefit.to_string(),
                            now,
                            group.project_id,
                        ],
                    )?;
                    id
                }
                None => {
                    let id = OpportunityId::new().to_string();
                    tx.execute(
                        "INSERT INTO improvement_opportunities(id, opportunity_key, category, observation_kind, fingerprint, occurrence_count, distinct_runs, confidence, estimated_benefit_json, status, revision, created_at, updated_at, project_id)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'open', 1, ?10, ?10, ?11)",
                        params![
                            id,
                            opportunity_key,
                            group.category,
                            group.kind,
                            group.fingerprint.to_hex(),
                            group.occurrences as i64,
                            distinct_runs as i64,
                            confidence as f64,
                            benefit.to_string(),
                            now,
                            group.project_id,
                        ],
                    )?;
                    id
                }
            };
            for obs_id in &group.observation_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO opportunity_observations(opportunity_id, observation_id) VALUES (?1, ?2)",
                    params![id, obs_id],
                )?;
            }
            let opp = tx.query_row(
                "SELECT id, opportunity_key, category, observation_kind, fingerprint, occurrence_count, distinct_runs, confidence, estimated_benefit_json, status, revision, created_at, updated_at, project_id
                 FROM improvement_opportunities WHERE id=?1",
                params![id],
                map_opportunity,
            )?;
            out.push(opp);
        }
        // Remove unreferenced legacy global rows that predate project scoping.
        if !out.is_empty() {
            let legacy_ids: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM improvement_opportunities
                     WHERE project_id = ''
                       AND id NOT IN (SELECT opportunity_id FROM evolution_proposals WHERE opportunity_id IS NOT NULL)",
                )?;
                let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for id in legacy_ids {
                if out.iter().any(|o| o.id.as_str() == id.as_str()) {
                    continue;
                }
                tx.execute(
                    "DELETE FROM opportunity_observations WHERE opportunity_id=?1",
                    params![id],
                )?;
                tx.execute(
                    "DELETE FROM improvement_opportunities WHERE id=?1",
                    params![id],
                )?;
            }
        }
        tx.commit()?;
        Ok(out)
    }

    pub fn get_opportunity(
        &self,
        id: &str,
    ) -> Result<Option<ImprovementOpportunity>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, opportunity_key, category, observation_kind, fingerprint, occurrence_count, distinct_runs, confidence, estimated_benefit_json, status, revision, created_at, updated_at, project_id
             FROM improvement_opportunities WHERE id=?1",
            params![id],
            map_opportunity,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_opportunities(
        &self,
        limit: usize,
    ) -> Result<Vec<ImprovementOpportunity>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, opportunity_key, category, observation_kind, fingerprint, occurrence_count, distinct_runs, confidence, estimated_benefit_json, status, revision, created_at, updated_at, project_id
             FROM improvement_opportunities ORDER BY (occurrence_count * confidence) DESC, updated_at DESC LIMIT ?1",
        )?;
        let mapped = stmt.query_map(params![limit.max(1) as i64], map_opportunity)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_opportunity_status(
        &self,
        id: &str,
        status: OpportunityStatus,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE improvement_opportunities SET status=?2, updated_at=?3, revision=revision+1 WHERE id=?1",
            params![id, status.as_str(), updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn insert_evolution_proposal(
        &self,
        proposal: &EvolutionProposal,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO evolution_proposals(id, opportunity_id, target_kind, target_id, baseline_revision, candidate_revision, hypothesis, proposed_change_json, risk, status, revision, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                proposal.id.as_str(),
                proposal.opportunity_id.as_ref().map(|o| o.as_str()),
                proposal.target_kind.as_str(),
                proposal.target_id,
                proposal.baseline_revision.map(|r| r as i64),
                proposal.candidate_revision.map(|r| r as i64),
                proposal.hypothesis,
                proposal.proposed_change.to_string(),
                proposal.risk,
                proposal.status,
                proposal.revision as i64,
                proposal.created_at,
                proposal.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_evolution_proposal(
        &self,
        id: &str,
    ) -> Result<Option<EvolutionProposal>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {PROPOSAL_COLUMNS} FROM evolution_proposals WHERE id=?1"),
            params![id],
            map_proposal,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_evolution_proposals(
        &self,
        limit: usize,
    ) -> Result<Vec<EvolutionProposal>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {PROPOSAL_COLUMNS} FROM evolution_proposals ORDER BY updated_at DESC, rowid DESC LIMIT ?1"
        ))?;
        let mapped = stmt.query_map(params![limit.max(1) as i64], map_proposal)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_evolution_proposal_status(
        &self,
        id: &str,
        status: &str,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE evolution_proposals SET status=?2, updated_at=?3, revision=revision+1 WHERE id=?1",
            params![id, status, updated_at],
        )?;
        Ok(changed > 0)
    }

    /// Replace a proposal's `proposed_change` JSON (used to attach auto-cycle
    /// tags such as `auto_key` / `generated_by` after candidate creation).
    pub fn set_evolution_proposal_change(
        &self,
        id: &str,
        proposed_change_json: &str,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE evolution_proposals SET proposed_change_json=?2, updated_at=?3, revision=revision+1 WHERE id=?1",
            params![id, proposed_change_json, updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn insert_evolution_experiment(
        &self,
        experiment: &EvolutionExperiment,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO evolution_experiments(id, proposal_id, specification_json, baseline_fingerprint, evaluator_fingerprint, status, started_at, finished_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                experiment.id.as_str(),
                experiment.proposal_id.as_str(),
                experiment.specification.to_string(),
                experiment.baseline_fingerprint,
                experiment.evaluator_fingerprint,
                experiment.status,
                experiment.started_at,
                experiment.finished_at,
                experiment.created_at,
                experiment.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_evolution_experiment(
        &self,
        id: &str,
    ) -> Result<Option<EvolutionExperiment>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {EXPERIMENT_COLUMNS} FROM evolution_experiments WHERE id=?1"),
            params![id],
            map_experiment,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_evolution_experiments(
        &self,
        proposal_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperiment>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {EXPERIMENT_COLUMNS} FROM evolution_experiments
             WHERE (?1 IS NULL OR proposal_id=?1) ORDER BY updated_at DESC, rowid DESC LIMIT ?2"
        ))?;
        let mapped = stmt.query_map(params![proposal_id, limit.max(1) as i64], map_experiment)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn update_evolution_experiment_status(
        &self,
        id: &str,
        status: &str,
        started_at: Option<i64>,
        finished_at: Option<i64>,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE evolution_experiments
             SET status=?2, started_at=COALESCE(?3, started_at), finished_at=COALESCE(?4, finished_at), updated_at=?5
             WHERE id=?1",
            params![id, status, started_at, finished_at, updated_at],
        )?;
        Ok(changed > 0)
    }

    pub fn upsert_evolution_sample(
        &self,
        sample: &EvolutionSampleRecord,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO evolution_samples(id, experiment_id, fixture_id, variant_id, repetition, execution_success, checks_passed, task_success, duration_ms, metrics_json, environment_fingerprint, runtime_fingerprint, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(experiment_id, fixture_id, variant_id, repetition) DO UPDATE SET
                execution_success=excluded.execution_success,
                checks_passed=excluded.checks_passed,
                task_success=excluded.task_success,
                duration_ms=excluded.duration_ms,
                metrics_json=excluded.metrics_json,
                environment_fingerprint=excluded.environment_fingerprint,
                runtime_fingerprint=excluded.runtime_fingerprint,
                created_at=excluded.created_at",
            params![
                sample.id,
                sample.experiment_id.as_str(),
                sample.fixture_id,
                sample.variant_id,
                sample.repetition as i64,
                if sample.execution_success { 1 } else { 0 },
                if sample.checks_passed { 1 } else { 0 },
                if sample.task_success { 1 } else { 0 },
                sample.duration_ms as i64,
                sample.metrics.to_string(),
                sample.environment_fingerprint,
                sample.runtime_fingerprint,
                sample.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_evolution_samples(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionSampleRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, experiment_id, fixture_id, variant_id, repetition, execution_success, checks_passed, task_success, duration_ms, metrics_json, environment_fingerprint, runtime_fingerprint, created_at
             FROM evolution_samples WHERE experiment_id=?1 ORDER BY fixture_id, variant_id, repetition",
        )?;
        let mapped = stmt.query_map(params![experiment_id], map_sample)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_active_revision(
        &self,
        target_kind: &str,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<Option<ActiveRevisionPointer>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT target_kind, target_id, scope_kind, scope_id, active_revision, previous_revision, generation, updated_at
             FROM evolution_active_revisions
             WHERE target_kind=?1 AND target_id=?2 AND scope_kind=?3 AND scope_id=?4",
            params![target_kind, target_id, scope_kind, scope_id],
            map_active,
        )
        .optional()
        .map_err(Into::into)
    }

    /// Most recently updated active pointer for a target across scopes.
    pub fn latest_active_revision_for_target(
        &self,
        target_kind: &str,
        target_id: &str,
    ) -> Result<Option<ActiveRevisionPointer>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT target_kind, target_id, scope_kind, scope_id, active_revision, previous_revision, generation, updated_at
             FROM evolution_active_revisions
             WHERE target_kind=?1 AND target_id=?2
             ORDER BY updated_at DESC LIMIT 1",
            params![target_kind, target_id],
            map_active,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_active_revisions(&self) -> Result<Vec<ActiveRevisionPointer>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT target_kind, target_id, scope_kind, scope_id, active_revision, previous_revision, generation, updated_at
             FROM evolution_active_revisions ORDER BY updated_at DESC, target_kind, target_id, scope_id",
        )?;
        let mapped = stmt.query_map([], map_active)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_active_revision(&self, pointer: &ActiveRevisionPointer) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO evolution_active_revisions(target_kind, target_id, scope_kind, scope_id, active_revision, previous_revision, generation, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(target_kind, target_id, scope_kind, scope_id) DO UPDATE SET
                active_revision=excluded.active_revision,
                previous_revision=excluded.previous_revision,
                generation=excluded.generation,
                updated_at=excluded.updated_at",
            params![
                pointer.target_kind,
                pointer.target_id,
                pointer.scope_kind,
                pointer.scope_id,
                pointer.active_revision as i64,
                pointer.previous_revision.map(|r| r as i64),
                pointer.generation as i64,
                pointer.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn insert_promotion(&self, record: &PromotionRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO promotions(id, target_kind, target_id, old_revision, new_revision, decision, approved_by, created_at, rolled_back_at, override_reason, evidence_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                record.id.as_str(),
                record.target_kind,
                record.target_id,
                record.old_revision.map(|r| r as i64),
                record.new_revision.map(|r| r as i64),
                record.decision,
                record.approved_by,
                record.created_at,
                record.rolled_back_at,
                record.override_reason,
                record.evidence_json.to_string()
            ],
        )?;
        Ok(())
    }

    pub fn mark_latest_promotion_rolled_back(
        &self,
        target_kind: &str,
        target_id: &str,
        rolled_back_at: i64,
    ) -> Result<bool, StorageError> {
        let conn = self.conn.lock().unwrap();
        let latest: Option<String> = conn
            .query_row(
                "SELECT id FROM promotions
                 WHERE target_kind=?1 AND target_id=?2 AND rolled_back_at IS NULL
                 ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![target_kind, target_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = latest else { return Ok(false) };
        let changed = conn.execute(
            "UPDATE promotions SET rolled_back_at=?2 WHERE id=?1",
            params![id, rolled_back_at],
        )?;
        Ok(changed > 0)
    }

    pub fn list_promotions(&self, limit: usize) -> Result<Vec<PromotionRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, target_kind, target_id, old_revision, new_revision, decision, approved_by, created_at, rolled_back_at, override_reason, evidence_json
             FROM promotions ORDER BY created_at DESC, rowid DESC LIMIT ?1",
        )?;
        let mapped = stmt.query_map(params![limit.max(1) as i64], map_promotion)?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
#[path = "evolution_tests.rs"]
mod tests;
