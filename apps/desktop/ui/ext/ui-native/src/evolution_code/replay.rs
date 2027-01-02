//! Background replay orchestration for Forge code proposals.
use super::{code_build_lock, evaluation::baseline_test_host};
use crate::evolution_eval::{
    decision_label, resolve_independent_fixture, run_harness_pair, start_job,
};
use forge_application::Forge;
use forge_application::evolution::DesktopAgentReplaySubject;
use forge_application::lab::desktop_test_path;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

/// Replay the same programming task with each compiled desktop module's Pi session.
pub(crate) fn start_code_agent_replay_job(
    data_dir: PathBuf,
    proposal_id: String,
    fixture_dir: Option<String>,
    model_ref: Option<String>,
) -> Result<Value, String> {
    let job_label = proposal_id.clone();
    let job_id = start_job("code_agent_replay", &job_label, move |log| async move {
        let _guard = code_build_lock().lock().await;
        let forge = Arc::new(Forge::open(&data_dir).map_err(|e| e.to_string())?);
        let evo = forge.evolution();
        let proposal = evo.get_proposal(&proposal_id).map_err(|e| e.to_string())?;
        let candidate = evo
            .code_candidate(&proposal_id)
            .map_err(|e| e.to_string())?;
        let candidate_bin = desktop_test_path(&candidate).map_err(|e| e.to_string())?;
        let baseline_bin = baseline_test_host(&forge.lab(), &candidate, &log).await?;
        let pi_runtime_dir = crate::host_runtime::runtime_dir();
        let fixture = resolve_independent_fixture(&data_dir, fixture_dir.as_deref())?;
        let prompt = fixture
            .request_text
            .clone()
            .or_else(|| {
                fixture
                    .request_file
                    .as_ref()
                    .and_then(|p| fs::read_to_string(p).ok())
            })
            .unwrap_or_else(|| "Complete the requested change.".into());
        let experiment = evo
            .create_experiment(
                &proposal.id.as_str(),
                json!({
                    "kind": "code_agent_replay",
                    "fixtureId": fixture.id,
                    "evaluator_fingerprint": fixture.evaluator_fingerprint,
                    "baselineBinary": baseline_bin.to_string_lossy(),
                    "candidateBinary": candidate_bin.to_string_lossy(),
                    "subjectKind": "DesktopAgentReplaySubject (PiReplaySubject) -> independent check.py",
                }),
            )
            .map_err(|e| e.to_string())?;
        let experiment_id = experiment.id.as_str().to_string();
        let runs_root = data_dir.join("evolution-runs").join(&experiment_id);
        fs::create_dir_all(&runs_root).map_err(|e| e.to_string())?;

        let baseline_subject = DesktopAgentReplaySubject {
            binary_path: baseline_bin,
            subject_id: "baseline".into(),
            kind: forge_application::SubjectKind::Installed,
            host_data_dir: data_dir.clone(),
            pi_runtime_dir: pi_runtime_dir.clone(),
            model_override: model_ref.clone(),
        };
        let candidate_subject = DesktopAgentReplaySubject {
            binary_path: candidate_bin,
            subject_id: "candidate".into(),
            kind: forge_application::SubjectKind::Candidate,
            host_data_dir: data_dir.clone(),
            pi_runtime_dir,
            model_override: model_ref,
        };
        let (rows, decision) = run_harness_pair(
            &evo,
            &experiment_id,
            &fixture,
            &runs_root,
            &prompt,
            &baseline_subject,
            &candidate_subject,
            1,
            &log,
        )
        .await?;

        let summarize = |variant: &str| {
            let sel: Vec<_> = rows.iter().filter(|r| r.variant_id == variant).collect();
            let n = sel.len().max(1) as f64;
            json!({
                "runs": sel.len(),
                "taskSuccessRate": sel.iter().filter(|r| r.task_success).count() as f64 / n,
                "avgDurationMs": (sel.iter().map(|r| r.duration_ms as f64).sum::<f64>() / n).round(),
                "samples": sel.iter().map(|r| json!({"taskSuccess": r.task_success, "durationMs": r.duration_ms})).collect::<Vec<_>>(),
            })
        };
        Ok(json!({
            "proposalId": proposal.id.as_str(),
            "experimentId": experiment_id,
            "kind": "code_agent_replay",
            "decision": decision,
            "decisionLabel": decision_label(&decision),
            "fixtureId": fixture.id,
            "baseline": summarize("baseline"),
            "candidate": summarize("candidate"),
        }))
    })?;
    Ok(json!({ "jobId": job_id, "status": "running" }))
}

// ---------------------------------------------------------------------------
// Synchronous routes (fast, non-blocking)
// ---------------------------------------------------------------------------
