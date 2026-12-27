use crate::Storage;

/// A hint to re-read committed data. State and trace have independent cursors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionChange {
    State,
    Trace,
}

impl Storage {
    /// The owner of this connection can install one notifier when opening it.
    pub fn set_mission_notifier(&self, notify: impl Fn(MissionChange) + Send + Sync + 'static) {
        self.mission_notifier.get_or_init(|| Box::new(notify));
    }

    pub(crate) fn notify_mission_change(&self, change: MissionChange) {
        if let Some(notify) = self.mission_notifier.get() {
            notify(change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MissionProjections, MissionRow};
    use std::sync::{mpsc, Arc};

    #[test]
    fn notifies_after_commit_and_ignores_missing_rows() {
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let weak = Arc::downgrade(&storage);
        let (tx, rx) = mpsc::channel();
        storage.set_mission_notifier(move |change| {
            assert!(weak
                .upgrade()
                .unwrap()
                .conn
                .try_lock()
                .unwrap()
                .is_autocommit());
            tx.send(change).unwrap();
        });
        let row = MissionRow {
            id: "m".into(),
            project_id: "p".into(),
            parent_id: None,
            fork_seq: None,
            title: "title".into(),
            objective: "objective".into(),
            pipeline: "quick".into(),
            autonomy: 1,
            status: "running".into(),
            pause_reason: None,
            priority: 0,
            policy_json: "{}".into(),
            budget_json: "{}".into(),
            playbook_id: None,
            trigger_id: None,
            created_at: 1,
            updated_at: 1,
            finished_at: None,
            archived_at: None,
        };
        let projections = MissionProjections::default();
        assert!(storage
            .mission_commit_existing(&row, &[], &projections)
            .is_err());
        storage.mission_commit(&row, &[], &projections).unwrap();
        storage
            .mission_trace_append("m", "a", 1, "text", None, "out")
            .unwrap();
        storage.mission_archive("m", 2).unwrap();
        assert!(storage.mission_delete("m").unwrap());
        assert!(!storage.mission_delete("m").unwrap());
        storage
            .mission_trace_append("m", "a", 3, "text", None, "late")
            .unwrap();
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                MissionChange::State,
                MissionChange::Trace,
                MissionChange::State,
                MissionChange::State,
            ]
        );
    }
}
