use forge_application::{
    default_data_dir, BuildSpec, CandidateForgeSubject, CommandSubject, Forge, InstalledForgeSubject,
    LabHarness, MockSubject, ReplaySubject, SubjectKind, SubjectRuntime,
};
use forge_domain::GLOBAL_SCOPE_ID;
use forge_evaluation::{load_independent_fixture, prepare_fixture_workspace};
use std::collections::BTreeMap;
use std::path::PathBuf;

const LAB_USAGE: &str = "usage:
  forge lab candidate create --snapshot SNAP [--project-id ID] [--slot DIR] [--data-dir DIR] [--json]
  forge lab candidate write <candidate-id> <path> (--content TEXT | --content-file FILE) [--data-dir DIR] [--json]
  forge lab candidate materialize <candidate-id> [--data-dir DIR] [--json]
  forge lab candidate build <candidate-id> [--program PROG] [--arg ARG]... [--env K=V]... [--timeout SECS] [--binary-rel PATH] [--artifact PATH]... [--no-sandbox] [--allow-network] [--data-dir DIR] [--json]
  forge lab candidate show <candidate-id> [--data-dir DIR] [--json]
  forge lab candidates [--limit N] [--data-dir DIR] [--json]
  forge lab bundle create <candidate-id> --target ID --label LABEL --version VERSION [--data-dir DIR] [--json]
  forge lab bundles [--target ID] [--limit N] [--data-dir DIR] [--json]
  forge lab promote <bundle-id> --approved-by NAME [--scope-kind global] [--scope-id *] [--data-dir DIR] [--json]
  forge lab rollback --target ID --approved-by NAME [--scope-kind global] [--scope-id *] [--data-dir DIR] [--json]
  forge lab active --target ID [--scope-kind global] [--scope-id *] [--data-dir DIR] [--json]
  forge lab harness --fixture DIR --workspace DIR --subject-kind command|candidate|installed|mock|replay [--program PROG] [--arg ARG]... [--env K=V]... [--id ID] [--prompt TEXT] [--replay-file FILE] [--mock-failure] [--prepare] [--no-sandbox] [--json]";

fn print_json<T: serde::Serialize>(value: &T) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(value).map_err(|e| e.to_string())?);
    Ok(())
}

