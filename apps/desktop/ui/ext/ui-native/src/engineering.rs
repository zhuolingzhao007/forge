//! Read-mostly engineering routes: Fabric layers/snapshots, Graph context,
//! Evolution Center and Lab release approval gates.

use super::*;

use forge_codegraph::{EngineeringGraphService, EngineeringQuery, EngineeringQueryResult};
use forge_domain::GLOBAL_SCOPE_ID;
use forge_workspace::{Materializer, VirtualWorkspace};

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn limit_param(params: &Value, default: usize, max: usize) -> usize {
    params
        .get("limit")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(default)
        .clamp(1, max)
}

fn scope_params(params: &Value) -> (String, String) {
    (
        str_param(params, "scope_kind")
            .unwrap_or("global")
            .to_string(),
        str_param(params, "scope_id")
            .unwrap_or(GLOBAL_SCOPE_ID)
            .to_string(),
    )
}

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

fn safe_segment(raw: &str) -> Result<&str, String> {
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid id for path".into());
    }
    Ok(raw)
}

fn resolve_workspace(forge: &Forge, params: &Value) -> Result<PathBuf, String> {
    if let Some(workspace) = str_param(params, "workspace") {
        let path = std::fs::canonicalize(workspace).map_err(|e| format!("workspace: {e}"))?;
        if !path.is_dir() {
            return Err("workspace is not a directory".into());
        }
        return Ok(path);
    }
    let projects = forge.projects.list().map_err(|e| e.to_string())?;
    let wanted = str_param(params, "project_id");
    let project = match wanted {
        Some(id) => projects.iter().find(|p| p.id.as_str() == id),
        None => projects.first(),
    }
    .ok_or("no workspace or project selected")?;
    Ok(PathBuf::from(&project.root))
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    match route {
        "/fabric/snapshots" => {
            let project_id = str_param(params, "project_id");
            let limit = limit_param(params, 50, 500);
            let snapshots = forge
                .storage
                .list_project_snapshots(project_id, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({"snapshots": snapshots}).to_string())
        }
        "/fabric/layers" => {
            let snapshot = str_param(params, "snapshot_id");
            let limit = limit_param(params, 50, 500);
            let layers = forge
                .storage
                .list_workspace_layers(snapshot, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({"layers": layers}).to_string())
        }
        "/fabric/layer/fork" => {
            let snapshot_id = str_param(params, "snapshot_id").ok_or("missing snapshot_id")?;
            let owner = str_param(params, "owner").unwrap_or("ui");
            let workspace =
                VirtualWorkspace::fork(forge.storage.clone(), data_dir, snapshot_id, Some(owner))
                    .map_err(|e| e.to_string())?;
            Ok(json!({"layer": workspace.layer()}).to_string())
        }
        "/fabric/layer/write" => {
            let layer_id = str_param(params, "layer_id").ok_or("missing layer_id")?;
            let path = str_param(params, "path").ok_or("missing path")?;
            let content = params
                .get("content")
                .and_then(|v| v.as_str())
                .ok_or("missing content")?;
            let mut workspace = VirtualWorkspace::open(forge.storage.clone(), data_dir, layer_id)
                .map_err(|e| e.to_string())?;
            let expected = match workspace.effective_leaves().get(path) {
                Some(forge_domain::TreeEntry::File { content, .. }) => Some(*content),
                _ => None,
            };
            let written = workspace
                .write_file(path, content.as_bytes(), expected, None)
                .map_err(|e| e.to_string())?;
            Ok(json!({"write": written, "layer": workspace.layer()}).to_string())
        }
        "/fabric/layer/diff" => {
            let layer_id = str_param(params, "layer_id").ok_or("missing layer_id")?;
            let workspace = VirtualWorkspace::open(forge.storage.clone(), data_dir, layer_id)
                .map_err(|e| e.to_string())?;
            let diff = workspace.diff_against_base().map_err(|e| e.to_string())?;
            Ok(json!({"layer": workspace.layer(), "diff": diff}).to_string())
        }
        "/fabric/materialize" => {
            if let Some(candidate_id) = str_param(params, "candidate_id") {
                let materialized = forge
                    .lab()
                    .materialize_candidate(candidate_id)
                    .map_err(|e| e.to_string())?;
                return Ok(json!({"materialized": materialized}).to_string());
            }
            let layer_id =
                str_param(params, "layer_id").ok_or("missing layer_id or candidate_id")?;
            let safe_id = safe_segment(layer_id)?;
            let workspace = VirtualWorkspace::open(forge.storage.clone(), data_dir, layer_id)
                .map_err(|e| e.to_string())?;
            let snapshot = workspace.checkpoint_snapshot().map_err(|e| e.to_string())?;
            let dest = data_dir.join("fabric/materialized").join(safe_id);
            let materializer = Materializer::new(workspace.objects().clone());
            let materialized = materializer
                .materialize_snapshot(snapshot.id.as_str(), &dest)
                .map_err(|e| e.to_string())?;
            Ok(json!({"snapshot": snapshot, "materialized": materialized}).to_string())
        }
        "/graph/context" => {
            let root = resolve_workspace(&forge, params)?;
            let mut symbols: Vec<String> = Vec::new();
            if let Some(list) = params.get("symbols").and_then(|v| v.as_array()) {
                for item in list {
                    if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        if !symbols.iter().any(|x| x == s) {
                            symbols.push(s.to_string());
                        }
                    }
                }
            } else if let Some(raw) = str_param(params, "symbols") {
                for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !symbols.iter().any(|x| x == part) {
                        symbols.push(part.to_string());
                    }
                }
            }
            if symbols.is_empty() {
                return Err("missing symbols".into());
            }
            let depth = params
                .get("depth")
                .and_then(|v| v.as_u64())
                .unwrap_or(2)
                .clamp(1, 4) as usize;
            let max_tokens = params
                .get("max_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(6000)
                .clamp(500, 40000) as usize;
            let context = EngineeringGraphService::local()
                .context(&root, &symbols, depth, Some(max_tokens))
                .map_err(|e| e.to_string())?;
            Ok(json!({"context": context}).to_string())
        }
        "/graph/search" => {
            let root = resolve_workspace(&forge, params)?;
            let query = params
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let limit = limit_param(params, 80, 100);
            match EngineeringGraphService::local()
                .query(
                    &root,
                    &EngineeringQuery::FindSymbol {
                        query,
                        limit: Some(limit),
                    },
                )
                .map_err(|e| e.to_string())?
            {
                EngineeringQueryResult::Symbols {
                    metadata,
                    symbols,
                    truncated,
                } => Ok(
                    json!({"metadata": metadata, "symbols": symbols, "truncated": truncated})
                        .to_string(),
                ),
                _ => Err("unexpected graph search result".into()),
            }
        }
        "/graph/impact" => {
            let root = resolve_workspace(&forge, params)?;
            let symbol = str_param(params, "symbol")
                .ok_or("missing symbol")?
                .to_string();
            let depth = params
                .get("depth")
                .and_then(|v| v.as_u64())
                .unwrap_or(2)
                .clamp(1, 4) as usize;
            match EngineeringGraphService::local()
                .query(
                    &root,
                    &EngineeringQuery::Impact {
                        symbol,
                        depth: Some(depth),
                    },
                )
                .map_err(|e| e.to_string())?
            {
                EngineeringQueryResult::Impact { report, .. } => {
                    Ok(json!({"report": report}).to_string())
                }
                _ => Err("unexpected graph impact result".into()),
            }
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
            let pid = if str_param(params, "view_scope") == Some("project") {
                str_param(params, "project_id").or_else(|| str_param(params, "projectId"))
            } else {
                None
            };
            let inputs = forge
                .evolution()
                .draft_inputs_for_project(&policy, pid)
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
            if drafts.is_empty() && use_model {
                let pid = if str_param(params, "view_scope") == Some("project") {
                    str_param(params, "project_id").or_else(|| str_param(params, "projectId"))
                } else {
                    None
                };
                match service.draft_inputs_for_project(&policy, pid) {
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
            let project_pid = if str_param(params, "view_scope") == Some("project") {
                str_param(params, "project_id").or_else(|| str_param(params, "projectId"))
            } else {
                None
            };
            let opportunities = if project_pid.is_some() {
                let all = service.scan_opportunities().map_err(|e| e.to_string())?;
                crate::evolution_scope::filter_opportunities(all, params)
            } else {
                service.scan_opportunities().map_err(|e| e.to_string())?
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
            let rows = if str_param(params, "view_scope") == Some("project") {
                let pid =
                    str_param(params, "project_id").or_else(|| str_param(params, "projectId"));
                service
                    .effectiveness_for_project(pid, limit)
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
            let current_pid = str_param(params, "project_id")
                .or_else(|| str_param(params, "projectId"))
                .map(str::to_string)
                .or(settings_pid);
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
        "/lab/improvements" => {
            let service = forge.evolution();
            let opportunities = service
                .list_opportunities(limit_param(params, 30, 200))
                .map_err(|e| e.to_string())?;
            let proposals = service
                .list_proposals(limit_param(params, 50, 200))
                .map_err(|e| e.to_string())?;
            Ok(json!({"opportunities": opportunities, "proposals": proposals}).to_string())
        }
        "/lab/candidates" => {
            let candidates = forge
                .lab()
                .list_candidates(limit_param(params, 50, 200))
                .map_err(|e| e.to_string())?;
            Ok(json!({"candidates": candidates}).to_string())
        }
        "/lab/candidate/create" => {
            let snapshot = str_param(params, "snapshot_id").ok_or("missing snapshot_id")?;
            let project = str_param(params, "project_id");
            let candidate = forge
                .lab()
                .create_candidate(project.as_deref(), &snapshot, None)
                .map_err(|e| e.to_string())?;
            Ok(json!({"candidate": candidate}).to_string())
        }
        "/lab/releases" => {
            let target = str_param(params, "target");
            let bundles = forge
                .lab()
                .list_bundles(target, limit_param(params, 50, 200))
                .map_err(|e| e.to_string())?;
            let active: Vec<_> = forge
                .evolution()
                .list_active_revisions()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|p| p.target_kind == forge_domain::RUNTIME_BUNDLE_TARGET_KIND)
                .collect();
            Ok(json!({"bundles": bundles, "active": active}).to_string())
        }
        "/lab/active" => {
            let target = str_param(params, "target").ok_or("missing target")?;
            let (scope_kind, scope_id) = scope_params(params);
            let active = forge
                .lab()
                .active_bundle(target, &scope_kind, &scope_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({"active": active}).to_string())
        }
        "/lab/promote" => {
            let bundle_id = str_param(params, "bundle_id").ok_or("missing bundle_id")?;
            let approved_by = str_param(params, "approved_by");
            let (scope_kind, scope_id) = scope_params(params);
            let (promotion, active) = forge
                .lab()
                .promote_bundle(bundle_id, approved_by, &scope_kind, &scope_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({"promotion": promotion, "active": active}).to_string())
        }
        "/lab/rollback" => {
            let target = str_param(params, "target").ok_or("missing target")?;
            let approved_by = str_param(params, "approved_by");
            let (scope_kind, scope_id) = scope_params(params);
            let (promotion, active) = forge
                .lab()
                .rollback_bundle(target, &scope_kind, &scope_id, approved_by)
                .map_err(|e| e.to_string())?;
            Ok(json!({"promotion": promotion, "active": active}).to_string())
        }
        other => Err(format!("unknown engineering route: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-ui-eng-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn engineering_routes_validate_params_and_return_json_shapes() {
        let dir = temp_dir("routes");
        let data = dir.join("data");
        let workspace = dir.join("ws");
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        std::fs::write(
            workspace.join("src/orders.ts"),
            "export function OrdersSheet() { return 1; }\n",
        )
        .unwrap();
        std::fs::write(
            workspace.join("src/screen.ts"),
            "import { OrdersSheet } from \"./orders\";\nexport function screen() { return OrdersSheet(); }\n",
        )
        .unwrap();
        std::fs::write(
            workspace.join("src/orders.test.ts"),
            "import { OrdersSheet } from \"./orders\";\nOrdersSheet();\n",
        )
        .unwrap();
        let symbols = vec!["OrdersSheet".to_string()];
        let out = handle(
            "/graph/context",
            &json!({"workspace": workspace, "symbols": symbols, "depth": 1}),
            &data,
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            parsed["context"]["results"][0]["symbol"]["name"],
            "OrdersSheet"
        );
        assert_eq!(
            parsed["context"]["results"][0]["consumers"][0]["path"],
            "src/screen.ts"
        );

        let search: Value = serde_json::from_str(
            &handle(
                "/graph/search",
                &json!({"workspace": workspace, "query": "Orders"}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(search["symbols"][0]["name"], "OrdersSheet");
        let all: Value = serde_json::from_str(
            &handle(
                "/graph/search",
                &json!({"workspace": workspace, "query": ""}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert!(all["symbols"].as_array().unwrap().len() >= 2);

        let impact: Value = serde_json::from_str(
            &handle(
                "/graph/impact",
                &json!({"workspace": workspace, "symbol": "OrdersSheet", "depth": 1}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(impact["report"]["symbol"]["name"], "OrdersSheet");
        assert!(impact["report"]["affected_files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "src/screen.ts" && f["distance"] == 1));
        assert!(impact["report"]["tests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t.as_str() == Some("src/orders.test.ts")));
        assert!(handle(
            "/graph/impact",
            &json!({"workspace": workspace, "symbol": "Missing"}),
            &data
        )
        .is_err());
        assert!(handle(
            "/graph/search",
            &json!({"workspace": "/definitely/not/here"}),
            &data
        )
        .is_err());

        let opps: Value =
            serde_json::from_str(&handle("/evolution/opportunities", &json!({}), &data).unwrap())
                .unwrap();
        assert!(opps["opportunities"].is_array());
        let effectiveness: Value =
            serde_json::from_str(&handle("/evolution/effectiveness", &json!({}), &data).unwrap())
                .unwrap();
        assert!(effectiveness["rows"].is_array());
        let draft_inputs: Value =
            serde_json::from_str(&handle("/evolution/draft_inputs", &json!({}), &data).unwrap())
                .unwrap();
        assert!(draft_inputs["inputs"].is_array());
        assert!(handle(
            "/evolution/experiment/create",
            &json!({"proposal_id": "missing"}),
            &data
        )
        .is_err());

        let releases: Value =
            serde_json::from_str(&handle("/lab/releases", &json!({}), &data).unwrap()).unwrap();
        assert!(releases["bundles"].is_array());
        assert!(releases["active"].is_array());

        assert!(handle(
            "/evolution/promote",
            &json!({"proposal_id": "missing"}),
            &data
        )
        .is_err());
        assert!(handle("/lab/promote", &json!({}), &data).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
