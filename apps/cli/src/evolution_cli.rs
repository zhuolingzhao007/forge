use forge_application::{default_data_dir, Forge};
use forge_domain::GLOBAL_SCOPE_ID;
use forge_evaluation::PromotionPolicy;
use serde_json::{json, Value};
use std::path::PathBuf;

const EVOLUTION_USAGE: &str = "usage:
  forge evolution scan [--data-dir DIR] [--json]
  forge evolution auto [--drafts FILE] [--min-confidence F] [--min-occurrences N] [--max-proposals N] [--data-dir DIR] [--json]
  forge evolution draft-inputs [--min-confidence F] [--min-occurrences N] [--max-proposals N] [--data-dir DIR] [--json]
  forge evolution effectiveness [--limit N] [--data-dir DIR] [--json]
  forge evolution opportunities [--limit N] [--data-dir DIR] [--json]
  forge evolution proposal create --target-kind KIND [--target-id ID] [--opportunity ID] --hypothesis TEXT [--change JSON] [--risk LEVEL] [--data-dir DIR] [--json]
  forge evolution propose-agent <agent-id> --hypothesis TEXT --mutation JSON [--opportunity ID] [--data-dir DIR] [--json]
  forge evolution propose-team <team-id> --hypothesis TEXT --mutation JSON [--opportunity ID] [--data-dir DIR] [--json]
  forge evolution propose-knowledge --title T --rule R --hypothesis H [--scope JSON] [--opportunity ID] [--data-dir DIR] [--json]
  forge evolution propose-skill <skill-id> (--content T | --content-file FILE) [--manifest FILE] --hypothesis H [--opportunity ID] [--data-dir DIR] [--json]
  forge evolution propose-config <target-kind> <target-id> --config JSON --hypothesis H [--risk LEVEL] [--opportunity ID] [--data-dir DIR] [--json]
  forge evolution active-config --target-kind KIND --target-id ID [--scope-kind global] [--scope-id *] [--data-dir DIR] [--json]
  forge evolution proposals [--limit N] [--data-dir DIR] [--json]
  forge evolution experiment create <proposal-id> [--spec JSON] [--data-dir DIR] [--json]
  forge evolution experiment sample <experiment-id> --fixture ID --variant ID [--repetition N] [--execution-failed] [--checks-failed] [--task-failed] [--duration-ms N] [--metrics JSON] [--env-fp S] [--runtime-fp S] [--data-dir DIR] [--json]
  forge evolution experiment compare <experiment-id> --baseline NAME --candidate NAME [--min-samples N] [--allow-regressions N] [--no-approval] [--min-improvement F] [--primary-metric M] [--data-dir DIR] [--json]
  forge evolution experiments [--proposal ID] [--limit N] [--data-dir DIR] [--json]
  forge evolution promote <proposal-id> [--approved-by NAME] [--force --reason TEXT] [--scope-kind global] [--scope-id *] [--data-dir DIR] [--json]
  forge evolution rollback --target-kind KIND --target-id ID [--scope-kind global] [--scope-id *] [--approved-by NAME] [--data-dir DIR] [--json]
  forge evolution active [--data-dir DIR] [--json]
  forge evolution promotions [--limit N] [--data-dir DIR] [--json]";

fn parse_json_arg(raw: &str, flag: &str) -> Result<Value, String> {
    serde_json::from_str(raw).map_err(|e| format!("invalid JSON for {flag}: {e}"))
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(value).map_err(|e| e.to_string())?);
    Ok(())
}