pub async fn cmd_lab(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{LAB_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{LAB_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    match sub {
        "candidate" => lab_candidate(rest).await,
        "candidates" => lab_candidates(rest),
        "bundle" => lab_bundle(rest),
        "bundles" => lab_bundles(rest),
        "promote" => lab_promote(rest),
        "rollback" => lab_rollback(rest),
        "active" => lab_active(rest),
        "harness" => lab_harness(rest).await,
        other => Err(format!("unknown lab subcommand: {other}\n{LAB_USAGE}")),
    }
}

async fn lab_candidate(args: Vec<String>) -> Result<i32, String> {
    let Some(action) = args.first().map(|s| s.as_str()) else {
        return Err("lab candidate requires create|write|materialize|build|show".into());
    };
    let rest = args[1..].to_vec();
    match action {
        "create" => {
            let mut data_dir = default_data_dir();
            let mut as_json = false;
            let mut snapshot: Option<String> = None;
            let mut project_id: Option<String> = None;
            let mut slot: Option<PathBuf> = None;
            let mut iter = rest.into_iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
                    "--json" => as_json = true,
                    "--snapshot" => snapshot = Some(iter.next().ok_or("missing value for --snapshot")?),
                    "--project-id" => project_id = Some(iter.next().ok_or("missing value for --project-id")?),
                    "--slot" => slot = Some(PathBuf::from(iter.next().ok_or("missing value for --slot")?)),
                    other => return Err(format!("unknown lab candidate create option: {other}")),
                }
            }
            let snapshot = snapshot.ok_or("lab candidate create requires --snapshot SNAP")?;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let candidate = forge
                .lab()
                .create_candidate(project_id.as_deref(), &snapshot, slot.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                print_json(&candidate)?;
            } else {
                println!(
                    "candidate {} status={} layer={} slot={}",
                    candidate.id,
                    candidate.status,
                    candidate.layer_id.as_deref().unwrap_or("-"),
                    candidate.slot_path
                );
            }
            Ok(0)
        }
        "write" => {
            let mut data_dir = default_data_dir();
            let mut as_json = false;
            let mut content: Option<String> = None;
            let mut content_file: Option<PathBuf> = None;
            let mut positional = Vec::new();
            let mut iter = rest.into_iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
                    "--json" => as_json = true,
                    "--content" => content = Some(iter.next().ok_or("missing value for --content")?),
                    "--content-file" => content_file = Some(PathBuf::from(iter.next().ok_or("missing value for --content-file")?)),
                    other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
                    other => positional.push(other.to_string()),
                }
            }
            if positional.len() < 2 {
                return Err("lab candidate write requires <candidate-id> <path>".into());
            }
            let bytes = match (content, content_file) {
                (Some(text), None) => text.into_bytes(),
                (None, Some(path)) => std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?,
                (Some(_), Some(_)) => return Err("use either --content or --content-file, not both".into()),
                (None, None) => return Err("lab candidate write requires --content or --content-file".into()),
            };
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let written = forge
                .lab()
                .write_candidate_file(&positional[0], &positional[1], &bytes)
                .map_err(|e| e.to_string())?;
            if as_json {
                print_json(&written)?;
            } else {
                println!("wrote {} content={} revision={}", written.path, written.content, written.revision);
            }
            Ok(0)
        }
        "materialize" => {
            let mut data_dir = default_data_dir();
            let mut as_json = false;
            let mut positional = Vec::new();
            let mut iter = rest.into_iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
                    "--json" => as_json = true,
                    other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
                    other => positional.push(other.to_string()),
                }
            }
            let id = positional.first().ok_or("lab candidate materialize requires <candidate-id>")?;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let materialized = forge.lab().materialize_candidate(id).map_err(|e| e.to_string())?;
            if as_json {
                print_json(&materialized)?;
            } else {
                println!(
                    "materialized snapshot={} files={} written={} root={}",
                    materialized.snapshot_id,
                    materialized.file_count,
                    materialized.files_written,
                    materialized.root.display()
                );
            }
            Ok(0)
        }
        "build" => {
            let mut data_dir = default_data_dir();
            let mut as_json = false;
            let mut program: Option<String> = None;
            let mut build_args: Vec<String> = Vec::new();
            let mut env = BTreeMap::new();
            let mut timeout_secs: Option<u64> = None;
            let mut binary_rel: Option<String> = None;
            let mut artifacts: Vec<String> = Vec::new();
            let mut sandbox = forge_environment::sandbox_available();
            let mut allow_network = false;
            let mut positional = Vec::new();
            let mut iter = rest.into_iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
                    "--json" => as_json = true,
                    "--program" => program = Some(iter.next().ok_or("missing value for --program")?),
                    "--arg" => build_args.push(iter.next().ok_or("missing value for --arg")?),
                    "--env" => {
                        let pair = iter.next().ok_or("missing value for --env")?;
                        let (k, v) = pair.split_once('=').ok_or("--env must be KEY=VALUE")?;
                        env.insert(k.to_string(), v.to_string());
                    }
                    "--timeout" => timeout_secs = Some(iter.next().ok_or("missing value for --timeout")?.parse().map_err(|_| "invalid --timeout".to_string())?),
                    "--binary-rel" => binary_rel = Some(iter.next().ok_or("missing value for --binary-rel")?),
                    "--artifact" => artifacts.push(iter.next().ok_or("missing value for --artifact")?),
                    "--sandbox" => sandbox = true,
                    "--no-sandbox" => sandbox = false,
                    "--allow-network" => allow_network = true,
                    other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
                    other => positional.push(other.to_string()),
                }
            }
            let id = positional.first().ok_or("lab candidate build requires <candidate-id>")?;
            let mut spec = BuildSpec::default();
            if let Some(program) = program {
                spec.program = program;
            }
            if !build_args.is_empty() {
                spec.args = build_args;
            }
            if !env.is_empty() {
                spec.env = env;
            }
            if let Some(secs) = timeout_secs {
                spec.timeout_secs = secs;
            }
            if let Some(rel) = binary_rel {
                spec.binary_rel = Some(rel);
            }
            spec.artifact_paths = artifacts;
            spec.sandbox = sandbox;
            spec.allow_network = allow_network;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let candidate = forge.lab().build_candidate(id, spec).await.map_err(|e| e.to_string())?;
            if as_json {
                print_json(&candidate)?;
            } else {
                println!(
                    "candidate {} status={} exit_code={} duration_ms={}",
                    candidate.id,
                    candidate.status,
                    candidate.manifest["build"]["exit_code"],
                    candidate.manifest["build"]["duration_ms"]
                );
                if let Some(err) = candidate.manifest["build"]["error"].as_str() {
                    println!("error: {err}");
                }
            }
            Ok(if candidate.status == "built" { 0 } else { 1 })
        }
        "show" => {
            let mut data_dir = default_data_dir();
            let mut as_json = false;
            let mut positional = Vec::new();
            let mut iter = rest.into_iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
                    "--json" => as_json = true,
                    other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
                    other => positional.push(other.to_string()),
                }
            }
            let id = positional.first().ok_or("lab candidate show requires <candidate-id>")?;
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let candidate = forge.lab().get_candidate(id).map_err(|e| e.to_string())?;
            if as_json {
                print_json(&candidate)?;
            } else {
                println!("candidate {} status={} base={} layer={} slot={}", candidate.id, candidate.status, candidate.base_snapshot_id, candidate.layer_id.as_deref().unwrap_or("-"), candidate.slot_path);
                println!("{}", serde_json::to_string_pretty(&candidate.manifest).unwrap_or_default());
            }
            Ok(0)
        }
        other => Err(format!("unknown lab candidate action: {other}\n{LAB_USAGE}")),
    }
}

