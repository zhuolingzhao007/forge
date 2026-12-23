use crate::cli_support::*;
use forge_application::{default_data_dir, Forge};
use forge_domain::*;
use forge_knowledge::{ReadinessReport, RetroReport};
use std::path::PathBuf;

pub(crate) fn cmd_skills(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    if sub == "evaluate" {
        let path = args
            .get(1)
            .ok_or("skills evaluate requires a JSON file of variant observations")?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let observations: Vec<forge_intelligence::VariantObservation> =
            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        let scores = forge_intelligence::evaluate_variants(&observations);
        println!(
            "{}",
            serde_json::to_string_pretty(&scores).map_err(|e| e.to_string())?
        );
        return Ok(0);
    }
    if sub != "list" {
        return Err(format!("unknown skills subcommand: {sub}"));
    }
    let data_dir = args
        .windows(2)
        .find(|w| w[0] == "--data-dir")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap_or_else(default_data_dir);
    let registry = load_skill_registry(&data_dir)?;
    if registry.skills.is_empty() {
        println!(
            "no skills found in {}",
            default_resources_dir().join("skills").display()
        );
        return Ok(0);
    }
    for skill in &registry.skills {
        println!(
            "{}\t{}\tphases={}\ttools={}\t{}",
            skill.id,
            skill.version,
            skill.phases.join(","),
            skill.requires_tools.join(","),
            skill.description
        );
    }
    Ok(0)
}

