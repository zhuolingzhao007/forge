//! Background LLM proposal drafter for run/mission completion.
//! Coalesces bursts of parallel completions through one worker channel so
//! concurrent task finishes never fan out into many concurrent model calls.
//! Proposals are never auto-promoted — human review/approval stays mandatory.

use super::*;
use forge_domain::AutoEvolutionPolicy;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};

fn model_from_settings(data_dir: &Path) -> Option<(String, String)> {
    let settings = load_ui_settings(data_dir);
    let raw = settings.model?;
    if raw.is_empty() || raw == "auto" {
        return None;
    }
    raw.split_once("::")
        .map(|(p, m)| (p.to_string(), m.to_string()))
}

fn run_one_cycle(forge: &Arc<Forge>, data_dir: &Path) {
    let settings = load_ui_settings(data_dir);
    if !settings.auto_evolve.unwrap_or(true) {
        return;
    }
    let policy = AutoEvolutionPolicy::default();
    let inputs = match forge.evolution().draft_inputs(&policy) {
        Ok(inputs) => inputs,
        Err(err) => {
            eprintln!("[evolve] draft_inputs failed: {err}");
            return;
        }
    };
    if inputs.is_empty() {
        return;
    }
    let model = model_from_settings(data_dir);
    let thinking = settings.thinking_level.clone();
    let llm_drafts =
        crate::evolution_ai::draft_proposals_with_model(data_dir, &inputs, model, thinking);
    let report = match llm_drafts {
        Ok(drafts) if !drafts.is_empty() => {
            let opportunities = forge
                .evolution()
                .list_opportunities(1_000)
                .unwrap_or_default();
            forge
                .evolution()
                .auto_propose_with_drafts(&opportunities, &policy, &drafts)
        }
        Ok(_) => {
            let opportunities = forge
                .evolution()
                .list_opportunities(1_000)
                .unwrap_or_default();
            forge.evolution().auto_propose(&opportunities, &policy)
        }
        Err(err) => {
            eprintln!("[evolve] LLM draft failed, using evidence-backed rule fallback: {err}");
            let opportunities = forge
                .evolution()
                .list_opportunities(1_000)
                .unwrap_or_default();
            forge.evolution().auto_propose(&opportunities, &policy)
        }
    };
    if let Ok(report) = report {
        if !report.created_proposals.is_empty() {
            eprintln!(
                "[evolve] auto-drafted {} approval-gated proposals ({} kinds skipped)",
                report.created_proposals.len(),
                report.skipped_kinds.len()
            );
        }
    }
}

fn sender() -> &'static Sender<()> {
    static TX: OnceLock<Sender<()>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<()>();
        std::thread::Builder::new()
            .name("forge-evolution-drafter".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    // Coalesce all triggers queued while a cycle ran.
                    while rx.try_recv().is_ok() {}
                    let data_dir = default_data_dir();
                    let forge = match forge_for(&data_dir) {
                        Ok(f) => f,
                        Err(err) => {
                            eprintln!("[evolve] background drafter forge unavailable: {err}");
                            continue;
                        }
                    };
                    run_one_cycle(&forge, &data_dir);
                }
            })
            .expect("spawn evolution auto drafter thread");
        tx
    })
}

/// Enqueue a non-blocking request for LLM-assisted proposal drafting.
/// Runs are coalesced so bursts of task completions share one LLM call.
pub(crate) fn schedule_auto_draft() {
    let _ = sender().send(());
}