fn lab_candidates(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut limit = 50usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown lab candidates option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.lab().list_candidates(limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no lab candidates");
    } else {
        for c in &list {
            println!("{}\t{}\tbase={}\tslot={}", c.id, c.status, c.base_snapshot_id, c.slot_path);
        }
    }
    Ok(0)
}

fn lab_bundle(args: Vec<String>) -> Result<i32, String> {
    let Some(action) = args.first().map(|s| s.as_str()) else {
        return Err("lab bundle requires create".into());
    };
    if action != "create" {
        return Err(format!("unknown lab bundle action: {action}"));
    }
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target: Option<String> = None;
    let mut label: Option<String> = None;
    let mut version: Option<String> = None;
    let mut positional = Vec::new();
    let mut iter = args[1..].to_vec().into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target" => target = Some(iter.next().ok_or("missing value for --target")?),
            "--label" => label = Some(iter.next().ok_or("missing value for --label")?),
            "--version" => version = Some(iter.next().ok_or("missing value for --version")?),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let candidate_id = positional.first().ok_or("lab bundle create requires <candidate-id>")?;
    let target = target.ok_or("lab bundle create requires --target ID")?;
    let label = label.ok_or("lab bundle create requires --label LABEL")?;
    let version = version.ok_or("lab bundle create requires --version VERSION")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let bundle = forge
        .lab()
        .create_runtime_bundle(candidate_id, &target, &label, &version)
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&bundle)?;
    } else {
        println!(
            "bundle {}\ttarget={}#{}\tstatus={}\thash={}",
            bundle.id, bundle.target_id, bundle.revision, bundle.status, bundle.manifest_hash
        );
    }
    Ok(0)
}

fn lab_bundles(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target: Option<String> = None;
    let mut limit = 50usize;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target" => target = Some(iter.next().ok_or("missing value for --target")?),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            other => return Err(format!("unknown lab bundles option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.lab().list_bundles(target.as_deref(), limit).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&list)?;
    } else if list.is_empty() {
        println!("no runtime bundles");
    } else {
        for b in &list {
            println!("{}\t{}#{}\tstatus={}\tversion={}\tlabel={}", b.id, b.target_id, b.revision, b.status, b.version, b.label);
        }
    }
    Ok(0)
}