pub(crate) async fn cmd_recover(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut mark_paused = false;
    let mut workspace: Option<PathBuf> = None;
    let mut resume_run: Option<String> = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            "--workspace" | "--cwd" => {
                workspace = Some(PathBuf::from(
                    iter.next().ok_or("missing value for --workspace")?,
                ))
            }
            "--mark-paused" => mark_paused = true,
            "--resume" | "--resume-run" => {
                resume_run = Some(iter.next().ok_or("missing value for --resume")?)
            }
            other => return Err(format!("unknown recover option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let recovery = forge.recovery();
    if let Some(root) = workspace {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let report =
            forge_application::reconcile_edits(&forge.storage, &root).map_err(|e| e.to_string())?;
        if report.checked > 0 {
            println!(
                "reconcile: checked={} applied={} not_applied={} conflicts={}",
                report.checked, report.applied, report.not_applied, report.conflicts
            );
            for entry in report.entries {
                println!("  {entry}");
            }
        }
    }
    if let Some(run_id) = resume_run {
        let state = recovery
            .get_state(&run_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("run {run_id} has no persisted resume state; cannot resume"))?;
        let data_arg = data_dir.to_string_lossy().into_owned();
        return if state.kind == "team" {
            crate::team_run::cmd_team(vec![
                "--resume-run".into(),
                run_id,
                "--data-dir".into(),
                data_arg,
            ])
            .await
        } else {
            crate::run_cmd::cmd_run(vec![
                "--resume-run".into(),
                run_id,
                "--data-dir".into(),
                data_arg,
            ])
            .await
        };
    }
    let mut stale = Vec::new();
    for project in forge.projects.list().map_err(|e| e.to_string())? {
        for run in forge
            .runs
            .list_runs(Some(project.id.as_str()), 200)
            .map_err(|e| e.to_string())?
        {
            let has_state = recovery.get_state(run.id.as_str()).ok().flatten().is_some();
            if matches!(
                run.status,
                RunStatus::Executing | RunStatus::Verifying | RunStatus::Recovering
            ) || (run.status == RunStatus::Paused && has_state)
            {
                stale.push(run);
            }
        }
    }
    if stale.is_empty() {
        println!("no interrupted runs");
        return Ok(0);
    }
    let now = now_millis();
    for run in stale {
        let state = recovery.get_state(run.id.as_str()).ok().flatten();
        let lease = recovery.get_lease(run.id.as_str()).ok().flatten();
        let checkpoint_count = recovery
            .list_checkpoints(run.id.as_str(), 1000)
            .map(|items| items.len())
            .unwrap_or(0);
        let lease_desc = lease
            .as_ref()
            .map(|l| {
                let remaining = l.expires_at.saturating_sub(now);
                format!(
                    "lease={} gen={} expires_in={}ms",
                    l.owner,
                    l.generation,
                    remaining.max(0)
                )
            })
            .unwrap_or_else(|| "lease=none".into());
        if mark_paused {
            let result = recovery
                .mark_paused(run.id.as_str())
                .map_err(|e| e.to_string())?;
            match result.outcome {
                forge_store::RunPauseOutcome::Paused => {
                    println!("{}\tpaused\t{}", run.id, run.request);
                }
                forge_store::RunPauseOutcome::AlreadyPaused => {
                    println!("{}\talready paused\t{}", run.id, run.request);
                }
                forge_store::RunPauseOutcome::Terminal => {
                    println!("{}\tterminal, skipped\t{}", run.id, run.request);
                }
                forge_store::RunPauseOutcome::Running => {
                    println!(
                        "{}\trunning, skipped ({})\t{}",
                        run.id, lease_desc, run.request
                    );
                }
                forge_store::RunPauseOutcome::NeedsReview => {
                    println!(
                        "{}\tneeds review (no confirmed interrupted state)\t{}",
                        run.id, run.request
                    );
                }
            }
        } else if let Some(state) = state {
            println!(
                "{}\t{}\tkind={} phase={} gen={} checkpoints={} {}\tresume: forge recover --resume {}\t{}",
                run.id,
                run.status.as_str(),
                state.kind,
                state.phase,
                state.generation,
                checkpoint_count,
                lease_desc,
                run.id,
                run.request
            );
        } else {
            println!(
                "{}\t{}\tno resume state\t{}",
                run.id,
                run.status.as_str(),
                run.request
            );
        }
    }
    Ok(0)
}

pub(crate) fn cmd_runs(args: Vec<String>) -> Result<i32, String> {
    let mut workspace: Option<PathBuf> = None;
    let mut data_dir = default_data_dir();
    let mut limit = 10usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = Some(PathBuf::from(next("--workspace")?)),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--limit" => {
                limit = next("--limit")?
                    .parse()
                    .map_err(|_| "invalid --limit".to_string())?
            }
            other => return Err(format!("unknown runs option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project_id = match workspace {
        Some(root) => {
            let root = root.canonicalize().map_err(|e| e.to_string())?;
            let project = forge
                .projects
                .open_project(&root)
                .map_err(|e| e.to_string())?;
            Some(project.id.to_string())
        }
        None => None,
    };
    let runs = forge
        .runs
        .list_runs(project_id.as_deref(), limit)
        .map_err(|e| e.to_string())?;
    if runs.is_empty() {
        println!("no runs");
        return Ok(0);
    }
    for run in runs {
        let request: String = run.request.chars().take(80).collect();
        println!(
            "{}\t{}\t{}\t{}\t{}",
            run.id,
            run.status.as_str(),
            run.strategy.as_str(),
            run.created_at,
            request.replace('\n', " ")
        );
    }
    Ok(0)
}

pub(crate) fn cmd_snapshot(args: Vec<String>) -> Result<i32, String> {
    let mut workspace: Option<PathBuf> = None;
    let mut data_dir = default_data_dir();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = Some(PathBuf::from(next("--workspace")?)),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--json" => {}
            other => return Err(format!("unknown snapshot option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let projects = if let Some(root) = workspace {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        vec![forge
            .projects
            .open_project(&root)
            .map_err(|e| e.to_string())?]
    } else {
        forge.projects.list().map_err(|e| e.to_string())?
    };
    let mut runs = Vec::new();
    for project in &projects {
        for run in forge
            .runs
            .list_runs(Some(project.id.as_str()), 20)
            .map_err(|e| e.to_string())?
        {
            runs.push(serde_json::json!({
                "id": run.id, "projectId": run.project_id, "request": run.request,
                "strategy": run.strategy.as_str(), "status": run.status.as_str(),
                "risk": run.risk.as_str(), "baseRevision": run.base_revision,
                "createdAt": run.created_at, "updatedAt": run.updated_at,
            }));
        }
    }
    runs.sort_by_key(|r| -r["createdAt"].as_i64().unwrap_or(0));
    runs.truncate(50);
    let snapshot = serde_json::json!({
        "sequence": forge.storage.latest_event_seq().map_err(|e| e.to_string())?,
        "projects": projects.iter().map(|p| serde_json::json!({
            "id": p.id, "name": p.name, "root": p.root, "updatedAt": p.updated_at
        })).collect::<Vec<_>>(),
        "runs": runs,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?
    );
    Ok(0)
}

pub(crate) fn cmd_knowledge(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut kind = "fact".to_string();
    let mut title = None;
    let mut content = None;
    let mut source = None;
    let mut limit = 20usize;
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| {
            iter.next()
                .cloned()
                .ok_or(format!("missing value for {name}"))
        };
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--kind" => kind = next("--kind")?,
            "--title" => title = Some(next("--title")?),
            "--content" => content = Some(next("--content")?),
            "--source" => source = Some(next("--source")?),
            "--limit" => {
                limit = next("--limit")?
                    .parse()
                    .map_err(|_| "invalid --limit".to_string())?
            }
            other => return Err(format!("unknown knowledge option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;
    let service = forge.knowledge();
    match sub {
        "add" => {
            let title = title.ok_or("knowledge add requires --title")?;
            let content = content.ok_or("knowledge add requires --content")?;
            let item = service
                .add_knowledge(
                    Some(project.id.as_str()),
                    &kind,
                    &title,
                    &content,
                    source.as_deref(),
                )
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&item).map_err(|e| e.to_string())?
            );
            Ok(0)
        }
        "list" => {
            let items = service
                .list_knowledge(Some(project.id.as_str()), limit)
                .map_err(|e| e.to_string())?;
            for item in items {
                println!(
                    "{}\t[{}]\t{}\t{}",
                    item.id, item.kind, item.title, item.content
                );
            }
            Ok(0)
        }
        "effectiveness" => {
            let rows = service
                .knowledge_effectiveness(Some(project.id.as_str()), limit)
                .map_err(|e| e.to_string())?;
            for row in rows {
                println!(
                    "{}\t{}\tapplied={}\tocc={}\tconf={:.2}\t{}",
                    row.id,
                    row.status,
                    row.applied_count,
                    row.occurrences,
                    row.confidence,
                    row.title
                );
            }
            Ok(0)
        }
        other => Err(format!("unknown knowledge subcommand: {other}")),
    }
}

pub(crate) fn cmd_experience(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "list".into());
    let mut data_dir = default_data_dir();
    let mut status_filter = None;
    let mut limit = 20usize;
    let mut id = None;
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| {
            iter.next()
                .cloned()
                .ok_or(format!("missing value for {name}"))
        };
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--status" => {
                if let Some(value) = iter.next() {
                    status_filter = Some(
                        ExperienceStatus::parse(value).ok_or(format!("invalid status: {value}"))?,
                    );
                }
            }
            "--limit" => {
                limit = next("--limit")?
                    .parse()
                    .map_err(|_| "invalid --limit".to_string())?
            }
            other if !other.starts_with('-') && id.is_none() => id = Some(other.to_string()),
            other => return Err(format!("unknown experience option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let service = forge.knowledge();
    match sub.as_str() {
        "list" => {
            for exp in service
                .list_experiences(status_filter, limit)
                .map_err(|e| e.to_string())?
            {
                println!(
                    "{}\t{}\tocc={}\tconf={:.2}\t{}\t{}",
                    exp.id,
                    exp.status.as_str(),
                    exp.occurrences,
                    exp.confidence,
                    exp.title,
                    exp.rule
                );
            }
            Ok(0)
        }
        "approve" => {
            let id = id.ok_or("experience approve requires an id")?;
            let changed = service
                .set_experience_status(&id, ExperienceStatus::Active)
                .map_err(|e| e.to_string())?;
            println!("{}", if changed { "active" } else { "not found" });
            Ok(if changed { 0 } else { 1 })
        }
        "reject" => {
            let id = id.ok_or("experience reject requires an id")?;
            let changed = service
                .set_experience_status(&id, ExperienceStatus::Deprecated)
                .map_err(|e| e.to_string())?;
            println!("{}", if changed { "deprecated" } else { "not found" });
            Ok(if changed { 0 } else { 1 })
        }
        other => Err(format!("unknown experience subcommand: {other}")),
    }
}

pub(crate) fn cmd_retro(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            other if run_id.is_none() && !other.starts_with('-') => {
                run_id = Some(other.to_string())
            }
            other => return Err(format!("unknown retro option: {other}")),
        }
    }
    let run_id = run_id.ok_or("retro requires a run id")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let report: RetroReport = forge
        .knowledge()
        .retro(&run_id)
        .map_err(|e| e.to_string())?;
    if !report.candidates.is_empty() {
        eprintln!("[retro] recorded {} candidate experience(s); review with `forge experience list` then `forge experience approve <id>`", report.candidates.len());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    Ok(0)
}

pub(crate) fn run_evolution(forge: &Forge, run_id: &str) {
    match forge.knowledge().complete_evolution(run_id) {
        Ok(report) => eprintln!(
            "[evolve] applied={} promoted={} deprecated={} retro_candidates={}",
            report.applied.len(),
            report.promoted.len(),
            report.deprecated.len(),
            report.retro.candidates.len()
        ),
        Err(err) => eprintln!("[evolve] failed: {err}"),
    }
}

pub(crate) fn cmd_evolve(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            other if run_id.is_none() && !other.starts_with('-') => {
                run_id = Some(other.to_string())
            }
            other => return Err(format!("unknown evolve option: {other}")),
        }
    }
    let run_id = run_id.ok_or("evolve requires a run id")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let report = forge
        .knowledge()
        .complete_evolution(&run_id)
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[evolve] applied={} promoted={} deprecated={} retro_candidates={}",
        report.applied.len(),
        report.promoted.len(),
        report.deprecated.len(),
        report.retro.candidates.len()
    );
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    Ok(0)
}

