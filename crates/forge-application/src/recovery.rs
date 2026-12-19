use forge_domain::ForgeError;
use forge_store::Storage;
use std::path::Path;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ReconciliationReport {
    pub checked: usize,
    pub applied: usize,
    pub not_applied: usize,
    pub conflicts: usize,
    pub entries: Vec<String>,
}

fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// Reconcile unfinished edit intents against current file contents. Never replays
/// writes: it only classifies what already happened on disk.
pub fn reconcile_edits(storage: &Storage, project_root: &Path) -> Result<ReconciliationReport, ForgeError> {
    let mut report = ReconciliationReport::default();
    let pending = storage.list_edit_journal(Some("intent"))?;
    for rec in pending {
        report.checked += 1;
        let path = project_root.join(&rec.path);
        match std::fs::read_to_string(&path).ok().map(|s| hash_text(&s)) {
            Some(current) if current == rec.after_hash => {
                storage.update_edit_status(&rec.id, "reconciled_applied")?;
                report.applied += 1;
                report.entries.push(format!("{}: already applied", rec.path));
            }
            Some(current) if rec.before_hash.as_deref() == Some(current.as_str()) => {
                storage.update_edit_status(&rec.id, "reconciled_not_applied")?;
                report.not_applied += 1;
                report.entries.push(format!("{}: not applied (safe to redo)", rec.path));
            }
            _ => {
                storage.update_edit_status(&rec.id, "reconciled_conflict")?;
                report.conflicts += 1;
                report.entries.push(format!("{}: content differs from before/after (needs human)", rec.path));
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_domain::now_millis;
    use forge_store::EditJournalRecord;

    #[test]
    fn classifies_intents_without_replaying_writes() {
        let dir = std::env::temp_dir().join(format!("forge-recover-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "new").unwrap();
        std::fs::write(dir.join("b.txt"), "old").unwrap();
        let storage = Storage::open_in_memory().unwrap();
        for (name, before, after) in [("a.txt", "old", "new"), ("b.txt", "old", "new")] {
            storage
                .insert_edit_intent(&EditJournalRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    run_id: None,
                    session_id: None,
                    tool: "edit_file".into(),
                    path: name.into(),
                    before_hash: Some(hash_text(before)),
                    after_hash: hash_text(after),
                    status: "intent".into(),
                    created_at: now_millis(),
                    updated_at: now_millis(),
                })
                .unwrap();
        }
        let report = reconcile_edits(&storage, &dir).unwrap();
        assert_eq!(report.checked, 2);
        assert_eq!(report.applied, 1);
        assert_eq!(report.not_applied, 1);
        assert_eq!(report.conflicts, 0);
        assert!(storage.list_edit_journal(Some("intent")).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