fn lab_promote(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut approved_by: Option<String> = None;
    let mut scope_kind = "global".to_string();
    let mut scope_id = GLOBAL_SCOPE_ID.to_string();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--approved-by" => approved_by = Some(iter.next().ok_or("missing value for --approved-by")?),
            "--scope-kind" => scope_kind = iter.next().ok_or("missing value for --scope-kind")?,
            "--scope-id" => scope_id = iter.next().ok_or("missing value for --scope-id")?,
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let bundle_id = positional.first().ok_or("lab promote requires <bundle-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let (promotion, pointer) = forge
        .lab()
        .promote_bundle(bundle_id, approved_by.as_deref(), &scope_kind, &scope_id)
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&serde_json::json!({"promotion": promotion, "active": pointer}))?;
    } else {
        println!(
            "promoted {}#{} approved_by={} generation={}",
            promotion.target_id,
            promotion.new_revision.map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
            promotion.approved_by.as_deref().unwrap_or("-"),
            pointer.generation
        );
    }
    Ok(0)
}

fn lab_rollback(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target: Option<String> = None;
    let mut approved_by: Option<String> = None;
    let mut scope_kind = "global".to_string();
    let mut scope_id = GLOBAL_SCOPE_ID.to_string();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target" => target = Some(iter.next().ok_or("missing value for --target")?),
            "--approved-by" => approved_by = Some(iter.next().ok_or("missing value for --approved-by")?),
            "--scope-kind" => scope_kind = iter.next().ok_or("missing value for --scope-kind")?,
            "--scope-id" => scope_id = iter.next().ok_or("missing value for --scope-id")?,
            other => return Err(format!("unknown lab rollback option: {other}")),
        }
    }
    let target = target.ok_or("lab rollback requires --target ID")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let (promotion, pointer) = forge
        .lab()
        .rollback_bundle(&target, &scope_kind, &scope_id, approved_by.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&serde_json::json!({"promotion": promotion, "active": pointer}))?;
    } else {
        println!("rolled back {} to revision {} generation={}", target, pointer.active_revision, pointer.generation);
    }
    Ok(0)
}

fn lab_active(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut target: Option<String> = None;
    let mut scope_kind = "global".to_string();
    let mut scope_id = GLOBAL_SCOPE_ID.to_string();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            "--target" => target = Some(iter.next().ok_or("missing value for --target")?),
            "--scope-kind" => scope_kind = iter.next().ok_or("missing value for --scope-kind")?,
            "--scope-id" => scope_id = iter.next().ok_or("missing value for --scope-id")?,
            other => return Err(format!("unknown lab active option: {other}")),
        }
    }
    let target = target.ok_or("lab active requires --target ID")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let active = forge.lab().active_bundle(&target, &scope_kind, &scope_id).map_err(|e| e.to_string())?;
    if as_json {
        print_json(&active)?;
    } else if let Some(b) = active {
        println!("active {}#{} bundle={} version={} hash={}", b.target_id, b.revision, b.id, b.version, b.manifest_hash);
    } else {
        println!("no active runtime bundle for {target}");
    }
    Ok(0)
}