pub(crate) fn cmd_audit(args: Vec<String>) -> Result<i32, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut deep = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--deep" => deep = true,
            other => return Err(format!("unknown audit option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;
    let report: ReadinessReport = forge
        .knowledge()
        .readiness_audit(&root, Some(project.id.as_str()), deep)
        .map_err(|e| e.to_string())?;
    println!("readiness total: {}/100", report.total);
    for (key, score) in &report.scores {
        println!("  {key}: {score}");
    }
    println!("report: {}", report.report_path);
    Ok(0)
}

pub(crate) fn cmd_inspect(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            other if run_id.is_none() && !other.starts_with('-') => {
                run_id = Some(other.to_string())
            }
            other => return Err(format!("unknown inspect option: {other}")),
        }
    }
    let run_id = run_id.ok_or("inspect requires a run id")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let report = forge_observability::build_run_report(&forge.storage, &run_id)?;
    println!("Run                 {}", report.run_id);
    println!("Wall Time           {} ms", report.wall_time_ms);
    println!("Span Wall           {:?}", report.by_kind_wall_ms);
    println!(
        "Cumulative Spans    {} ms ({} spans)",
        report.cumulative_span_ms, report.span_count
    );
    println!(
        "Tool Calls          {} ({} failed)",
        report.tool_calls, report.failed_tool_calls
    );
    println!(
        "Files Read          {} ({} unique, {} duplicate)",
        report.files_read, report.unique_files_read, report.duplicate_file_reads
    );
    println!("Files Changed       {}", report.files_changed);
    println!(
        "Commands            {} ({} duplicate)",
        report.commands_executed, report.duplicate_commands
    );
    println!("Edit Conflicts      {}", report.edit_conflicts);
    println!("Verification        {:?}", report.verification_outcomes);
    println!(
        "Model Requests      {} ({} ms inference, {} input / {} output tokens, cache read {} / write {})",
        report.model_requests,
        report.model_inference_wall_ms,
        report.total_input_tokens,
        report.total_output_tokens,
        report.cache_read_tokens,
        report.cache_write_tokens
    );
    println!("Resource Wait       {} ms", report.resource_wait_ms);
    println!(
        "Output Breakdown    tool_calls={} code={} explanation={} other={}",
        report.output_breakdown.tool_call_tokens,
        report.output_breakdown.code_tokens,
        report.output_breakdown.explanation_tokens,
        report.output_breakdown.other_tokens
    );
    if let Ok(waste) = forge_observability::analyze_waste(&forge.storage, &run_id) {
        println!(
            "Estimated Waste     {} ms across {} finding(s)",
            waste.estimated_waste_ms,
            waste.findings.len()
        );
        for finding in waste.findings.iter().take(5) {
            println!(
                "  [{}] {} ({} ms)",
                finding.kind, finding.message, finding.estimated_ms
            );
        }
    }
    Ok(0)
}

