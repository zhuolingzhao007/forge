use forge_application::{default_data_dir, Forge};
use forge_artifacts::{CaptureOptions, ObjectStore};
use forge_codegraph::{GraphContextRequest, GraphFileSnapshot, GraphOverlay};
use forge_domain::*;
use forge_workspace::{Materializer, VirtualWorkspace};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;

const FABRIC_USAGE: &str = "usage:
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

fn print_snapshot(snapshot: &ProjectSnapshot) {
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

fn source_extension(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "swift" | "kt" | "kts"
            | "java" | "c" | "h" | "cc" | "cpp" | "hpp" | "m" | "mm" | "rb" | "php" | "sh" | "bash" | "zsh"
    )
}

fn fabric_layer(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{FABRIC_USAGE}");
        return Ok(0);
    };
    let rest = args[1..].to_vec();
    match sub {
        "fork" => layer_fork(rest),
        "list" => layer_list(rest),
        "show" | "inspect" => layer_show(rest),
        "read" => layer_read(rest),
        "stat" => layer_stat(rest),
        "replace-symbol-body" => layer_replace_symbol_body(rest),
        "write" => layer_write(rest),
        "delete" => layer_delete(rest),
        "checkpoint" => layer_checkpoint(rest),
        "diff" => layer_diff(rest),
        "discard" => layer_discard(rest),
        "materialize" => layer_materialize(rest),
        "context" => layer_context(rest),
        other => Err(format!("unknown fabric layer subcommand: {other}\n{FABRIC_USAGE}")),
    }
}

fn parse_mode(raw: &str) -> Result<u32, String> {
    u32::from_str_radix(raw.trim_start_matches("0o"), 8).map_err(|_| format!("invalid octal mode: {raw}"))
}

fn layer_fork(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut owner: Option<String> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--owner" => owner = Some(iter.next().ok_or("missing value for --owner")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer fork option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let snapshot_id = positional.first().ok_or("fabric layer fork requires <snapshot-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::fork(forge.storage.clone(), &data_dir, snapshot_id, owner.as_deref())
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(ws.layer()).map_err(|e| e.to_string())?);
    } else {
        println!(
            "layer={} base={} revision={} status={}",
            ws.layer().id,
            ws.layer().base_snapshot,
            ws.layer().revision,
            ws.layer().status.as_str()
        );
    }
    Ok(0)
}

fn layer_list(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut base: Option<String> = None;
    let mut limit = 50usize;
    let mut as_json = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--base" => base = Some(iter.next().ok_or("missing value for --base")?),
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other => return Err(format!("unknown fabric layer list option: {other}")),
        }
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let list = forge.storage.list_workspace_layers(base.as_deref(), limit).map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
    } else if list.is_empty() {
        println!("no workspace layers");
    } else {
        for l in &list {
            println!(
                "{}\t{}\trev={}\tstatus={}\tfiles_overlay={}\tbase={}\towner={}",
                l.id,
                l.project_id,
                l.revision,
                l.status.as_str(),
                l.overlay.len(),
                l.base_snapshot,
                l.owner.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(0)
}

fn layer_show(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer show option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric layer show requires <layer-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let layer = forge
        .storage
        .get_workspace_layer(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("workspace layer not found: {id}"))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&layer).map_err(|e| e.to_string())?);
    } else {
        println!(
            "layer={} project={} base={} revision={} status={} owner={} root_tree={}",
            layer.id,
            layer.project_id,
            layer.base_snapshot,
            layer.revision,
            layer.status.as_str(),
            layer.owner.as_deref().unwrap_or("-"),
            layer.root_tree.map(|r| r.to_hex()).unwrap_or_else(|| "-".into())
        );
        for (path, entry) in &layer.overlay {
            match entry {
                OverlayEntry::File { content, size, .. } => println!("  M {path} {size} bytes {content}"),
                OverlayEntry::Deleted => println!("  D {path}"),
                OverlayEntry::Symlink { target } => println!("  L {path} -> {target}"),
            }
        }
    }
    Ok(0)
}

fn layer_read(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown fabric layer read option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric layer read requires <layer-id> <path>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, &positional[0]).map_err(|e| e.to_string())?;
    let bytes = ws.read_file(&positional[1]).map_err(|e| e.to_string())?;
    std::io::stdout().write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(0)
}