async fn lab_harness(args: Vec<String>) -> Result<i32, String> {
    let mut fixture_dir: Option<PathBuf> = None;
    let mut workspace: Option<PathBuf> = None;
    let mut subject_kind: Option<String> = None;
    let mut program: Option<String> = None;
    let mut subject_args: Vec<String> = Vec::new();
    let mut env = BTreeMap::new();
    let mut id: Option<String> = None;
    let mut prompt = String::new();
    let mut replay_file: Option<PathBuf> = None;
    let mut mock_failure = false;
    let mut prepare = false;
    let mut sandbox = forge_environment::sandbox_available();
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--fixture" => fixture_dir = Some(PathBuf::from(iter.next().ok_or("missing value for --fixture")?)),
            "--workspace" => workspace = Some(PathBuf::from(iter.next().ok_or("missing value for --workspace")?)),
            "--subject-kind" => subject_kind = Some(iter.next().ok_or("missing value for --subject-kind")?),
            "--program" => program = Some(iter.next().ok_or("missing value for --program")?),
            "--arg" => subject_args.push(iter.next().ok_or("missing value for --arg")?),
            "--env" => {
                let pair = iter.next().ok_or("missing value for --env")?;
                let (k, v) = pair.split_once('=').ok_or("--env must be KEY=VALUE")?;
                env.insert(k.to_string(), v.to_string());
            }
            "--id" => id = Some(iter.next().ok_or("missing value for --id")?),
            "--prompt" => prompt = iter.next().ok_or("missing value for --prompt")?,
            "--replay-file" => replay_file = Some(PathBuf::from(iter.next().ok_or("missing value for --replay-file")?)),
            "--mock-failure" => mock_failure = true,
            "--prepare" => prepare = true,
            "--sandbox" => sandbox = true,
            "--no-sandbox" => sandbox = false,
            "--json" => as_json = true,
            other => return Err(format!("unknown lab harness option: {other}")),
        }
    }
    let fixture_dir = fixture_dir.ok_or("lab harness requires --fixture DIR")?;
    let workspace = workspace.ok_or("lab harness requires --workspace DIR")?;
    let fixture = load_independent_fixture(&fixture_dir)?;
    if prepare {
        prepare_fixture_workspace(&fixture, &workspace)?;
    }
    let kind = subject_kind.ok_or("lab harness requires --subject-kind command|candidate|installed|mock|replay")?;
    let subject_id = id.unwrap_or_else(|| format!("{kind}-subject"));
    let subject: Box<dyn SubjectRuntime> = match kind.as_str() {
        "mock" => Box::new(MockSubject::new(subject_id, !mock_failure)),
        "replay" => {
            let file = replay_file.ok_or("replay subject requires --replay-file FILE")?;
            Box::new(ReplaySubject::from_file(subject_id, &file).map_err(|e| e.to_string())?)
        }
        "command" | "installed" | "candidate" => {
            let program = program.ok_or("command subject requires --program PROG")?;
            let mut inner = CommandSubject::new(
                subject_id,
                match kind.as_str() {
                    "installed" => SubjectKind::Installed,
                    "candidate" => SubjectKind::Candidate,
                    _ => SubjectKind::Mock,
                },
                program,
                subject_args,
            );
            for (k, v) in env {
                inner = inner.with_env(k, v);
            }
            inner = inner.with_sandbox(sandbox);
            match kind.as_str() {
                "installed" => Box::new(InstalledForgeSubject(inner)),
                "candidate" => Box::new(CandidateForgeSubject(inner)),
                _ => Box::new(inner),
            }
        }
        other => return Err(format!("unknown subject kind: {other}")),
    };
    let harness = LabHarness;
    let evaluation = harness
        .evaluate(subject.as_ref(), &fixture, &workspace, &prompt)
        .await
        .map_err(|e| e.to_string())?;
    if as_json {
        print_json(&evaluation)?;
    } else {
        println!(
            "subject={} kind={} fixture={} execution_success={} checks_passed={} task_success={} wall_ms={} evaluator_ms={}",
            evaluation.subject_id,
            serde_json::to_value(evaluation.subject_kind).unwrap().as_str().unwrap_or("?"),
            evaluation.fixture_id,
            evaluation.outcome.execution_success,
            evaluation.outcome.checks_passed,
            evaluation.outcome.task_success,
            evaluation.wall_duration_ms,
            evaluation.outcome.duration_ms
        );
        for check in &evaluation.outcome.checks {
            println!("  check {} {} ({} ms)", check.id, if check.success { "passed" } else { "FAILED" }, check.duration_ms);
        }
    }
    Ok(if evaluation.outcome.task_success { 0 } else { 1 })
}