pub(crate) fn cmd_run_analytics(args: Vec<String>) -> Result<i32, String> {
    let sub = args
        .first()
        .cloned()
        .ok_or("missing analytics subcommand")?;
    let mut data_dir = default_data_dir();
    let mut json_out = false;
    let mut positional = Vec::new();
    let mut iter = args[1..].iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            "--json" => json_out = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown run {sub} option: {other}"))
            }
            other => positional.push(other.to_string()),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    match sub.as_str() {
        "profile" => {
            let run_id = positional.first().ok_or("run profile requires a run id")?;
            let profile = forge_observability::build_run_profile(&forge.storage, run_id)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?
                );
            } else {
                let r = &profile.report;
                println!("Run                 {}", r.run_id);
                println!("Wall Time           {} ms", r.wall_time_ms);
                println!(
                    "Critical Path       depth={} dag_depth={} est {} ms: {}",
                    profile.critical_path.depth,
                    profile.critical_path.dag_depth,
                    profile.critical_path.estimated_total_ms,
                    profile.critical_path.critical_path.join(" -> ")
                );
                println!(
                    "Model Requests      {} ({} ms, {} in / {} out, cache {} r / {} w)",
                    r.model_requests,
                    r.model_inference_wall_ms,
                    r.total_input_tokens,
                    r.total_output_tokens,
                    r.cache_read_tokens,
                    r.cache_write_tokens
                );
                println!(
                    "Tool Calls          {} ({} failed), resource wait {} ms",
                    r.tool_calls, r.failed_tool_calls, r.resource_wait_ms
                );
                println!(
                    "Files               {} read ({} unique, {} dup), {} changed",
                    r.files_read, r.unique_files_read, r.duplicate_file_reads, r.files_changed
                );
                println!(
                    "Estimated Waste     {} ms across {} finding(s)",
                    profile.waste.estimated_waste_ms,
                    profile.waste.findings.len()
                );
                if !profile.tasks.is_empty() {
                    println!("Tasks:");
                    for t in &profile.tasks {
                        println!("  {}\t{}\tstatus={}\twall={}ms model={}ms requests={} edits={} dup_reads={}", t.task_id, "", t.status.clone().unwrap_or_default(), t.wall_ms, t.model_ms, t.requests, t.edits, t.duplicate_reads);
                    }
                }
                if !profile.tools.is_empty() {
                    println!("Tools:");
                    for tool in &profile.tools {
                        println!(
                            "  {}\tcalls={}\tfail={}\ttotal={}ms\tavg={}ms\tdedup={}",
                            tool.name,
                            tool.calls,
                            tool.failures,
                            tool.total_ms,
                            tool.avg_ms,
                            tool.deduplicated
                        );
                    }
                }
                for finding in &profile.waste.findings {
                    println!(
                        "  waste[{}] {} — {} ({} ms)",
                        finding.severity, finding.kind, finding.message, finding.estimated_ms
                    );
                }
            }
        }
        "critical-path" => {
            let run_id = positional
                .first()
                .ok_or("run critical-path requires a run id")?;
            let report = forge_observability::critical_path_report(&forge.storage, run_id)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "critical path depth={} dag_depth={} estimated={}ms",
                    report.depth, report.dag_depth, report.estimated_total_ms
                );
                println!(
                    "{}",
                    if report.critical_path.is_empty() {
                        "(no tasks)".to_string()
                    } else {
                        report.critical_path.join(" -> ")
                    }
                );
            }
        }
        "waste" => {
            let run_id = positional.first().ok_or("run waste requires a run id")?;
            let report = forge_observability::analyze_waste(&forge.storage, run_id)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "estimated waste: {} ms ({} findings)",
                    report.estimated_waste_ms,
                    report.findings.len()
                );
                for finding in &report.findings {
                    println!(
                        "  [{}] {}{}: {} (count={}, est={}ms)",
                        finding.severity,
                        finding.kind,
                        finding
                            .task_id
                            .as_ref()
                            .map(|t| format!(" task={t}"))
                            .unwrap_or_default(),
                        finding.message,
                        finding.count,
                        finding.estimated_ms
                    );
                }
            }
        }
        "tools" => {
            let run_id = positional.first().ok_or("run tools requires a run id")?;
            let rows = forge_observability::tool_usage(&forge.storage, run_id)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?
                );
            } else {
                println!("tool\tcalls\tfail\ttotal_ms\tavg_ms\tmax_ms\tresult_chars\tdedup");
                for row in &rows {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        row.name,
                        row.calls,
                        row.failures,
                        row.total_ms,
                        row.avg_ms,
                        row.max_ms,
                        row.total_result_chars,
                        row.deduplicated
                    );
                }
            }
        }
        "timeline" => {
            let run_id = positional.first().ok_or("run timeline requires a run id")?;
            let entries = forge_observability::build_timeline(&forge.storage, run_id)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?
                );
            } else {
                for entry in &entries {
                    println!(
                        "{}\t{}\t{}\t{}\t{}ms",
                        entry.started_at_ms,
                        entry.kind,
                        entry.label,
                        entry.task_id.clone().unwrap_or_default(),
                        entry.duration_ms
                    );
                }
            }
        }
        "compare" => {
            if positional.len() < 2 {
                return Err("run compare requires two run ids: <baseline> <candidate>".into());
            }
            let comparison =
                forge_observability::compare_runs(&forge.storage, &positional[0], &positional[1])?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&comparison).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "baseline={} candidate={}",
                    comparison.run_a, comparison.run_b
                );
                println!(
                    "wall_time_delta_ms      {:+}",
                    comparison.wall_time_delta_ms
                );
                println!(
                    "model_requests_delta    {:+}",
                    comparison.model_requests_delta
                );
                println!(
                    "input_tokens_delta      {:+}",
                    comparison.input_tokens_delta
                );
                println!(
                    "output_tokens_delta     {:+}",
                    comparison.output_tokens_delta
                );
                println!("tool_calls_delta        {:+}", comparison.tool_calls_delta);
                println!(
                    "duplicate_reads_delta   {:+}",
                    comparison.duplicate_reads_delta
                );
                println!(
                    "estimated_waste_delta   {:+} ms",
                    comparison.estimated_waste_delta_ms
                );
            }
        }
        other => return Err(format!("unknown run analytics subcommand: {other}")),
    }
    Ok(0)
}