pub fn cmd_evolution(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{EVOLUTION_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{EVOLUTION_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    match sub {
        "scan" => evolution_scan(rest),
        "auto" => evolution_auto(rest),
        "draft-inputs" => evolution_draft_inputs(rest),
        "effectiveness" => evolution_effectiveness(rest),
        "opportunities" => evolution_opportunities(rest),
        "proposal" => evolution_proposal(rest),
        "propose-agent" => evolution_propose_candidate(rest, true),
        "propose-team" => evolution_propose_candidate(rest, false),
        "propose-knowledge" => evolution_propose_knowledge(rest),
        "propose-skill" => evolution_propose_skill(rest),
        "propose-config" => evolution_propose_config(rest),
        "active-config" => evolution_active_config(rest),
        "proposals" => evolution_proposals(rest),
        "experiment" => evolution_experiment(rest),
        "experiments" => evolution_experiments(rest),
        "promote" => evolution_promote(rest),
        "rollback" => evolution_rollback(rest),
        "active" => evolution_active(rest),
        "promotions" => evolution_promotions(rest),
        other => Err(format!("unknown evolution subcommand: {other}\n{EVOLUTION_USAGE}")),
    }
}

fn evolution_scan(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other => return Err(format!("unknown evolution scan option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.evolution().scan_opportunities().map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else {
        println!("{} opportunity(ies)", list.len());
        print_opportunities(&list);
    }
    Ok(0)
}

fn evolution_auto(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut policy = forge_domain::AutoEvolutionPolicy::default();
    let mut drafts_file: Option<PathBuf> = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--drafts" => drafts_file = Some(PathBuf::from(iter.next().ok_or("missing value for --drafts")?)),
            "--min-confidence" => {
                policy.min_confidence = iter.next().ok_or("missing value for --min-confidence")?.parse().map_err(|_| "invalid --min-confidence".to_string())?
            }
            "--min-occurrences" => {
                policy.min_occurrences = iter.next().ok_or("missing value for --min-occurrences")?.parse().map_err(|_| "invalid --min-occurrences".to_string())?
            }
            "--max-proposals" => {
                policy.max_proposals = iter.next().ok_or("missing value for --max-proposals")?.parse().map_err(|_| "invalid --max-proposals".to_string())?
            }
            other => return Err(format!("unknown evolution auto option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let drafts: Vec<forge_domain::ProposalDraft> = match drafts_file {
        Some(path) => {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("read drafts: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("invalid drafts JSON: {e}"))?
        }
        None => Vec::new(),
    };
    let report = if drafts.is_empty() {
        forge.evolution().auto_evolve(&policy).map_err(|e| e.to_string())?
    } else {
        forge
            .evolution()
            .auto_evolve_with_drafts(&policy, &drafts)
            .map_err(|e| e.to_string())?
    };
    if as_json {
        print_json(&report)?;
    } else {
        println!(
            "scanned={} open={} created={}",
            report.scanned_opportunities,
            report.open_opportunities,
            report.created_proposals.len()
        );
        for proposal in &report.created_proposals {
            println!(
                "{}\t{}\t{}\t{}",
                proposal.id,
                proposal.target_kind.as_str(),
                proposal.status,
                proposal.hypothesis
            );
        }
        if !report.skipped_kinds.is_empty() {
            println!("skipped: {}", report.skipped_kinds.join(", "));
        }
    }
    Ok(0)
}

fn evolution_draft_inputs(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut policy = forge_domain::AutoEvolutionPolicy::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--min-confidence" => {
                policy.min_confidence = iter.next().ok_or("missing value for --min-confidence")?.parse().map_err(|_| "invalid --min-confidence".to_string())?
            }
            "--min-occurrences" => {
                policy.min_occurrences = iter.next().ok_or("missing value for --min-occurrences")?.parse().map_err(|_| "invalid --min-occurrences".to_string())?
            }
            "--max-proposals" => {
                policy.max_proposals = iter.next().ok_or("missing value for --max-proposals")?.parse().map_err(|_| "invalid --max-proposals".to_string())?
            }
            other => return Err(format!("unknown evolution draft-inputs option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let inputs = forge.evolution().draft_inputs(&policy).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&inputs)?;
    } else if inputs.is_empty() {
        println!("no open opportunity groups to draft");
    } else {
        for input in &inputs {
            println!(
                "{}\tocc={}\truns={}\tconfidence={:.2}\tsuggested={}\tevidence={}",
                input.observation_kind,
                input.occurrences,
                input.distinct_runs,
                input.confidence,
                input.suggested_target_kind,
                input.evidence.len()
            );
        }
    }
    Ok(0)
}

fn evolution_effectiveness(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut limit = 20usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown evolution effectiveness option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let rows = forge.evolution().effectiveness(limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&rows)?;
    } else if rows.is_empty() {
        println!("no promotions recorded");
    } else {
        for row in &rows {
            println!(
                "{}:{}\t{}\tkind={}\truns={}/{}\tocc={}/{}\tverdict={}\tchange={}\tapplied={}\trollback={}",
                row.target_kind,
                row.target_id,
                row.title,
                if row.observation_kind.is_empty() { "-" } else { &row.observation_kind },
                row.runs_before,
                row.runs_after,
                row.occurrences_before,
                row.occurrences_after,
                row.verdict,
                row.change_pct.map(|p| format!("{p:+.1}%")).unwrap_or_else(|| "-".into()),
                row.applied_count,
                row.rollback_recommended
            );
        }
    }
    Ok(0)
}

fn print_opportunities(list: &[forge_domain::ImprovementOpportunity]) {    for o in list {
        println!(
            "{}\t{}\t{}\tocc={}\truns={}\tconfidence={:.2}\tstatus={}",
            o.id, o.category, o.observation_kind, o.occurrence_count, o.distinct_runs, o.confidence, o.status.as_str()
        );
    }
}

fn evolution_opportunities(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut limit = 50usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown evolution opportunities option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.evolution().list_opportunities(limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no opportunities");
    } else {
        print_opportunities(&list);
    }
    Ok(0)
}

fn evolution_proposal(args: Vec<String>) -> Result<i32, String> {
    let Some(action) = args.first().map(|s| s.as_str()) else {
        return Err("evolution proposal requires `create`".into());
    };
    if action != "create" {
        return Err(format!("unknown evolution proposal subcommand: {action}"));
    }
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target_kind: Option<String> = None;
    let mut target_id: Option<String> = None;
    let mut opportunity: Option<String> = None;
    let mut hypothesis: Option<String> = None;
    let mut change = json!({});
    let mut risk: Option<String> = None;
    let mut iter = args[1..].to_vec().into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target-kind" => target_kind = Some(iter.next().ok_or("missing value for --target-kind")?),
            "--target-id" => target_id = Some(iter.next().ok_or("missing value for --target-id")?),
            "--opportunity" => opportunity = Some(iter.next().ok_or("missing value for --opportunity")?),
            "--hypothesis" => hypothesis = Some(iter.next().ok_or("missing value for --hypothesis")?),
            "--change" => change = parse_json_arg(&iter.next().ok_or("missing value for --change")?, "--change")?,
            "--risk" => risk = Some(iter.next().ok_or("missing value for --risk")?),
            other => return Err(format!("unknown evolution proposal create option: {other}")),
        }
    }
    let target_kind = target_kind.ok_or("proposal create requires --target-kind KIND")?;
    let hypothesis = hypothesis.ok_or("proposal create requires --hypothesis TEXT")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let proposal = forge
        .evolution()
        .create_proposal(opportunity.as_deref(), &target_kind, target_id.as_deref(), &hypothesis, change, risk.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&proposal)?;
    } else {
        println!("proposal {} status={} target={}:{}", proposal.id, proposal.status, proposal.target_kind.as_str(), proposal.target_id.as_deref().unwrap_or("-"));
    }
    Ok(0)
}

fn evolution_propose_candidate(args: Vec<String>, agent: bool) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut opportunity: Option<String> = None;
    let mut hypothesis: Option<String> = None;
    let mut mutation: Option<Value> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--opportunity" => opportunity = Some(iter.next().ok_or("missing value for --opportunity")?),
            "--hypothesis" => hypothesis = Some(iter.next().ok_or("missing value for --hypothesis")?),
            "--mutation" => mutation = Some(parse_json_arg(&iter.next().ok_or("missing value for --mutation")?, "--mutation")?),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let target = positional.first().ok_or("requires <agent-id> or <team-id>")?;
    let hypothesis = hypothesis.ok_or("requires --hypothesis TEXT")?;
    let mutation = mutation.ok_or("requires --mutation JSON")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let proposal = if agent {
        forge.evolution().create_agent_candidate(opportunity.as_deref(), target, &hypothesis, &mutation)
    } else {
        forge.evolution().create_team_candidate(opportunity.as_deref(), target, &hypothesis, &mutation)
    }
    .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&proposal)?;
    } else {
        println!(
            "proposal {} status={} target={}:{} baseline={:?} candidate={:?}",
            proposal.id,
            proposal.status,
            proposal.target_kind.as_str(),
            proposal.target_id.as_deref().unwrap_or("-"),
            proposal.baseline_revision,
            proposal.candidate_revision
        );
    }
    Ok(0)
}

