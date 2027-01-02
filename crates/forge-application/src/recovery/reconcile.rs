use super::*;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ReconciliationReport {
    pub checked: usize,
    pub applied: usize,
    pub not_applied: usize,
    pub conflicts: usize,
    #[serde(default)]
    pub unresolved: usize,
    #[serde(default)]
    pub read_errors: usize,
    pub entries: Vec<String>,
}

pub(crate) fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

pub(crate) fn canonical_or(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn classify_intent(
    storage: &Storage,
    rec: &forge_store::EditJournalRecord,
    workspace: &Path,
    report: &mut ReconciliationReport,
) -> Result<(), ForgeError> {
    report.checked += 1;
    let path = workspace.join(&rec.path);
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) => {
            report.read_errors += 1;
            report.unresolved += 1;
            report
                .entries
                .push(format!("{}: read failed ({err}); left pending", rec.path));
            return Ok(());
        }
    };
    let current = hash_text(&content);
    if current == rec.after_hash {
        if storage.update_edit_status_if_intent(&rec.id, "reconciled_applied")? {
            report.applied += 1;
            report
                .entries
                .push(format!("{}: already applied", rec.path));
        }
    } else if rec.before_hash.as_deref() == Some(current.as_str()) {
        if storage.update_edit_status_if_intent(&rec.id, "reconciled_not_applied")? {
            report.not_applied += 1;
            report
                .entries
                .push(format!("{}: not applied (safe to redo)", rec.path));
        }
    } else if storage.update_edit_status_if_intent(&rec.id, "reconciled_conflict")? {
        report.conflicts += 1;
        report.entries.push(format!(
            "{}: content differs from before/after (needs human)",
            rec.path
        ));
    }
    Ok(())
}

pub(crate) fn record_workspace(
    storage: &Storage,
    rec: &forge_store::EditJournalRecord,
) -> Result<Option<PathBuf>, ForgeError> {
    if let Some(root) = rec.workspace_root.as_deref().filter(|s| !s.is_empty()) {
        return Ok(Some(canonical_or(Path::new(root))));
    }
    let Some(run_id) = rec.run_id.as_deref() else {
        return Ok(None);
    };
    let Some(state) = storage.get_run_resume_state(run_id)? else {
        return Ok(None);
    };
    if state.workspace_root.is_empty() {
        return Ok(None);
    }
    Ok(Some(canonical_or(Path::new(&state.workspace_root))))
}

pub(crate) fn run_confirmed_interrupted(storage: &Storage, run_id: &str) -> Result<bool, ForgeError> {
    let Some(run) = storage.get_run(run_id)? else {
        return Ok(false);
    };
    if run.status.is_terminal() || run.status == forge_domain::RunStatus::Paused {
        return Ok(false);
    }
    if let Some(lease) = storage.get_run_lease(run_id)? {
        if lease.expires_at > now_millis() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Reconcile unfinished edit intents against current file contents. Never replays
/// writes: it only classifies what already happened on disk.
pub fn reconcile_edits(
    storage: &Storage,
    project_root: &Path,
) -> Result<ReconciliationReport, ForgeError> {
    let mut report = ReconciliationReport::default();
    let root = canonical_or(project_root);
    let pending = storage.list_edit_journal(Some("intent"))?;
    for rec in pending {
        let Some(workspace) = record_workspace(storage, &rec)? else {
            report.unresolved += 1;
            report
                .entries
                .push(format!("{}: workspace unknown; left pending", rec.path));
            continue;
        };
        if workspace != root {
            continue;
        }
        if let Some(run_id) = rec.run_id.as_deref() {
            if !run_confirmed_interrupted(storage, run_id)? {
                continue;
            }
        }
        classify_intent(storage, &rec, &workspace, &mut report)?;
    }
    Ok(report)
}

/// Reconcile only intents owned by `run_id`, using each record's actual
/// workspace (legacy records are inferred only when unambiguous).
pub fn reconcile_edits_for_run(
    storage: &Storage,
    run_id: &str,
    fallback_workspace_root: &Path,
) -> Result<ReconciliationReport, ForgeError> {
    let mut report = ReconciliationReport::default();
    let pending = storage.list_edit_journal_for_run(run_id, Some("intent"))?;
    let explicit_roots: BTreeSet<PathBuf> = pending
        .iter()
        .filter_map(|rec| rec.workspace_root.as_deref().filter(|s| !s.is_empty()))
        .map(|root| canonical_or(Path::new(root)))
        .collect();
    let state_root = storage
        .get_run_resume_state(run_id)?
        .map(|s| s.workspace_root)
        .filter(|s| !s.is_empty())
        .map(|s| canonical_or(Path::new(&s)));
    let fallback = canonical_or(fallback_workspace_root);
    for rec in pending {
        let workspace = if let Some(root) = rec.workspace_root.as_deref().filter(|s| !s.is_empty())
        {
            Some(canonical_or(Path::new(root)))
        } else if explicit_roots.len() > 1 {
            None
        } else if explicit_roots.len() == 1 {
            let only = explicit_roots.iter().next().cloned();
            match (&only, &state_root) {
                (Some(root), Some(state)) if root != state => None,
                _ => only,
            }
        } else {
            Some(state_root.clone().unwrap_or_else(|| fallback.clone()))
        };
        let Some(workspace) = workspace else {
            report.unresolved += 1;
            report
                .entries
                .push(format!("{}: workspace ambiguous; left pending", rec.path));
            continue;
        };
        classify_intent(storage, &rec, &workspace, &mut report)?;
    }
    Ok(report)
}
