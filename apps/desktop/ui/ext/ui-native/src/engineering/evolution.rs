use super::{limit_param, resolve_workspace, str_param};
use crate::evolution_scope::{param_project_id, project_view_id};
use crate::{host_runtime::forge_for, ui_settings::load_ui_settings};
use serde_json::{Value, json};
use std::path::Path;

fn auto_evolution_policy(params: &Value) -> forge_domain::AutoEvolutionPolicy {
    let default = forge_domain::AutoEvolutionPolicy::default();
    forge_domain::AutoEvolutionPolicy {
        min_confidence: params
            .get("min_confidence")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .unwrap_or(default.min_confidence),
        min_occurrences: params
            .get("min_occurrences")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .unwrap_or(default.min_occurrences),
        max_proposals: params
            .get("max_proposals")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(default.max_proposals),
    }
}

fn promotion_policy(params: &Value) -> forge_evaluation::PromotionPolicy {
    let default = forge_evaluation::PromotionPolicy::default();
    forge_evaluation::PromotionPolicy {
        min_paired_samples: params
            .get("min_paired_samples")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(default.min_paired_samples),
        allow_new_regressions: params
            .get("allow_new_regressions")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(default.allow_new_regressions),
        require_independent_acceptance: params
            .get("require_independent_acceptance")
            .and_then(|v| v.as_bool())
            .unwrap_or(default.require_independent_acceptance),
        requires_approval: params
            .get("requires_approval")
            .and_then(|v| v.as_bool())
            .unwrap_or(default.requires_approval),
        min_relative_improvement: params
            .get("min_relative_improvement")
            .and_then(|v| v.as_f64())
            .unwrap_or(default.min_relative_improvement),
        primary_metric: str_param(params, "primary_metric")
            .unwrap_or(&default.primary_metric)
            .to_string(),
    }
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    match route {
        other if other.starts_with("/evolution/code/") => {
            crate::evolution_code::dispatch_code_route(&forge, other, params)
                .map(|value| value.to_string())
        }
        "/evolution/opportunities" | "/evolution/scan" => {
            let limit = limit_param(params, 50, 500);
            let service = forge.evolution();
            let opportunities = if route == "/evolution/scan" {
                let all = service.scan_opportunities().map_err(|e| e.to_string())?;
                crate::evolution_scope::filter_opportunities(all, params)
            } else {
                let all = service
                    .list_opportunities(limit.max(500))
                    .map_err(|e| e.to_string())?;
                crate::evolution_scope::filter_opportunities(all, params)
                    .into_iter()
                    .take(limit)
                    .collect()
            };
            Ok(json!({"opportunities": opportunities}).to_string())
        }
        "/evolution/draft_inputs" => {
            let policy = auto_evolution_policy(params);
            let pid = project_view_id(params).flatten();
            let inputs = forge
                .evolution()
                .draft_inputs_for_project(&policy, pid.as_deref())
                .map_err(|e| e.to_string())?;
            Ok(json!({"inputs": inputs}).to_string())
        }
        "/evolution/auto_evolve" => {
            let policy = auto_evolution_policy(params);
            let service = forge.evolution();
            let mut drafts: Vec<forge_domain::ProposalDraft> = params
                .get("drafts")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let mut drafted_by = if drafts.is_empty() {
                "rule"
            } else {
                "provided"
            }
            .to_string();
            let use_model = params
                .get("use_model")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let mut model_error: Option<String> = None;
            let pid = project_view_id(params).flatten();
            if drafts.is_empty() && use_model {
                match service.draft_inputs_for_project(&policy, pid.as_deref()) {
                    Ok(inputs) if !inputs.is_empty() => {
                        let model = crate::parse_model_param(params);
                        let thinking = str_param(params, "thinkingLevel").map(str::to_string);
                        match crate::evolution_ai::draft_proposals_with_model(
                            data_dir, &inputs, model, thinking,
                        ) {
                            Ok(llm_drafts) if !llm_drafts.is_empty() => {
                                drafts = llm_drafts;
                                drafted_by = "llm".to_string();
                            }
                            Ok(_) => {}
                            Err(err) => model_error = Some(err),
                        }
                    }
                    Ok(_) => {}
                    Err(err) => model_error = Some(err.to_string()),
                }
            }
            let all = service.scan_opportunities().map_err(|e| e.to_string())?;
            let opportunities = if pid.is_some() {
                crate::evolution_scope::filter_opportunities(all, params)
            } else {
                all
            };
            let report = service
                .auto_propose_with_drafts(&opportunities, &policy, &drafts)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "report": report,
                "drafts": drafts.len(),
                "drafted_by": drafted_by,
                "model_error": model_error,
            })
            .to_string())
        }
        "/evolution/effectiveness" => {
            let service = forge.evolution();
            let limit = limit_param(params, 50, 500);
            let rows = if let Some(pid) = project_view_id(params) {
                service
                    .effectiveness_for_project(pid.as_deref(), limit)
                    .map_err(|e| e.to_string())?
            } else {
                service.effectiveness(limit).map_err(|e| e.to_string())?
            };
            Ok(json!({"rows": rows}).to_string())
        }
        "/evolution/insights/analyze" => crate::evolution_insights::analyze_route(data_dir, params),
        "/evolution/insights/apply" => crate::evolution_insights::apply_route(data_dir, params),
        "/evolution/send_to_lab" => {
            let proposal_id = str_param(params, "proposal_id").ok_or("missing proposal_id")?;
            let workspace = resolve_workspace(&forge, params)?;
            let candidate = forge
                .evolution()
                .send_to_lab(proposal_id, &workspace)
                .map_err(|e| e.to_string())?;
            Ok(json!({"candidate": candidate}).to_string())
        }
        "/evolution/proposals" => {
            let limit = limit_param(params, 50, 500);
            let service = forge.evolution();
            let all = service
                .list_proposals(limit.max(500))
                .map_err(|e| e.to_string())?;
            let opp_projects: std::collections::HashMap<String, String> = service
                .list_opportunities(1000)
                .unwrap_or_default()
                .into_iter()
                .map(|o| (o.id.to_string(), o.project_id))
                .collect();
            let proposals: Vec<_> =
                crate::evolution_scope::filter_proposals(all, &opp_projects, params)
                    .into_iter()
                    .take(limit)
                    .collect();
            Ok(json!({"proposals": proposals}).to_string())
        }
        "/evolution/experiments" => {
            let limit = limit_param(params, 50, 500);
            let proposal_id = str_param(params, "proposal_id");
            let experiments = forge
                .evolution()
                .list_experiments(proposal_id, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({"experiments": experiments}).to_string())
        }
        "/evolution/active" => {
            let all = forge
                .evolution()
                .list_active_revisions()
                .map_err(|e| e.to_string())?;
            let active = crate::evolution_scope::filter_pointers(all, params);
            Ok(json!({"active": active}).to_string())
        }
        "/evolution/promotions" => {
            let limit = limit_param(params, 50, 500);
            let all = forge
                .evolution()
                .list_promotions(limit.max(500))
                .map_err(|e| e.to_string())?;
            let promotions: Vec<_> = crate::evolution_scope::filter_promotions(all, params)
                .into_iter()
                .take(limit)
                .collect();
            Ok(json!({"promotions": promotions}).to_string())
        }
        "/evolution/propose_agent" => {
            let agent_id = str_param(params, "agent_id").ok_or("missing agent_id")?;
            let hypothesis = str_param(params, "hypothesis").ok_or("missing hypothesis")?;
            let mutation = params.get("mutation").cloned().ok_or("missing mutation")?;
            let opportunity_id = str_param(params, "opportunity_id");
            let proposal = forge
                .evolution()
                .create_agent_candidate(opportunity_id, agent_id, hypothesis, &mutation)
                .map_err(|e| e.to_string())?;
            Ok(json!({"proposal": proposal}).to_string())
        }
        "/evolution/propose_config" => {
            let target_kind = str_param(params, "target_kind")
                .or_else(|| str_param(params, "targetKind"))
                .ok_or("missing target_kind")?;
            let target_id = str_param(params, "target_id")
                .or_else(|| str_param(params, "targetId"))
                .unwrap_or("global");
            let config = params
                .get("config")
                .cloned()
                .ok_or("missing config object")?;
            let hypothesis = str_param(params, "hypothesis").unwrap_or("手动提出的运行时配置改进");
            let opportunity_id = str_param(params, "opportunity_id");
            let risk = str_param(params, "risk");
            let proposal = forge
                .evolution()
                .create_config_candidate(
                    opportunity_id,
                    target_kind,
                    target_id,
                    config,
                    hypothesis,
                    risk,
                )
                .map_err(|e| e.to_string())?;
            Ok(json!({"proposal": proposal, "proposalId": proposal.id.as_str()}).to_string())
        }
        "/evolution/promote" => {
            let proposal_id = str_param(params, "proposal_id").ok_or("missing proposal_id")?;
            let approved_by = str_param(params, "approved_by");
            let service = forge.evolution();
            let proposal = service
                .get_proposal(proposal_id)
                .map_err(|e| e.to_string())?;
            let opp_pid = proposal
                .opportunity_id
                .as_ref()
                .and_then(|id| service.get_opportunity(id.as_str()).ok())
                .map(|o| o.project_id);
            let settings_pid = load_ui_settings(data_dir).project_id;
            let (scope_kind, scope_id, scope_override) = crate::evolution_scope::promote_scope(
                &proposal,
                opp_pid.as_deref(),
                params,
                settings_pid.as_deref(),
            );
            let force = params
                .get("force")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reason =
                str_param(params, "override_reason").or_else(|| str_param(params, "reason"));
            let (promotion, active) = forge
                .evolution()
                .promote_with_options(
                    proposal_id,
                    approved_by,
                    &scope_kind,
                    &scope_id,
                    force,
                    reason,
                    scope_override,
                )
                .map_err(|e| e.to_string())?;
            let mut change = proposal.proposed_change.clone();
            if let Some(obj) = change.as_object_mut() {
                obj.insert(
                    "project_scope_id".into(),
                    json!(if scope_kind == "project" {
                        scope_id.as_str()
                    } else {
                        "global"
                    }),
                );
                obj.insert(
                    "scope_preference".into(),
                    json!(if scope_kind == "project" {
                        "project"
                    } else {
                        "global"
                    }),
                );
            }
            let _ = forge.storage.set_evolution_proposal_change(
                proposal_id,
                &change.to_string(),
                forge_domain::now_millis(),
            );
            Ok(json!({"promotion": promotion, "active": active}).to_string())
        }
        "/evolution/experiment/create" => {
            let proposal_id = str_param(params, "proposal_id").ok_or("missing proposal_id")?;
            let spec = params
                .get("specification")
                .or_else(|| params.get("spec"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let experiment = forge
                .evolution()
                .create_experiment(proposal_id, spec)
                .map_err(|e| e.to_string())?;
            Ok(json!({"experiment": experiment}).to_string())
        }
        "/evolution/experiment/sample" => {
            let experiment_id =
                str_param(params, "experiment_id").ok_or("missing experiment_id")?;
            let fixture_id = str_param(params, "fixture_id").ok_or("missing fixture_id")?;
            let variant_id = str_param(params, "variant_id").ok_or("missing variant_id")?;
            let repetition = params
                .get("repetition")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            let execution_success = params
                .get("execution_success")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let checks_passed = params
                .get("checks_passed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let task_success = params
                .get("task_success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let duration_ms = params
                .get("duration_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let metrics = params.get("metrics").cloned().unwrap_or_else(|| json!({}));
            let sample = forge
                .evolution()
                .record_sample(
                    experiment_id,
                    fixture_id,
                    variant_id,
                    repetition,
                    execution_success,
                    checks_passed,
                    task_success,
                    duration_ms,
                    metrics,
                    str_param(params, "environment_fingerprint"),
                    str_param(params, "runtime_fingerprint"),
                )
                .map_err(|e| e.to_string())?;
            Ok(json!({"sample": sample}).to_string())
        }
        "/evolution/experiment/samples" => {
            let experiment_id =
                str_param(params, "experiment_id").ok_or("missing experiment_id")?;
            let samples = forge
                .evolution()
                .list_samples(experiment_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({"samples": samples}).to_string())
        }
        "/evolution/experiment/compare" => {
            let experiment_id =
                str_param(params, "experiment_id").ok_or("missing experiment_id")?;
            let baseline = str_param(params, "baseline").unwrap_or("baseline");
            let candidate = str_param(params, "candidate").unwrap_or("candidate");
            let policy = promotion_policy(params);
            let comparison = forge
                .evolution()
                .compare_experiment(experiment_id, baseline, candidate, &policy)
                .map_err(|e| e.to_string())?;
            Ok(json!({"comparison": comparison}).to_string())
        }
        "/evolution/experiment/replay" => {
            let proposal_id = str_param(params, "proposal_id")
                .or_else(|| str_param(params, "proposalId"))
                .ok_or("missing proposal_id")?
                .to_string();
            let fixture_dir = str_param(params, "fixtureDir").map(str::to_string);
            let reps = params
                .get("repetitions")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let model_ref = str_param(params, "modelRef").and_then(|raw| {
                raw.split_once("::")
                    .map(|(provider, id)| forge_protocol::runtime::ModelRef {
                        provider: provider.to_string(),
                        id: id.to_string(),
                    })
            });
            let res = crate::evolution_eval::start_replay_job(
                forge.data_dir.clone(),
                proposal_id,
                fixture_dir,
                reps,
                model_ref,
            )?;
            Ok(res.to_string())
        }
        "/evolution/job/status" => {
            let job_id = str_param(params, "jobId")
                .or_else(|| str_param(params, "job_id"))
                .ok_or("missing jobId")?;
            let res = crate::evolution_eval::job_status_json(job_id)?;
            Ok(res.to_string())
        }
        "/evolution/fixtures/default" => {
            let dir = crate::evolution_eval::default_fixture_display_dir(&forge.data_dir);
            Ok(json!({ "defaultFixtureDir": dir }).to_string())
        }
        "/evolution/reject" => {
            let proposal_id = str_param(params, "proposal_id").ok_or("missing proposal_id")?;
            let proposal = forge
                .evolution()
                .reject_proposal(proposal_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({"proposal": proposal}).to_string())
        }
        "/evolution/rollback" => {
            let target_kind = str_param(params, "target_kind").ok_or("missing target_kind")?;
            let target_id = str_param(params, "target_id").ok_or("missing target_id")?;
            let approved_by = str_param(params, "approved_by");
            let pointers = forge
                .evolution()
                .list_active_revisions()
                .map_err(|e| e.to_string())?;
            let settings_pid = load_ui_settings(data_dir).project_id;
            let current_pid = param_project_id(params).or(settings_pid);
            let (scope_kind, scope_id) = crate::evolution_scope::rollback_scope(
                &pointers,
                target_kind,
                target_id,
                params,
                current_pid.as_deref(),
            );
            let (promotion, active) = forge
                .evolution()
                .rollback(target_kind, target_id, &scope_kind, &scope_id, approved_by)
                .map_err(|e| e.to_string())?;
            Ok(json!({"promotion": promotion, "active": active}).to_string())
        }
        other => Err(format!("unknown engineering route: {other}")),
    }
}