fn evolution_propose_knowledge(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut opportunity: Option<String> = None;
    let mut title: Option<String> = None;
    let mut rule: Option<String> = None;
    let mut hypothesis: Option<String> = None;
    let mut scope = json!({});
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--opportunity" => opportunity = Some(iter.next().ok_or("missing value for --opportunity")?),
            "--title" => title = Some(iter.next().ok_or("missing value for --title")?),
            "--rule" => rule = Some(iter.next().ok_or("missing value for --rule")?),
            "--hypothesis" => hypothesis = Some(iter.next().ok_or("missing value for --hypothesis")?),
            "--scope" => scope = parse_json_arg(&iter.next().ok_or("missing value for --scope")?, "--scope")?,
            other => return Err(format!("unknown evolution propose-knowledge option: {other}")),
        }
    }
    let title = title.ok_or("propose-knowledge requires --title T")?;
    let rule = rule.ok_or("propose-knowledge requires --rule R")?;
    let hypothesis = hypothesis.ok_or("propose-knowledge requires --hypothesis H")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let proposal = forge
        .evolution()
        .create_knowledge_candidate(opportunity.as_deref(), &title, &rule, scope, &hypothesis)
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&proposal)?;
    } else {
        println!("proposal {} status={} target=knowledge", proposal.id, proposal.status);
    }
    Ok(0)
}