fn layer_write(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut text: Option<String> = None;
    let mut content_file: Option<PathBuf> = None;
    let mut expected: Option<ContentId> = None;
    let mut mode: Option<u32> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--text" => text = Some(iter.next().ok_or("missing value for --text")?),
            "--content-file" => content_file = Some(PathBuf::from(iter.next().ok_or("missing value for --content-file")?)),
            "--expected" => {
                let raw = iter.next().ok_or("missing value for --expected")?;
                expected = Some(ContentId::parse_hex(&raw).ok_or(format!("invalid content id: {raw}"))?);
            }
            "--mode" => mode = Some(parse_mode(&iter.next().ok_or("missing value for --mode")?)?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer write option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric layer write requires <layer-id> <path>".into());
    }
    let content = match (text, content_file) {
        (Some(t), None) => t.into_bytes(),
        (None, Some(f)) => std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?,
        (Some(_), Some(_)) => return Err("use either --text or --content-file".into()),
        (None, None) => return Err("fabric layer write requires --text or --content-file".into()),
    };
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let mut ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, &positional[0]).map_err(|e| e.to_string())?;
    let write = ws
        .write_file(&positional[1], &content, expected, mode)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&write).map_err(|e| e.to_string())?);
    } else {
        println!("wrote {} {} bytes revision={} content={}", write.path, write.size, write.revision, write.content);
    }
    Ok(0)
}

fn layer_delete(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut expected: Option<ContentId> = None;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--expected" => {
                let raw = iter.next().ok_or("missing value for --expected")?;
                expected = Some(ContentId::parse_hex(&raw).ok_or(format!("invalid content id: {raw}"))?);
            }
            other if other.starts_with('-') => return Err(format!("unknown fabric layer delete option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric layer delete requires <layer-id> <path> --expected HASH".into());
    }
    let expected = expected.ok_or("fabric layer delete requires --expected HASH")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let mut ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, &positional[0]).map_err(|e| e.to_string())?;
    let revision = ws.delete_file(&positional[1], expected).map_err(|e| e.to_string())?;
    println!("deleted {} revision={revision}", positional[1]);
    Ok(0)
}

fn layer_checkpoint(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer checkpoint option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric layer checkpoint requires <layer-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, id).map_err(|e| e.to_string())?;
    let snapshot = ws.checkpoint_snapshot().map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?);
    } else {
        print_snapshot(&snapshot);
    }
    Ok(0)
}

fn layer_diff(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer diff option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric layer diff requires <layer-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, id).map_err(|e| e.to_string())?;
    let diff = ws.diff_against_base().map_err(|e| e.to_string())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&diff).map_err(|e| e.to_string())?);
    } else {
        println!("layer {id} changes={} fingerprint={}", diff.changes.len(), diff.fingerprint);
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

fn layer_discard(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            other if other.starts_with('-') => return Err(format!("unknown fabric layer discard option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric layer discard requires <layer-id>")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, id).map_err(|e| e.to_string())?;
    ws.discard().map_err(|e| e.to_string())?;
    println!("discarded layer {id}");
    Ok(0)
}

fn layer_materialize(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut to: Option<PathBuf> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--to" => to = Some(PathBuf::from(iter.next().ok_or("missing value for --to")?)),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer materialize option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let id = positional.first().ok_or("fabric layer materialize requires <layer-id> --to DIR")?;
    let to = to.ok_or("fabric layer materialize requires --to DIR")?;
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, id).map_err(|e| e.to_string())?;
    let snapshot = ws.checkpoint_snapshot().map_err(|e| e.to_string())?;
    let result = Materializer::new(ws.objects().clone())
        .materialize_snapshot(snapshot.id.as_str(), &to)
        .map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"snapshot": snapshot, "materialized": result}))
                .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "materialized snapshot={} into {} files={} written={} removed={} unchanged={} bytes={}",
            result.snapshot_id,
            result.root.display(),
            result.file_count,
            result.files_written,
            result.files_removed,
            result.files_unchanged,
            result.bytes_written
        );
    }
    Ok(0)
}