pub(crate) async fn cmd_doctor(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut runtime_dir = default_runtime_dir();
    let mut workspace: Option<PathBuf> = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            "--runtime-dir" => {
                runtime_dir = PathBuf::from(iter.next().ok_or("missing value for --runtime-dir")?)
            }
            "--workspace" | "--cwd" => {
                workspace = Some(PathBuf::from(
                    iter.next().ok_or("missing value for --workspace")?,
                ))
            }
            other => return Err(format!("unknown doctor option: {other}")),
        }
    }
    let mut ok = true;
    match Forge::open(&data_dir) {
        Ok(forge) => match forge.storage.applied_migrations() {
            Ok(versions) => println!("ok   database: {} migrations applied", versions.len()),
            Err(err) => {
                ok = false;
                println!("fail database migrations: {err}");
            }
        },
        Err(err) => {
            ok = false;
            println!("fail database: {err}");
        }
    }
    match tokio::process::Command::new("node")
        .arg("--version")
        .output()
        .await
    {
        Ok(out) if out.status.success() => {
            println!("ok   node: {}", String::from_utf8_lossy(&out.stdout).trim())
        }
        _ => {
            ok = false;
            println!("fail node not available");
        }
    }
    let entry = runtime_dir.join("dist/main.js");
    if entry.exists() {
        println!("ok   pi runtime: {}", entry.display());
    } else {
        ok = false;
        println!(
            "fail pi runtime entry missing: {} (run pnpm build:runtime)",
            entry.display()
        );
    }
    match forge_environment::sandbox_preflight() {
        Ok(desc) => println!("ok   sandbox: {desc}"),
        Err(err) if cfg!(target_os = "macos") => {
            ok = false;
            println!("fail sandbox: {err}");
        }
        Err(err) => {
            println!("warn sandbox: {err} (macOS Seatbelt is the supported sandbox target)")
        }
    }
    if let Some(root) = workspace {
        let report = forge_environment::preflight(&root);
        if report.ok {
            println!(
                "ok   project preflight: {} command(s), {} reference(s), {} resource cap(s)",
                report.commands,
                report.references.len(),
                report.resources.len()
            );
            for warning in &report.warnings {
                println!("warn project preflight: {warning}");
            }
        } else {
            ok = false;
            for error in &report.errors {
                println!("fail project preflight: {error}");
            }
        }
    }
    Ok(if ok { 0 } else { 1 })
}