fn evolution_propose_skill(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut opportunity: Option<String> = None;
    let mut content: Option<String> = None;
    let mut content_file: Option<PathBuf> = None;
    let mut manifest_file: Option<PathBuf> = None;
    let mut hypothesis: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--opportunity" => opportunity = Some(iter.next().ok_or("missing value for --opportunity")?),
            "--content" => content = Some(iter.next().ok_or("missing value for --content")?),
            "--content-file" => content_file = Some(PathBuf::from(iter.next().ok_or("missing value for --content-file")?)),
            "--manifest" => manifest_file = Some(PathBuf::from(iter.next().ok_or("missing value for --manifest")?)),
            "--hypothesis" => hypothesis = Some(iter.next().ok_or("missing value for --hypothesis")?),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let skill_id = positional.first().ok_or("propose-skill requires <skill-id>")?;
    let content = match (content, content_file) {
        (Some(text), None) => text,
        (None, Some(path)) => std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?,
        _ => return Err("propose-skill requires exactly one of --content or --content-file".into()),
    };
    let manifest = match manifest_file {
        Some(path) => Some(std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?),
        None => None,
    };
    let hypothesis = hypothesis.ok_or("propose-skill requires --hypothesis H")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let proposal = forge
        .evolution()
        .create_skill_candidate(opportunity.as_deref(), skill_id, &content, manifest.as_deref(), &hypothesis)
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&proposal)?;
    } else {
        println!("proposal {} status={} target=skill:{} candidate={:?}", proposal.id, proposal.status, skill_id, proposal.candidate_revision);
    }
    Ok(0)
}

fn evolution_propose_config(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut opportunity: Option<String> = None;
    let mut config: Option<Value> = None;
    let mut hypothesis: Option<String> = None;
    let mut risk: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--opportunity" => opportunity = Some(iter.next().ok_or("missing value for --opportunity")?),
            "--config" => config = Some(parse_json_arg(&iter.next().ok_or("missing value for --config")?, "--config")?),
            "--hypothesis" => hypothesis = Some(iter.next().ok_or("missing value for --hypothesis")?),
            "--risk" => risk = Some(iter.next().ok_or("missing value for --risk")?),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("propose-config requires <target-kind> <target-id>".into());
    }
    let config = config.ok_or("propose-config requires --config JSON")?;
    let hypothesis = hypothesis.ok_or("propose-config requires --hypothesis H")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let proposal = forge
        .evolution()
        .create_config_candidate(opportunity.as_deref(), &positional[0], &positional[1], config, &hypothesis, risk.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&proposal)?;
    } else {
        println!("proposal {} status={} target={}:{} candidate={:?}", proposal.id, proposal.status, proposal.target_kind.as_str(), positional[1], proposal.candidate_revision);
    }
    Ok(0)
}

fn evolution_active_config(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target_kind: Option<String> = None;
    let mut target_id: Option<String> = None;
    let mut scope_kind = "global".to_string();
    let mut scope_id = forge_domain::GLOBAL_SCOPE_ID.to_string();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target-kind" => target_kind = Some(iter.next().ok_or("missing value for --target-kind")?),
            "--target-id" => target_id = Some(iter.next().ok_or("missing value for --target-id")?),
            "--scope-kind" => scope_kind = iter.next().ok_or("missing value for --scope-kind")?,
            "--scope-id" => scope_id = iter.next().ok_or("missing value for --scope-id")?,
            other => return Err(format!("unknown evolution active-config option: {other}")),
        }
    }
    let target_kind = target_kind.ok_or("active-config requires --target-kind KIND")?;
    let target_id = target_id.ok_or("active-config requires --target-id ID")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let active = forge
        .evolution()
        .active_config(&target_kind, &target_id, &scope_kind, &scope_id)
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&active)?;
    } else if let Some(value) = active {
        println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
    } else {
        println!("no active config for {target_kind}:{target_id}");
    }
    Ok(0)
}