fn layer_context(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut depth = 2usize;
    let mut max_tokens: Option<usize> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--depth" => depth = iter.next().ok_or("missing value for --depth")?.parse().map_err(|_| "invalid --depth".to_string())?,
            "--max-tokens" => {
                max_tokens = Some(iter.next().ok_or("missing value for --max-tokens")?.parse().map_err(|_| "invalid --max-tokens".to_string())?)
            }
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer context option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric layer context requires <layer-id> <symbol>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, &positional[0]).map_err(|e| e.to_string())?;

    // Build the base graph snapshot from the immutable base snapshot's source files.
    let mut base_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (path, entry) in ws.base_leaves() {
        if !source_extension(path) {
            continue;
        }
        if let TreeEntry::File { content, .. } = entry {
            if let Ok(bytes) = ws.objects().read_object(content) {
                base_files.insert(path.clone(), bytes);
            }
        }
    }
    let base = GraphFileSnapshot::from_files(base_files);
    let mut changes: BTreeMap<String, String> = BTreeMap::new();
    let mut deleted: BTreeSet<String> = BTreeSet::new();
    for path in ws.modified_paths() {
        if !source_extension(&path) {
            continue;
        }
        match ws.list_files().map_err(|e| e.to_string())?.get(&path) {
            Some(entry) => {
                if let TreeEntry::File { .. } = entry {
                    if let Ok(bytes) = ws.read_file(&path) {
                        if let Ok(text) = String::from_utf8(bytes) {
                            changes.insert(path.clone(), text);
                        }
                    }
                }
            }
            None => {
                deleted.insert(path.clone());
            }
        }
    }
    let overlay = GraphOverlay::build(base, &changes, &deleted).map_err(|e| e.to_string())?;
    let request = GraphContextRequest {
        symbol: positional[1].clone(),
        include: vec![],
        depth: depth.clamp(1, 4),
        max_tokens,
    };
    let context = overlay.context(&request).map_err(|e| e.to_string())?;
    if as_json {
        let value = serde_json::json!({
            "metadata": overlay.metadata(),
            "context": context,
            "api_changes": overlay.api_changes,
            "invalidated_consumers": overlay.invalidated_consumers,
            "modified": overlay.modified,
            "deleted": overlay.deleted,
            "updated_fragments": overlay.updated_fragments,
        });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        println!(
            "{} {} {}:{} freshness={} consumers={} tests={} modified={} deleted={} api_changes={} invalidated={}",
            context.symbol.kind,
            context.symbol.name,
            context.symbol.path,
            context.symbol.line,
            context.freshness,
            context.consumers.len(),
            context.tests.len(),
            overlay.modified.len(),
            overlay.deleted.len(),
            overlay.api_changes.len(),
            overlay.invalidated_consumers.len()
        );
        for change in &overlay.api_changes {
            println!("  api {} {} {}: {:?} -> {:?}", change.path, change.kind, change.symbol, change.before, change.after);
        }
        for consumer in &overlay.invalidated_consumers {
            println!("  invalidated {}:{} ({})", consumer.path, consumer.line, consumer.changed_symbol);
        }
        println!("definition:\n{}", context.definition);
    }
    Ok(0)
}

fn layer_stat(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer stat option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 2 {
        return Err("fabric layer stat requires <layer-id> <path>".into());
    }
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, &positional[0]).map_err(|e| e.to_string())?;
    let path = &positional[1];
    let leaves = ws.list_files().map_err(|e| e.to_string())?;
    let entry = leaves.get(path).ok_or_else(|| format!("file not found in layer: {path}"))?;
    let in_overlay = ws.layer().overlay.contains_key(path);
    let value = match entry {
        TreeEntry::File { content, size, mode } => serde_json::json!({
            "path": path,
            "kind": "file",
            "content": content.to_hex(),
            "size": size,
            "mode": format!("{:o}", mode),
            "overlay": in_overlay,
        }),
        TreeEntry::Symlink { target } => serde_json::json!({
            "path": path,
            "kind": "symlink",
            "target": target,
            "overlay": in_overlay,
        }),
        TreeEntry::Directory { .. } => serde_json::json!({"path": path, "kind": "directory", "overlay": in_overlay}),
    };
    if as_json {
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        println!("{value}");
    }
    Ok(0)
}

fn layer_replace_symbol_body(args: Vec<String>) -> Result<i32, String> {
    let mut data_dir = default_data_dir();
    let mut body_text: Option<String> = None;
    let mut body_file: Option<PathBuf> = None;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--body" => body_text = Some(iter.next().ok_or("missing value for --body")?),
            "--body-file" => body_file = Some(PathBuf::from(iter.next().ok_or("missing value for --body-file")?)),
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown fabric layer replace-symbol-body option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    if positional.len() < 3 {
        return Err("fabric layer replace-symbol-body requires <layer-id> <path> <symbol>".into());
    }
    let body = match (body_text, body_file) {
        (Some(t), None) => t,
        (None, Some(f)) => std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?,
        (Some(_), Some(_)) => return Err("use either --body or --body-file".into()),
        (None, None) => return Err("fabric layer replace-symbol-body requires --body or --body-file".into()),
    };
    let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
    let mut ws = VirtualWorkspace::open(forge.storage.clone(), &data_dir, &positional[0]).map_err(|e| e.to_string())?;
    let path = positional[1].clone();
    let leaves = ws.list_files().map_err(|e| e.to_string())?;
    let (current, mode) = match leaves.get(&path) {
        Some(TreeEntry::File { content, mode, .. }) => (*content, *mode),
        Some(_) => return Err(format!("not a regular file in layer: {path}")),
        None => return Err(format!("file not found in layer: {path}")),
    };
    let original = String::from_utf8(ws.read_file(&path).map_err(|e| e.to_string())?)
        .map_err(|_| format!("file is not valid UTF-8: {path}"))?;
    let (updated, symbol) = forge_codegraph::replace_symbol_body_text(&path, &original, &positional[2], &body)
        .map_err(|e| e.to_string())?;
    let write = ws
        .write_file(&path, updated.as_bytes(), Some(current), Some(mode))
        .map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "write": write,
                "symbol": symbol,
                "old_content": current,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "replaced body of {} in layer {} ({} -> {}, revision={})",
            symbol.name, ws.layer().id, current, write.content, write.revision
        );
    }
    Ok(0)
}
