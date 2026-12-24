//! L5 self-bootstrap consumer: when a Forge runtime bundle is promoted to active,
//! newly launched `forge` CLI processes switch to the promoted binary (after BLAKE3
//! verification). The currently running process image is never modified in place.

use forge_application::LabService;
use forge_store::Storage;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) fn maybe_reexec_active_bundle() {
    #[cfg(unix)]
    {
        if std::env::var("FORGE_NO_BUNDLE_REEXEC").ok().as_deref() == Some("1") {
            return;
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        // Never intercept help/version requests silently unless a bundle is actually active;
        // even for --help, switching to the active bundle is desired and harmless.
        let data_dir = data_dir_from_args(&args);
        if !data_dir.join("forge.db").is_file() {
            return;
        }
        let Some(binary) = active_bundle_binary(&data_dir) else {
            return;
        };
        let Ok(current_exe) = std::env::current_exe() else {
            return;
        };
        let target_canon = binary.canonicalize().unwrap_or_else(|_| binary.clone());
        let current_canon = current_exe.canonicalize().unwrap_or(current_exe);
        if target_canon == current_canon {
            return;
        }
        if let Ok(last) = std::env::var("FORGE_ACTIVE_BUNDLE_EXEC") {
            if Path::new(&last).canonicalize().ok().as_ref() == Some(&target_canon) {
                // Already executed this exact bundle binary in this process chain.
                if Path::new(&last) == target_canon || last == target_canon.to_string_lossy() {
                    return;
                }
            }
        }

        // Spawn target binary directly with exec (process image replacement).
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(&target_canon)
            .args(&args)
            .env("FORGE_ACTIVE_BUNDLE_EXEC", &target_canon)
            .exec();
        // exec only returns on failure; fall back to running the installed binary honestly.
        eprintln!(
            "[forge] warning: failed to exec active bundle binary ({}): {err}; continuing with current binary",
            target_canon.display()
        );
    }
}

fn data_dir_from_args(args: &[String]) -> PathBuf {
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a == "--data-dir" {
            if let Some(v) = iter.next() {
                return PathBuf::from(v);
            }
        } else if let Some(v) = a.strip_prefix("--data-dir=") {
            return PathBuf::from(v);
        }
    }
    if let Ok(v) = std::env::var("FORGE_DATA_DIR") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    forge_application::default_data_dir()
}

pub(crate) fn active_bundle_binary(data_dir: &Path) -> Option<PathBuf> {
    let storage = Arc::new(Storage::open(data_dir.join("forge.db")).ok()?);
    let lab = LabService::new(storage, data_dir);
    let bundle = lab.active_bundle("forge", "global", "*").ok().flatten()?;
    let bin_path = bundle
        .manifest
        .pointer("/binary/path")
        .and_then(|v| v.as_str())?
        .to_string();
    let expected_hash = bundle
        .manifest
        .pointer("/binary/blake3")
        .and_then(|v| v.as_str())?
        .to_string();
    let path = PathBuf::from(bin_path);
    if !path.is_file() {
        eprintln!(
            "[forge] warning: active bundle binary missing ({}), using current binary",
            path.display()
        );
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let actual = blake3::hash(&bytes).to_hex().to_string();
    if actual != expected_hash {
        eprintln!(
            "[forge] warning: active bundle binary BLAKE3 mismatch (expected {expected_hash}, got {actual}); refusing to execute it"
        );
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_bundle_returns_none() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("forge-selfboot-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(active_bundle_binary(&dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_active_bundle_from_data_dir_database() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("forge-selfboot-active-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("forge-candidate");
        std::fs::write(&bin, b"#!/bin/sh\necho candidate\n").unwrap();
        let hash = blake3::hash(&std::fs::read(&bin).unwrap())
            .to_hex()
            .to_string();
        let storage = Storage::open(dir.join("forge.db")).unwrap();
        let now = 1_700_000_000_000i64;
        storage
            .insert_runtime_bundle(&forge_domain::RuntimeBundle {
                id: forge_domain::RuntimeBundleId::new(),
                candidate_id: None,
                target_id: "forge".into(),
                revision: 1,
                label: "test".into(),
                version: "test".into(),
                manifest: serde_json::json!({
                    "binary": { "path": bin.to_string_lossy(), "blake3": hash }
                }),
                manifest_hash: "hash".into(),
                status: "active".into(),
                created_at: now,
                updated_at: now,
            })
            .unwrap();
        storage
            .set_active_revision(&forge_domain::ActiveRevisionPointer {
                target_kind: "runtime_bundle".into(),
                target_id: "forge".into(),
                scope_kind: "global".into(),
                scope_id: "*".into(),
                active_revision: 1,
                previous_revision: None,
                generation: 1,
                updated_at: now,
            })
            .unwrap();
        assert_eq!(active_bundle_binary(&dir).unwrap(), bin);
        let _ = std::fs::remove_dir_all(dir);
    }
}
