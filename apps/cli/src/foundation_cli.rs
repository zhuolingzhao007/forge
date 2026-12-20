use forge_application::{default_data_dir, Forge};
use forge_domain::ObservationKind;
use forge_evaluation::{
    compare_evaluations, load_independent_fixture, CommandIndependentEvaluator, EvaluationRequest,
    EvaluationSample, IndependentEvaluator, PromotionPolicy,
};
use std::path::PathBuf;

const MANIFEST_USAGE: &str = "usage:
  forge manifest show <run-id> [--data-dir DIR] [--json]
  forge manifest list [--limit N] [--data-dir DIR] [--json]";

const OBSERVATIONS_USAGE: &str = "usage:
  forge observations collect <run-id> [--data-dir DIR] [--json]
  forge observations analyze <run-id> [--data-dir DIR] [--json]
  forge observations list [--run ID] [--kind KIND] [--limit N] [--data-dir DIR] [--json]";

const EVALUATE_USAGE: &str = "usage:
  forge evaluate fixture <fixture-dir> --workspace DIR [--variant ID] [--execution-failed] [--json]
  forge evaluate prepare <fixture-dir> <workspace-dir> [--force]   # copy only fixture source/ into workspace (refuses non-empty dir unless --force)
  forge evaluate compare <samples.json> --baseline NAME --candidate NAME [--min-samples N] [--allow-regressions N] [--no-approval] [--min-improvement F] [--primary-metric M] [--json]";

pub fn cmd_manifest(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{MANIFEST_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{MANIFEST_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut limit = 20usize;
    let mut positional = Vec::new();
    let mut iter = rest.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other if other.starts_with('-') => return Err(format!("unknown manifest option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.manifests();
    match sub {
        "show" | "inspect" => {
            let run_id = positional.first().ok_or("manifest show requires <run-id>")?;
            let manifest = service
                .get(run_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("execution manifest not found for run: {run_id}"))?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?);
            } else {
                println!("run: {}", manifest.run_id);
                println!("fingerprint: {}", manifest.fingerprint);
                println!("forge_version: {}", manifest.forge_version);
                println!("model: {}", manifest.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_else(|| "unavailable".into()));
                println!("project_snapshot: {}", manifest.project_snapshot.as_ref().map(|s| s.as_str()).unwrap_or("-"));
                if let Some(agent) = &manifest.agent {
                    println!("agent: {}@{} hash={}", agent.agent_id, agent.revision, agent.content_hash);
                }
                if !manifest.agents.is_empty() {
                    let agents: Vec<String> = manifest.agents.iter().map(|a| format!("{}@{}", a.agent_id, a.revision)).collect();
                    println!("agents: {}", agents.join(", "));
                }
                println!("skills: {}", manifest.skills.iter().map(|s| format!("{}@{}", s.skill_id, s.version)).collect::<Vec<_>>().join(", "));
                println!("knowledge: {} item(s)", manifest.knowledge.len());
                println!("tools: {}", manifest.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>().join(", "));
                println!("providers: {}", manifest.providers.iter().map(|p| format!("{}:{}", p.kind, p.provider_id)).collect::<Vec<_>>().join(", "));
                println!("policy_fingerprint: {}", manifest.policy_fingerprint);
                println!("pi_sdk_version: {}", manifest.pi_sdk_version.as_deref().unwrap_or("unavailable"));
                println!("context_manifest: {}", manifest.context_manifest.as_deref().unwrap_or("unavailable"));
                if !manifest.unavailable.is_empty() {
                    println!("unavailable: {}", manifest.unavailable.join("; "));
                }
            }
        }
        "list" => {
            let list = service.list(limit).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
            } else if list.is_empty() {
                println!("no execution manifests");
            } else {
                for m in &list {
                    println!(
                        "{}\t{}\tmodel={}\tsnapshot={}\ttools={}",
                        m.run_id,
                        m.fingerprint,
                        m.model.as_ref().map(|m| format!("{}/{}", m.provider, m.id)).unwrap_or_else(|| "-".into()),
                        m.project_snapshot.as_ref().map(|s| s.as_str()).unwrap_or("-"),
                        m.tools.len()
                    );
                }
            }
        }
        other => return Err(format!("unknown manifest subcommand: {other}\n{MANIFEST_USAGE}")),
    }
    Ok(0)
}

pub fn cmd_observations(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{OBSERVATIONS_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{OBSERVATIONS_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut run_filter: Option<String> = None;
    let mut kind_filter: Option<ObservationKind> = None;
    let mut limit = 50usize;
    let mut positional = Vec::new();
    let mut iter = rest.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--run" => run_filter = Some(iter.next().ok_or("missing value for --run")?),
            "--kind" => {
                let raw = iter.next().ok_or("missing value for --kind")?;
                kind_filter = Some(ObservationKind::parse(&raw).ok_or(format!("invalid observation kind: {raw}"))?);
            }
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other if other.starts_with('-') => return Err(format!("unknown observations option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.observations();
    match sub {
        "collect" => {
            let run_id = positional.first().ok_or("observations collect requires <run-id>")?;
            let list = service.collect_run(run_id).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
            } else {
                println!("{} observation(s) for {run_id}", list.len());
                print_observations(&list);
            }
        }
        "analyze" => {
            let run_id = positional.first().ok_or("observations analyze requires <run-id>")?;
            let drafts = service.analyze(run_id).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&drafts).map_err(|e| e.to_string())?);
            } else {
                println!("{} draft observation(s) for {run_id}", drafts.len());
                for d in &drafts {
                    println!(
                        "{}\t{:?}\t{}\t{}",
                        d.kind.as_str(),
                        d.severity,
                        d.subject_key,
                        d.subject.get("message").and_then(|m| m.as_str()).unwrap_or("")
                    );
                }
            }
        }
        "list" => {
            let list = service
                .list(run_filter.as_deref(), kind_filter, limit)
                .map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
            } else if list.is_empty() {
                println!("no observations");
            } else {
                print_observations(&list);
            }
        }
        other => return Err(format!("unknown observations subcommand: {other}\n{OBSERVATIONS_USAGE}")),
    }
    Ok(0)
}