pub(crate) fn cmd_mission(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "list".into());
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut run_id = None;
    let mut completed = String::new();
    let mut remaining = String::new();
    let mut revision = String::new();
    let mut positional: Vec<String> = Vec::new();
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| {
            iter.next()
                .cloned()
                .ok_or(format!("missing value for {name}"))
        };
        match arg.as_str() {
            "--workspace" | "--cwd" => workspace = PathBuf::from(next("--workspace")?),
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--run" => run_id = Some(next("--run")?),
            "--completed" => completed = next("--completed")?,
            "--remaining" => remaining = next("--remaining")?,
            "--revision" => revision = next("--revision")?,
            other if other.starts_with('-') => {
                return Err(format!("unknown mission option: {other}"))
            }
            other => positional.push(other.to_string()),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;
    let service = forge_application::MissionService::new(forge.storage.clone());
    match sub.as_str() {
        "create" => {
            let objective = positional.join(" ");
            let mission = service
                .create(project.id.as_str(), &objective)
                .map_err(|e| e.to_string())?;
            println!("{}\t{}", mission.id, mission.objective);
        }
        "list" => {
            for m in service
                .list(Some(project.id.as_str()), 20)
                .map_err(|e| e.to_string())?
            {
                println!("{}\t{}\t{}", m.id, m.status, m.objective);
            }
        }
        "handoff" => {
            let id = positional
                .first()
                .ok_or("mission handoff requires mission id")?;
            let h = service
                .add_handoff(id, run_id.as_deref(), &completed, &remaining, &revision)
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&h).map_err(|e| e.to_string())?
            );
        }
        "resume" => {
            let id = positional
                .first()
                .ok_or("mission resume requires mission id")?;
            println!("{}", service.resume_context(id).map_err(|e| e.to_string())?);
        }
        other => return Err(format!("unknown mission subcommand: {other}")),
    }
    Ok(0)
}

