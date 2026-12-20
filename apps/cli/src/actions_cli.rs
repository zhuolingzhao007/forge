use forge_application::{default_data_dir, Forge};
use forge_domain::VerificationLevel;
use forge_verification::{execute_action_graph, plan_action_graph, plan_test_impact, VerificationEngine};
use std::path::PathBuf;

const ACTIONS_USAGE: &str = "usage:
  forge actions plan --workspace DIR [--level L1|L2|L3|L4|L5] [--changed a,b] [--snapshot ID] [--json]
  forge actions run --workspace DIR [--level L1|L2|L3|L4|L5] [--changed a,b] [--snapshot ID] [--data-dir DIR] [--json]
  forge actions impact --workspace DIR --changed a,b [--json]";

fn split_changed(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub async fn cmd_actions(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{ACTIONS_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{ACTIONS_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    let mut workspace: Option<PathBuf> = None;
    let mut level = VerificationLevel::L2;
    let mut changed: Vec<String> = Vec::new();
    let mut snapshot: Option<String> = None;
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut iter = rest.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" => workspace = Some(PathBuf::from(iter.next().ok_or("missing value for --workspace")?)),
            "--level" => {
                let raw = iter.next().ok_or("missing value for --level")?;
                level = VerificationLevel::parse(&raw).ok_or_else(|| format!("invalid level: {raw}"))?;
            }
            "--changed" => changed.extend(split_changed(&iter.next().ok_or("missing value for --changed")?)),
            "--snapshot" => snapshot = Some(iter.next().ok_or("missing value for --snapshot")?),
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other => return Err(format!("unknown actions option: {other}")),
        }
    }
    let workspace = workspace.ok_or("actions requires --workspace DIR")?;
    match sub {
        "plan" => {
            let engine = VerificationEngine::new(None);
            let plan = plan_action_graph(&engine, &workspace, level, &changed, snapshot.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&plan).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "action_graph {} snapshot={} level={} env={} nodes={} expand_all={}",
                    plan.id,
                    plan.snapshot.as_deref().unwrap_or("-"),
                    plan.level.as_str(),
                    plan.environment_fingerprint,
                    plan.nodes.len(),
                    plan.test_impact.expand_all
                );
                for node in &plan.nodes {
                    println!(
                        "  {}\t{}\tdeps=[{}]\tkey={}",
                        node.kind.as_str(),
                        node.id,
                        node.depends_on.join(","),
                        node.fingerprint.value
                    );
                }
                if let Some(reason) = &plan.test_impact.unknown_reason {
                    println!("  note: {reason}");
                }
            }
        }
        "run" => {
            let engine = VerificationEngine::new(None);
            let plan = plan_action_graph(&engine, &workspace, level, &changed, snapshot.as_deref())
                .map_err(|e| e.to_string())?;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let run = execute_action_graph(Some(forge.storage.clone()), &workspace, &plan, Some(data_dir.clone()))
                .await
                .map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&run).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "action_run {} graph={} outcome={} cached={}/{}",
                    run.graph_id,
                    plan.id,
                    run.outcome,
                    run.cached_count,
                    run.results.len()
                );
                for result in &run.results {
                    println!(
                        "  {}\t{}\t{}\t{}ms\t{}",
                        result.kind.as_str(),
                        result.node_id,
                        result.status,
                        result.duration_ms,
                        result.error.as_deref().unwrap_or("")
                    );
                }
            }
            return Ok(if run.outcome == "passed" { 0 } else { 1 });
        }
        "impact" => {
            if changed.is_empty() {
                return Err("actions impact requires --changed a,b".into());
            }
            let impact = plan_test_impact(&workspace, &changed).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&impact).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "test_impact changed={} selected={}/{} expand_all={}",
                    impact.changed_paths.len(),
                    impact.selected.len(),
                    impact.all_targets_count,
                    impact.expand_all
                );
                for selected in &impact.selected {
                    println!(
                        "  {}\t{}\t{}",
                        selected.target.id,
                        serde_json::to_value(selected.source).unwrap().as_str().unwrap_or("?"),
                        selected.reason
                    );
                }
                if let Some(reason) = &impact.unknown_reason {
                    println!("  note: {reason}");
                }
            }
        }
        other => return Err(format!("unknown actions subcommand: {other}\n{ACTIONS_USAGE}")),
    }
    Ok(0)
}