fn print_observations(list: &[forge_domain::Observation]) {
    for o in list {
        println!(
            "{}\t{}\t{:?}\trun={}\t{}\t{}",
            o.id,
            o.kind.as_str(),
            o.severity,
            o.run_id,
            o.subject.get("message").and_then(|m| m.as_str()).unwrap_or(""),
            o.metrics
        );
    }
}

pub async fn cmd_evaluate(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{EVALUATE_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{EVALUATE_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    match sub {
        "fixture" => evaluate_fixture(rest).await,
        "prepare" => evaluate_prepare(rest),
        "compare" => evaluate_compare(rest),
        other => Err(format!("unknown evaluate subcommand: {other}\n{EVALUATE_USAGE}")),
    }
}

fn evaluate_prepare(args: Vec<String>) -> Result<i32, String> {
    let mut force = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--force" => force = true,
            other if other.starts_with('-') => return Err(format!("unknown evaluate prepare option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("evaluate prepare requires <fixture-dir> <workspace-dir>".into());
    }
    let fixture = load_independent_fixture(std::path::Path::new(&positional[0]))?;
    forge_evaluation::prepare_fixture_workspace_with(&fixture, std::path::Path::new(&positional[1]), force)?;
    println!("prepared {} in {} (evaluator kept outside workspace)", fixture.id, positional[1]);
    Ok(0)
}

async fn evaluate_fixture(args: Vec<String>) -> Result<i32, String> {
    let mut workspace: Option<PathBuf> = None;
    let mut variant = "candidate".to_string();
    let mut execution_success = true;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" => workspace = Some(PathBuf::from(iter.next().ok_or("missing value for --workspace")?)),
            "--variant" => variant = iter.next().ok_or("missing value for --variant")?,
            "--execution-failed" => execution_success = false,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown evaluate fixture option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let fixture_dir = positional
        .first()
        .map(PathBuf::from)
        .ok_or("evaluate fixture requires <fixture-dir>")?;
    let workspace = workspace.ok_or("evaluate fixture requires --workspace DIR")?;
    let fixture = load_independent_fixture(&fixture_dir)?;
    let request = EvaluationRequest {
        fixture,
        workspace,
        variant_id: variant,
        prompt: String::new(),
        execution_success,
    };
    let outcome = CommandIndependentEvaluator
        .evaluate(&request)
        .await
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&outcome).map_err(|e| e.to_string())?);
    } else {
        println!(
            "fixture={} variant={} execution_success={} checks_passed={} task_success={} duration_ms={}",
            outcome.fixture_id,
            outcome.variant_id,
            outcome.execution_success,
            outcome.checks_passed,
            outcome.task_success,
            outcome.duration_ms
        );
        for check in &outcome.checks {
            println!("  check {} {} ({} ms)", check.id, if check.success { "passed" } else { "FAILED" }, check.duration_ms);
            if !check.success && !check.output_tail.is_empty() {
                println!("    {}", check.output_tail.replace('\n', "\n    "));
            }
        }
    }
    Ok(if outcome.task_success { 0 } else { 1 })
}