pub(crate) fn cmd_storage(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "inspect".into());
    let mut data_dir = default_data_dir();
    let mut dry_run = false;
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            "--dry-run" => dry_run = true,
            other => return Err(format!("unknown storage option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    match sub.as_str() {
        "inspect" => {
            let inv = forge_application::inspect_storage(&forge.storage, &data_dir)
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&inv).map_err(|e| e.to_string())?
            );
        }
        "gc" => {
            let report = forge_application::gc_storage(&forge.storage, &data_dir, dry_run)
                .map_err(|e| e.to_string())?;
            println!(
                "{} orphan session dir(s) {}, {} expired evaluation run(s) {}",
                report.orphans.len(),
                if dry_run {
                    "would be removed"
                } else {
                    "removed"
                },
                report.expired_evaluation_runs,
                if dry_run {
                    "would be removed"
                } else {
                    "removed"
                }
            );
            for item in report.orphans {
                println!("  {item}");
            }
        }
        other => return Err(format!("unknown storage subcommand: {other}")),
    }
    Ok(0)
}

pub(crate) fn cmd_project(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().cloned().unwrap_or_else(|| "inspect".into());
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut positional: Vec<String> = Vec::new();
    let mut iter = args[1.min(args.len())..].iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--cwd" => {
                workspace = PathBuf::from(iter.next().ok_or("missing value for --workspace")?)
            }
            "--data-dir" => {
                data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?)
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown project option: {other}"))
            }
            other => positional.push(other.to_string()),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let project = forge
        .projects
        .open_project(&root)
        .map_err(|e| e.to_string())?;
    match sub.as_str() {
        "index" => {
            let report = forge_project::index_project(&root, project.id.as_str(), &forge.storage)
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
        }
        "inspect" => {
            let files = forge
                .storage
                .list_indexed_files(project.id.as_str())
                .map_err(|e| e.to_string())?;
            let components = forge
                .storage
                .list_components(project.id.as_str())
                .map_err(|e| e.to_string())?;
            let generation = forge
                .storage
                .index_generation(project.id.as_str())
                .map_err(|e| e.to_string())?;
            println!("indexed files: {}", files.len());
            println!("generation: {generation}");
            for c in components {
                println!(
                    "component {} root={} language={:?} manifest={:?}",
                    c.name, c.root, c.language, c.manifest
                );
            }
        }
        "symbols" => {
            let query = positional.join(" ");
            if query.is_empty() {
                return Err("project symbols requires a query".into());
            }
            let symbols = forge
                .storage
                .search_symbols(project.id.as_str(), &query, 50)
                .map_err(|e| e.to_string())?;
            for sym in symbols {
                println!("{}\t{}:{}\t{}", sym.kind, sym.path, sym.line, sym.name);
            }
        }
        other => return Err(format!("unknown project subcommand: {other}")),
    }
    Ok(0)
}

