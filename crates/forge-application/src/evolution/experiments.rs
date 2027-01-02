use super::*;

impl EvolutionService {
    pub fn create_experiment(
        &self,
        proposal_id: &str,
        specification: Value,
    ) -> Result<EvolutionExperiment, ForgeError> {
        let proposal = self.get_proposal(proposal_id)?;
        let now = now_millis();
        let evaluator_fingerprint = specification
            .get("evaluator_fingerprint")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let baseline_fingerprint = specification
            .get("baseline_fingerprint")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                format!(
                    "{}:{}:{}",
                    proposal.target_kind.as_str(),
                    proposal.target_id.clone().unwrap_or_default(),
                    proposal
                        .baseline_revision
                        .map(|r| r.to_string())
                        .unwrap_or_else(|| "-".into())
                )
            });
        let experiment = EvolutionExperiment {
            id: ExperimentId::new(),
            proposal_id: proposal.id.clone(),
            specification,
            baseline_fingerprint,
            evaluator_fingerprint,
            status: "planned".into(),
            started_at: None,
            finished_at: None,
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_evolution_experiment(&experiment)?;
        if proposal.status == "candidate" || proposal.status == "proposed" {
            self.storage.set_evolution_proposal_status(
                proposal.id.as_str(),
                "experimenting",
                now,
            )?;
        }
        Ok(experiment)
    }

    pub fn get_experiment(&self, id: &str) -> Result<EvolutionExperiment, ForgeError> {
        self.storage
            .get_evolution_experiment(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("experiment not found: {id}")))
    }

    pub fn list_experiments(
        &self,
        proposal_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperiment>, ForgeError> {
        Ok(self
            .storage
            .list_evolution_experiments(proposal_id, limit)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_sample(
        &self,
        experiment_id: &str,
        fixture_id: &str,
        variant_id: &str,
        repetition: u32,
        execution_success: bool,
        checks_passed: bool,
        task_success: bool,
        duration_ms: u64,
        metrics: Value,
        environment_fingerprint: Option<&str>,
        runtime_fingerprint: Option<&str>,
    ) -> Result<EvolutionSampleRecord, ForgeError> {
        let experiment = self.get_experiment(experiment_id)?;
        if fixture_id.trim().is_empty() || variant_id.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "fixture_id and variant_id are required".into(),
            ));
        }
        let now = now_millis();
        let record = EvolutionSampleRecord {
            id: uuid::Uuid::new_v4().to_string(),
            experiment_id: experiment.id.clone(),
            fixture_id: fixture_id.to_string(),
            variant_id: variant_id.to_string(),
            repetition,
            execution_success,
            checks_passed,
            task_success,
            duration_ms,
            metrics,
            environment_fingerprint: environment_fingerprint
                .map(|s| s.to_string())
                .unwrap_or_else(|| "local".into()),
            runtime_fingerprint: runtime_fingerprint
                .map(|s| s.to_string())
                .unwrap_or_else(|| "stable".into()),
            created_at: now,
        };
        self.storage.upsert_evolution_sample(&record)?;
        if experiment.status == "planned" {
            self.storage.update_evolution_experiment_status(
                experiment.id.as_str(),
                "running",
                Some(now),
                None,
                now,
            )?;
        }
        Ok(record)
    }

    pub fn list_samples(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionSampleRecord>, ForgeError> {
        self.get_experiment(experiment_id)?;
        Ok(self.storage.list_evolution_samples(experiment_id)?)
    }

    pub fn compare_experiment(
        &self,
        experiment_id: &str,
        baseline_variant: &str,
        candidate_variant: &str,
        policy: &PromotionPolicy,
    ) -> Result<EvaluationComparison, ForgeError> {
        let experiment = self.get_experiment(experiment_id)?;
        let records = self
            .storage
            .list_evolution_samples(experiment.id.as_str())?;
        let samples: Vec<EvaluationSample> = records
            .iter()
            .map(|r| EvaluationSample {
                fixture_id: r.fixture_id.clone(),
                variant_id: r.variant_id.clone(),
                repetition: r.repetition,
                execution_success: r.execution_success,
                checks_passed: r.checks_passed,
                task_success: r.task_success,
                duration_ms: r.duration_ms,
                metrics: sample_metrics_to_map(&r.metrics),
            })
            .collect();
        let comparison = compare_evaluations(baseline_variant, candidate_variant, &samples, policy);
        self.persist_experiment_decision(experiment_id, comparison.decision.clone())?;
        Ok(comparison)
    }

    /// Persists an experiment's comparison decision to experiment status and
    /// proposal status using the standard status mapping (shared by manual
    /// `compare_experiment` and replay-driven evaluations).
    pub fn persist_experiment_decision(
        &self,
        experiment_id: &str,
        decision: PromotionDecision,
    ) -> Result<(), ForgeError> {
        let experiment = self.get_experiment(experiment_id)?;
        let now = now_millis();
        let experiment_status = match decision {
            PromotionDecision::RequireMoreSamples => "running",
            _ => "evaluated",
        };
        self.storage.update_evolution_experiment_status(
            experiment.id.as_str(),
            experiment_status,
            experiment.started_at.or(Some(now)),
            if experiment_status == "running" {
                None
            } else {
                Some(now)
            },
            now,
        )?;
        let proposal_status = match decision {
            PromotionDecision::Promote | PromotionDecision::PromoteLimitedScope => "eligible",
            PromotionDecision::RequireHumanReview => "awaiting_approval",
            PromotionDecision::RequireMoreSamples => "experimenting",
            PromotionDecision::Reject => "rejected",
            PromotionDecision::Inconclusive => "inconclusive",
        };
        self.storage.set_evolution_proposal_status(
            experiment.proposal_id.as_str(),
            proposal_status,
            now,
        )?;
        Ok(())
    }
}
