use crate::fabric_layer_cli::*;

use forge_application::{default_data_dir, Forge};
use forge_artifacts::{CaptureOptions, ObjectStore};
use forge_domain::*;
use std::io::Write;
use std::path::PathBuf;

pub(crate) const FABRIC_USAGE: &str = "usage:
  forge fabric capture [--workspace DIR] [--data-dir DIR] [--full] [--include-ignored] [--parent SNAPSHOT] [--json]
  forge fabric snapshots [--workspace DIR] [--limit N] [--data-dir DIR] [--json]
  forge fabric show <snapshot-id> [--data-dir DIR] [--json]
  forge fabric diff <from-snapshot> <to-snapshot> [--data-dir DIR] [--json]
  forge fabric read <snapshot-id> <path> [--data-dir DIR]
  forge fabric verify <snapshot-id> [--data-dir DIR] [--json]
  forge fabric staging-clean [--older-than-ms N] [--data-dir DIR]
  forge fabric gc [--grace-ms N] [--dry-run] [--data-dir DIR] [--json]
  forge fabric layer fork <snapshot-id> [--owner NAME] [--data-dir DIR] [--json]
  forge fabric layer list [--base SNAPSHOT] [--limit N] [--data-dir DIR] [--json]
  forge fabric layer show <layer-id> [--data-dir DIR] [--json]
  forge fabric layer read <layer-id> <path> [--data-dir DIR]
  forge fabric layer write <layer-id> <path> (--text TEXT | --content-file FILE) [--expected HASH] [--mode OCTAL] [--data-dir DIR] [--json]
  forge fabric layer stat <layer-id> <path> [--data-dir DIR] [--json]
  forge fabric layer replace-symbol-body <layer-id> <path> <symbol> (--body TEXT | --body-file FILE) [--data-dir DIR] [--json]
  forge fabric layer delete <layer-id> <path> --expected HASH [--data-dir DIR]
  forge fabric layer checkpoint <layer-id> [--data-dir DIR] [--json]
  forge fabric layer diff <layer-id> [--data-dir DIR] [--json]
  forge fabric layer discard <layer-id> [--data-dir DIR]
  forge fabric layer materialize <layer-id> --to DIR [--data-dir DIR] [--json]
  forge fabric layer context <layer-id> <symbol> [--depth N] [--max-tokens N] [--data-dir DIR] [--json]";

fn open_store(data_dir: &PathBuf) -> Result<(Forge, ObjectStore), String> {
    let forge = Forge::open(data_dir).map_err(|e| e.to_string())?;
    let store = ObjectStore::new(data_dir, forge.storage.clone());
    Ok((forge, store))
}

pub(crate) fn print_snapshot(snapshot: &ProjectSnapshot) {
    println!(
        "snapshot: {}\nproject: {}\nsource: {}\nroot_tree: {}\nparent: {}\nfiles: {}\ncreated_at: {}",
        snapshot.id,
        snapshot.project_id,
        snapshot.source.as_str(),
        snapshot.root_tree,
        snapshot.parent.as_ref().map(|p| p.as_str()).unwrap_or("-"),
        snapshot.metadata.get("file_count").and_then(|v| v.as_u64()).unwrap_or(0),
        snapshot.created_at
    );
    if let Some(git) = &snapshot.git {
        println!(
            "git: head={} dirty={} dirty_paths={} untracked_paths={}",
            git.head.as_deref().unwrap_or("-"),
            git.dirty,
            git.dirty_paths.len(),
            git.untracked_paths.len()
        );
    }
    if let Some(skipped) = snapshot.metadata.get("skipped_large").and_then(|v| v.as_array()) {
        if !skipped.is_empty() {
            let names: Vec<String> = skipped.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
            println!("warning: skipped large files: {}", names.join(", "));
        }
    }
    if let Some(warnings) = snapshot.metadata.get("skipped_unreadable").and_then(|v| v.as_array()) {
        if !warnings.is_empty() {
            let names: Vec<String> = warnings.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
            println!("warning: skipped unreadable files: {}", names.join(", "));
        }
    }
}

pub fn cmd_fabric(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{FABRIC_USAGE}");
        return Ok(0);
    };
    if matches!(sub, "-h" | "--help" | "help") {
        println!("{FABRIC_USAGE}");
        return Ok(0);
    }
    let rest = args[1..].to_vec();
    match sub {
        "capture" => fabric_capture(rest),
        "snapshots" | "list" => fabric_snapshots(rest),
        "show" | "inspect" => fabric_show(rest),
        "diff" => fabric_diff(rest),
        "read" => fabric_read(rest),
        "verify" => fabric_verify(rest),
        "staging-clean" => fabric_staging_clean(rest),
        "gc" => fabric_gc(rest),
        "layer" => fabric_layer(rest),
        other => Err(format!("unknown fabric subcommand: {other}\n{FABRIC_USAGE}")),
    }
}

fn fabric_capture(args: Vec<String>) -> Result<i32, String> {
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut full = false;
    let mut include_ignored = false;
    let mut parent: Option<SnapshotId> = None;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--project" | "--cwd" => {
                workspace = PathBuf::from(iter.next().ok_or("missing value for --workspace")?)
            }
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--full" => full = true,
            "--include-ignored" => include_ignored = true,
            "--parent" => parent = Some(SnapshotId::from(iter.next().ok_or("missing value for --parent")? as String)),
            "--json" => as_json = true,
            other => return Err(format!("unknown fabric capture option: {other}")),
        }
    }
    let root = workspace.canonicalize().map_err(|e| format!("cannot open workspace: {e}"))?;
    let (forge, store) = open_store(&data_dir)?;
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let mode = if full {
        SnapshotCaptureMode::Full
    } else if parent.is_some() {
        SnapshotCaptureMode::Incremental
    } else {
        SnapshotCaptureMode::GitBaseline
    };
    let snapshot = store
        .capture_snapshot(
            &project.id,
            &root,
            &CaptureOptions { mode, include_ignored, parent },
        )
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?);
    } else {
        print_snapshot(&snapshot);
    }
    Ok(0)
}