fn evolution_proposals(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut limit = 50usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown evolution proposals option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.evolution().list_proposals(limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no proposals");
    } else {
        for p in &list {
            println!(
                "{}\t{}\t{}:{}\tbase={:?}\tcand={:?}\t{}",
                p.id,
                p.status,
                p.target_kind.as_str(),
                p.target_id.as_deref().unwrap_or("-"),
                p.baseline_revision,
                p.candidate_revision,
                p.hypothesis
            );
        }
    }
    Ok(0)
}

fn evolution_experiment(args: Vec<String>) -> Result<i32, String> {
    let Some(action) = args.first().map(|s| s.as_str()) else {
        return Err("evolution experiment requires create|sample|compare".into());
    };
    let rest = args[1..].to_vec();
    match action {
        "create" => evolution_experiment_create(rest),
        "sample" => evolution_experiment_sample(rest),
        "compare" => evolution_experiment_compare(rest),
        other => Err(format!("unknown evolution experiment subcommand: {other}")),
    }
}

fn evolution_experiment_create(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut spec = json!({});
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--spec" => spec = parse_json_arg(&iter.next().ok_or("missing value for --spec")?, "--spec")?,
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let proposal_id = positional.first().ok_or("experiment create requires <proposal-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let experiment = forge.evolution().create_experiment(proposal_id, spec).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&experiment)?;
    } else {
        println!("experiment {} proposal={} status={}", experiment.id, experiment.proposal_id, experiment.status);
    }
    Ok(0)
}

fn evolution_experiment_sample(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut fixture: Option<String> = None;
    let mut variant: Option<String> = None;
    let mut repetition = 0u32;
    let mut execution_success = true;
    let mut checks_passed = true;
    let mut task_success = true;
    let mut duration_ms = 0u64;
    let mut metrics = json!({});
    let mut env_fp: Option<String> = None;
    let mut runtime_fp: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--fixture" => fixture = Some(iter.next().ok_or("missing value for --fixture")?),
            "--variant" => variant = Some(iter.next().ok_or("missing value for --variant")?),
            "--repetition" => repetition = iter.next().ok_or("missing value for --repetition")?.parse().map_err(|_| "invalid --repetition".to_string())?,
            "--execution-failed" => {
                execution_success = false;
                checks_passed = false;
                task_success = false;
            }
            "--checks-failed" => {
                checks_passed = false;
                task_success = false;
            }
            "--task-failed" => task_success = false,
            "--duration-ms" => duration_ms = iter.next().ok_or("missing value for --duration-ms")?.parse().map_err(|_| "invalid --duration-ms".to_string())?,
            "--metrics" => metrics = parse_json_arg(&iter.next().ok_or("missing value for --metrics")?, "--metrics")?,
            "--env-fp" => env_fp = Some(iter.next().ok_or("missing value for --env-fp")?),
            "--runtime-fp" => runtime_fp = Some(iter.next().ok_or("missing value for --runtime-fp")?),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let experiment_id = positional.first().ok_or("experiment sample requires <experiment-id>")?;
    let fixture = fixture.ok_or("experiment sample requires --fixture ID")?;
    let variant = variant.ok_or("experiment sample requires --variant ID")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let record = forge
        .evolution()
        .record_sample(
            experiment_id,
            &fixture,
            &variant,
            repetition,
            execution_success,
            checks_passed,
            task_success,
            duration_ms,
            metrics,
            env_fp.as_deref(),
            runtime_fp.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&record)?;
    } else {
        println!(
            "sample {} experiment={} fixture={} variant={} rep={} task_success={} duration_ms={}",
            record.id, record.experiment_id, record.fixture_id, record.variant_id, record.repetition, record.task_success, record.duration_ms
        );
    }
    Ok(0)
}

fn evolution_experiment_compare(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut baseline: Option<String> = None;
    let mut candidate: Option<String> = None;
    let mut policy = PromotionPolicy::default();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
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
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let experiment_id = positional.first().ok_or("experiment compare requires <experiment-id>")?;
    let baseline = baseline.ok_or("experiment compare requires --baseline NAME")?;
    let candidate = candidate.ok_or("experiment compare requires --candidate NAME")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let comparison = forge
        .evolution()
        .compare_experiment(experiment_id, &baseline, &candidate, &policy)
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&comparison)?;
    } else {
        println!(
            "experiment={} pairs={} baseline_passed={} candidate_passed={} improvements={} regressions={} decision={:?}",
            experiment_id,
            comparison.quality.pairs,
            comparison.quality.baseline_passed,
            comparison.quality.candidate_passed,
            comparison.quality.improvements,
            comparison.quality.regressions,
            comparison.decision
        );
    }
    Ok(0)
}

