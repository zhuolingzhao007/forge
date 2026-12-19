use forge_domain::now_millis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileVersion {
    pub path: String,
    pub hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileChange {
    Created { path: String, after: String },
    Modified { path: String, before: String, after: String },
    Deleted { path: String, before: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeSet {
    pub id: String,
    pub task_id: String,
    pub changes: Vec<FileChange>,
    pub fingerprint: String,
    pub created_at: i64,
}

/// Build a deterministic ChangeSet from per-task edit journal entries
/// `(path, before_hash, after_hash)`.
pub fn build_changeset(task_id: &str, mut entries: Vec<(String, Option<String>, Option<String>)>) -> ChangeSet {
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut dedup: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
    for (path, before, after) in entries {
        match dedup.get_mut(&path) {
            None => { dedup.insert(path, (before, after)); }
            Some(existing) => {
                // keep the original before version, chain only the latest after version
                let _ = before;
                existing.1 = after;
            }
        }
    }
    let mut changes = Vec::new();
    for (path, (before, after)) in dedup {
        match (before, after) {
            (None, Some(after)) => changes.push(FileChange::Created { path, after }),
            (Some(before), Some(after)) if before != after => changes.push(FileChange::Modified { path, before, after }),
            (Some(before), None) => changes.push(FileChange::Deleted { path, before }),
            _ => {}
        }
    }
    let canonical = serde_json::to_string(&changes).unwrap_or_default();
    let mut hasher = blake3::Hasher::new();
    hasher.update(task_id.as_bytes());
    hasher.update(canonical.as_bytes());
    ChangeSet {
        id: uuid::Uuid::new_v4().to_string(),
        task_id: task_id.to_string(),
        changes,
        fingerprint: hasher.finalize().to_hex().to_string(),
        created_at: now_millis(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chains_edits_and_stable_fingerprint() {
        let entries = vec![
            ("a.rs".into(), None, Some("h1".into())),
            ("a.rs".into(), Some("h1".into()), Some("h2".into())),
            ("b.rs".into(), Some("b0".into()), Some("b1".into())),
        ];
        let cs = build_changeset("task-1", entries.clone());
        assert_eq!(cs.changes.len(), 2);
        let cs2 = build_changeset("task-1", entries);
        assert_eq!(cs.fingerprint, cs2.fingerprint);
        assert!(matches!(&cs.changes[0], FileChange::Created { path, after } if path == "a.rs" && after == "h2"));
    }
}