fn fabric_snapshots(args: Vec<String>) -> Result<i32, String> {
    let mut workspace: Option<PathBuf> = None;
    let mut data_dir = default_data_dir();
    let mut limit = 20usize;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--project" | "--cwd" => {
                workspace = Some(PathBuf::from(iter.next().ok_or("missing value for --workspace")?))
            }
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other => return Err(format!("unknown fabric snapshots option: {other}")),
        }
    }
    let (forge, store) = open_store(&data_dir)?;
    let project_id = match workspace {
        Some(root) => Some(forge.projects.open_project(&root).map_err(|e| e.to_string())?.id),
        None => None,
    };
    let list = store
        .list_snapshots(project_id.as_ref().map(|p| p.as_str()), limit)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
    } else if list.is_empty() {
        println!("no snapshots");
    } else {
        for s in &list {
            println!(
                "{}\t{}\tsource={}\tparent={}\tfiles={}\tcreated={}",
                s.id,
                s.project_id,
                s.source.as_str(),
                s.parent.as_ref().map(|p| p.as_str()).unwrap_or("-"),
                s.metadata.get("file_count").and_then(|v| v.as_u64()).unwrap_or(0),
                s.created_at
            );
        }
    }
    Ok(0)
}

fn fabric_show(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric show option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric show requires <snapshot-id>")?;
    let (_forge, store) = open_store(&data_dir)?;
    let snapshot = store.get_snapshot(id).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?);
    } else {
        print_snapshot(&snapshot);
        println!("metadata: {}", snapshot.metadata);
    }
    Ok(0)
}

fn fabric_diff(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric diff option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric diff requires <from-snapshot> <to-snapshot>".into());
    }
    let (_forge, store) = open_store(&data_dir)?;
    let diff = store
        .diff_snapshots(&positional[0], &positional[1])
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&diff).map_err(|e| e.to_string())?);
    } else {
        println!("diff {} -> {} ({} change(s), fingerprint={})", diff.from, diff.to, diff.changes.len(), diff.fingerprint);
        for change in &diff.changes {
            let label = match change.kind {
                SnapshotChangeKind::Created => "A",
                SnapshotChangeKind::Modified => "M",
                SnapshotChangeKind::Deleted => "D",
            };
            println!(
                "{label}\t{}\t{} -> {}",
                change.path,
                change.before.map(|c| c.to_hex()).unwrap_or_else(|| "-".into()),
                change.after.map(|c| c.to_hex()).unwrap_or_else(|| "-".into())
            );
        }
    }
    Ok(0)
}

fn fabric_read(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown fabric read option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric read requires <snapshot-id> <path>".into());
    }
    let (_forge, store) = open_store(&data_dir)?;
    let bytes = store
        .read_snapshot_file(&positional[0], &positional[1])
        .map_err(|e| e.to_string())?;
    std::io::stdout().write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(0)
}

fn fabric_verify(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric verify option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric verify requires <snapshot-id>")?;
    let (_forge, store) = open_store(&data_dir)?;
    let integrity = store.verify_snapshot(id).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&integrity).map_err(|e| e.to_string())?);
    } else {
        println!(
            "integrity={} checked_objects={} missing={} corrupt={}",
            if integrity.ok { "ok" } else { "failed" },
            integrity.checked_objects,
            integrity.missing.len(),
            integrity.corrupt.len()
        );
        for missing in &integrity.missing {
            println!("  missing {missing}");
        }
        for corrupt in &integrity.corrupt {
            println!("  corrupt {corrupt}");
        }
    }
    Ok(if integrity.ok { 0 } else { 1 })
}

fn fabric_staging_clean(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut older_than_ms = 0i64;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--older-than-ms" => {
                older_than_ms = iter.next().ok_or("missing value for --older-than-ms")?.parse().map_err(|_| "invalid --older-than-ms".to_string())?
            }
            other => return Err(format!("unknown fabric staging-clean option: {other}")),
        }
    }
    let (forge, _store) = open_store(&data_dir)?;
    let store = ObjectStore::new(&data_dir, forge.storage.clone());
    let removed = store.cleanup_staging(older_than_ms).map_err(|e| e.to_string())?;
    println!("removed {removed} stale staging file(s)");
    Ok(0)
}

fn fabric_gc(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut grace_ms = 24 * 60 * 60 * 1000i64;
    let mut dry_run = false;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--grace-ms" => {
                grace_ms = iter.next().ok_or("missing value for --grace-ms")?.parse().map_err(|_| "invalid --grace-ms".to_string())?
            }
            "--dry-run" => dry_run = true,
            "--json" => as_json = true,
            other => return Err(format!("unknown fabric gc option: {other}")),
        }
    }
    let (_forge, store) = open_store(&data_dir)?;
    let report = store.gc(grace_ms, dry_run).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        println!(
            "gc dry_run={} reachable={} unreferenced={} skipped_young={} deleted={} bytes_reclaimable={}",
            report.dry_run,
            report.reachable_objects,
            report.unreferenced_objects,
            report.skipped_young,
            report.deleted_objects,
            report.bytes_reclaimable
        );
    }
    Ok(0)
}

