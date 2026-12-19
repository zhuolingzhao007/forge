use forge_domain::ForgeError;
use forge_store::Storage;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Default)]
pub struct StorageInventory {
    pub db_bytes: u64,
    pub session_dirs: usize,
    pub session_bytes: u64,
    pub orphan_session_dirs: usize,
    pub worktree_dirs: usize,
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += dir_size(&p);
            } else if let Ok(meta) = p.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

fn known_session_ids(storage: &Storage) -> Result<HashSet<String>, ForgeError> {
    let sessions = storage.list_agent_sessions(100_000)?;
    Ok(sessions.into_iter().map(|s| s.id).collect())
}

fn orphan_session_dirs(storage: &Storage, data_dir: &Path) -> Result<Vec<std::path::PathBuf>, ForgeError> {
    let known = known_session_ids(storage)?;
    let mut orphans = Vec::new();
    if let Ok(entries) = std::fs::read_dir(data_dir.join("sessions")) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !known.contains(&name) {
                    orphans.push(entry.path());
                }
            }
        }
    }
    Ok(orphans)
}

pub fn inspect_storage(storage: &Storage, data_dir: &Path) -> Result<StorageInventory, ForgeError> {
    let db_bytes = storage.path().and_then(|p| p.metadata().ok()).map(|m| m.len()).unwrap_or(0);
    let sessions_dir = data_dir.join("sessions");
    let session_dirs = std::fs::read_dir(&sessions_dir)
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
        .unwrap_or(0);
    let session_bytes = dir_size(&sessions_dir);
    let orphans = orphan_session_dirs(storage, data_dir)?;
    let worktree_dirs = std::fs::read_dir(data_dir.join("worktrees"))
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    Ok(StorageInventory {
        db_bytes,
        session_dirs,
        session_bytes,
        orphan_session_dirs: orphans.len(),
        worktree_dirs,
    })
}

/// Only deletes unreferenced session directories; never touches referenced artifacts.
pub fn gc_storage(storage: &Storage, data_dir: &Path, dry_run: bool) -> Result<Vec<String>, ForgeError> {
    let orphans = orphan_session_dirs(storage, data_dir)?;
    let mut removed = Vec::new();
    for path in orphans {
        let label = path.strip_prefix(data_dir).unwrap_or(&path).to_string_lossy().into_owned();
        if !dry_run {
            std::fs::remove_dir_all(&path)?;
        }
        removed.push(label);
    }
    if !dry_run {
        let _ = storage.optimize();
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn gc_removes_only_orphan_session_dirs() {
        let root = std::env::temp_dir().join(format!("forge-gc-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("sessions/known")).unwrap();
        std::fs::create_dir_all(root.join("sessions/orphan")).unwrap();
        std::fs::write(root.join("sessions/orphan/x.jsonl"), "data").unwrap();
        let storage = Arc::new(Storage::open(root.join("forge.db")).unwrap());
        storage
            .upsert_agent_session(&forge_store::AgentSessionRecord {
                id: "known".into(), project_id: None, run_id: None, workspace_root: "/tmp".into(),
                session_file: None, model_provider: None, model_id: None, created_at: 1, updated_at: 1,
            })
            .unwrap();
        let inv = inspect_storage(&storage, &root).unwrap();
        assert_eq!(inv.session_dirs, 2);
        assert_eq!(inv.orphan_session_dirs, 1);
        let planned = gc_storage(&storage, &root, true).unwrap();
        assert_eq!(planned.len(), 1);
        assert!(root.join("sessions/orphan").exists());
        let removed = gc_storage(&storage, &root, false).unwrap();
        assert_eq!(removed.len(), 1);
        assert!(!root.join("sessions/orphan").exists());
        assert!(root.join("sessions/known").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