fn evolution_experiments(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut proposal: Option<String> = None;
    let mut limit = 50usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--proposal" => proposal = Some(iter.next().ok_or("missing value for --proposal")?),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown evolution experiments option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.evolution().list_experiments(proposal.as_deref(), limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no experiments");
    } else {
        for e in &list {
            println!("{}\tproposal={}\tstatus={}\tcreated={}", e.id, e.proposal_id, e.status, e.created_at);
        }
    }
    Ok(0)
}

fn evolution_promote(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut approved_by: Option<String> = None;
    let mut scope_kind = "global".to_string();
    let mut scope_id = GLOBAL_SCOPE_ID.to_string();
    let mut force = false;
    let mut reason: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--approved-by" => approved_by = Some(iter.next().ok_or("missing value for --approved-by")?),
            "--scope-kind" => scope_kind = iter.next().ok_or("missing value for --scope-kind")?,
            "--scope-id" => scope_id = iter.next().ok_or("missing value for --scope-id")?,
            "--force" => force = true,
            "--reason" => reason = Some(iter.next().ok_or("missing value for --reason")?),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let proposal_id = positional.first().ok_or("evolution promote requires <proposal-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let (promotion, pointer) = forge
        .evolution()
        .promote_with_override(
            proposal_id,
            approved_by.as_deref(),
            &scope_kind,
            &scope_id,
            force,
            reason.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&json!({"promotion": promotion, "active": pointer}))?;
    } else {
        println!(
            "promoted {}:{} {} -> {:?} (generation={}, approved_by={})",
            promotion.target_kind,
            promotion.target_id,
            promotion.old_revision.map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
            promotion.new_revision,
            pointer.generation,
            promotion.approved_by.as_deref().unwrap_or("-")
        );
    }
    Ok(0)
}

fn evolution_rollback(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target_kind: Option<String> = None;
    let mut target_id: Option<String> = None;
    let mut approved_by: Option<String> = None;
    let mut scope_kind = "global".to_string();
    let mut scope_id = GLOBAL_SCOPE_ID.to_string();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target-kind" => target_kind = Some(iter.next().ok_or("missing value for --target-kind")?),
            "--target-id" => target_id = Some(iter.next().ok_or("missing value for --target-id")?),
            "--approved-by" => approved_by = Some(iter.next().ok_or("missing value for --approved-by")?),
            "--scope-kind" => scope_kind = iter.next().ok_or("missing value for --scope-kind")?,
            "--scope-id" => scope_id = iter.next().ok_or("missing value for --scope-id")?,
            other => return Err(format!("unknown evolution rollback option: {other}")),
        }
    }
    let target_kind = target_kind.ok_or("rollback requires --target-kind KIND")?;
    let target_id = target_id.ok_or("rollback requires --target-id ID")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let (record, pointer) = forge
        .evolution()
        .rollback(&target_kind, &target_id, &scope_kind, &scope_id, approved_by.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&json!({"promotion": record, "active": pointer}))?;
    } else {
        println!(
            "rolled back {}:{} -> revision {} (generation={})",
            record.target_kind, record.target_id, pointer.active_revision, pointer.generation
        );
    }
    Ok(0)
}

fn evolution_active(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other => return Err(format!("unknown evolution active option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.evolution().list_active_revisions().map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no active revision pointers");
    } else {
        for p in &list {
            println!(
                "{}:{}\tscope={}:{}\tactive={}\tprevious={:?}\tgeneration={}",
                p.target_kind, p.target_id, p.scope_kind, p.scope_id, p.active_revision, p.previous_revision, p.generation
            );
        }
    }
    Ok(0)
}

fn evolution_promotions(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut limit = 50usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown evolution promotions option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.evolution().list_promotions(limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no promotions");
    } else {
        for p in &list {
            println!(
                "{}\t{}:{}\t{} -> {:?}\t{}\tapproved_by={}\tcreated={}",
                p.id,
                p.target_kind,
                p.target_id,
                p.old_revision.map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
                p.new_revision,
                p.decision,
                p.approved_by.as_deref().unwrap_or("-"),
                p.created_at
            );
        }
    }
    Ok(0)
}