pub(crate) fn cmd_providers(args: Vec<String>) -> Result<i32, String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    if sub != "list" {
        return Err(format!("unknown providers subcommand: {sub}"));
    }
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--cwd" => {
                workspace = PathBuf::from(iter.next().ok_or("missing value for --workspace")?)
            }
            other => return Err(format!("unknown providers option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    let registry = forge_provider_sdk::ProviderRegistry::load_for_project(&root);
    for (kind, id) in registry.list() {
        let disabled = if registry.disabled.iter().any(|d| d == id) {
            " (disabled)"
        } else {
            ""
        };
        println!("{kind}\t{id}{disabled}");
    }
    let discovery = registry.discover(&root);
    for target in discovery.iter().flat_map(|d| d.test_targets.iter()) {
        println!(
            "target\t{}\t{}\t{}\t{}",
            target.id,
            target.program,
            target.args.join(" "),
            target.cwd
        );
    }
    Ok(0)
}

pub(crate) async fn cmd_serve(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut listen = "127.0.0.1:7878".to_string();
    let mut token = std::env::var("FORGE_HOST_TOKEN").ok();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut next = |name: &str| iter.next().ok_or(format!("missing value for {name}"));
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(next("--data-dir")?),
            "--listen" => listen = next("--listen")?,
            "--token" => token = Some(next("--token")?),
            other => return Err(format!("unknown serve option: {other}")),
        }
    }
    let token = token.ok_or("forge serve requires --token or FORGE_HOST_TOKEN")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .map_err(|e| format!("bind {listen}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    eprintln!("[forge-host] listening on http://{addr} (bearer token required)");
    let server = forge_host::HostServer::new(&forge, token);
    server.serve(listener).await;
    Ok(0)
}