fn evaluate_compare(args: Vec<String>) -> Result<i32, String> {
    let mut baseline: Option<String> = None;
    let mut candidate: Option<String> = None;
    let mut policy = PromotionPolicy::default();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--baseline" => baseline = Some(iter.next().ok_or("missing value for --baseline")?),
            "--candidate" => candidate = Some(iter.next().ok_or("missing value for --candidate")?),
            "--min-samples" => {
                policy.min_paired_samples = iter.next().ok_or("missing value for --min-samples")?.parse().map_err(|_| "invalid --min-samples".to_string())?
            }
            "--allow-regressions" => {
                policy.allow_new_regressions = iter.next().ok_or("missing value for --allow-regressions")?.parse().map_err(|_| "invalid --allow-regressions".to_string())?
            }
            "--no-approval" => policy.requires_approval = false,
            "--min-improvement" => {
                policy.min_relative_improvement = iter.next().ok_or("missing value for --min-improvement")?.parse().map_err(|_| "invalid --min-improvement".to_string())?
            }
            "--primary-metric" => policy.primary_metric = iter.next().ok_or("missing value for --primary-metric")?,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown evaluate compare option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let samples_path = positional.first().ok_or("evaluate compare requires <samples.json>")?;
    let baseline = baseline.ok_or("evaluate compare requires --baseline NAME")?;
    let candidate = candidate.ok_or("evaluate compare requires --candidate NAME")?;
    let text = std::fs::read_to_string(samples_path).map_err(|e| format!("{samples_path}: {e}"))?;
    let samples: Vec<EvaluationSample> = serde_json::from_str(&text).map_err(|e| format!("{samples_path}: {e}"))?;
    let comparison = compare_evaluations(&baseline, &candidate, &samples, &policy);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&comparison).map_err(|e| e.to_string())?);
    } else {
        println!(
            "comparison baseline={} candidate={} fixtures={} pairs={}",
            comparison.baseline_variant, comparison.candidate_variant, comparison.fixture_count, comparison.quality.pairs
        );
        println!(
            "quality: baseline_passed={} candidate_passed={} improvements={} regressions={} delta={:.3}",
            comparison.quality.baseline_passed,
            comparison.quality.candidate_passed,
            comparison.quality.improvements,
            comparison.quality.regressions,
            comparison.quality.pass_rate_delta
        );
        if let Some(duration) = &comparison.duration {
            println!(
                "duration: baseline_median={:.0}ms candidate_median={:.0}ms delta={:.0}ms ratio={:?} improvement={:?}",
                duration.baseline_median,
                duration.candidate_median,
                duration.median_delta,
                duration.median_ratio,
                duration.relative_improvement
            );
        }
        for (name, metric) in &comparison.metrics {
            println!(
                "metric {name}: baseline={:.2} candidate={:.2} improved={}",
                metric.baseline_median, metric.candidate_median, metric.improved
            );
        }
        println!(
            "gates: checks_complete={} sufficient_evidence={} policy_violation={}",
            comparison.required_checks_complete,
            comparison.sufficient_evidence,
            comparison.has_policy_violation
        );
        println!("decision: {:?}", comparison.decision);
    }
    Ok(0)
}
