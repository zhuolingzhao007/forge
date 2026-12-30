use super::*;
use crate::runner::{active_worker_count, tests::TestHooks, MissionRunner};
use forge_store::{MissionMerge, WorkspaceMerge};
use forge_workspace::file_version;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const ATTEMPT: &str = "T1-a1";

fn submission(changed_files: Vec<String>) -> Command {
    Command::SubmitAttempt {
        attempt_id: ATTEMPT.into(),
        changed_files,
        summary: "ok".into(),
        tokens: 7,
        cost_usd: 0.1,
    }
}

struct Fixture {
    forge: Arc<Forge>,
    root: PathBuf,
    id: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.forge.data_dir);
    }
}

impl Fixture {
    fn new() -> (Self, MissionService) {
        let test = Self::queued(2);
        let owner = test.start_attempt(&test.forge);
        (test, owner)
    }

    fn queued(autonomy: u8) -> Self {
        let dir =
            std::env::temp_dir().join(format!("forge-merge-{}", forge_domain::LeaseId::new()));
        let root = dir.join("repo");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a"), "old").unwrap();
        fs::write(root.join("b"), "delete").unwrap();
        let forge = Arc::new(Forge::open(&dir).unwrap());
        let project = forge.projects.open_project(&root).unwrap();
        let svc = MissionService::new(&forge);
        let id = svc
            .create(
                project.id.to_string(),
                String::new(),
                "merge".into(),
                Some("quick".into()),
                Some(autonomy),
                json!({"confirmMode":"auto"}),
                json!({}),
                "user",
                None,
            )
            .unwrap()
            .id;
        let task = serde_json::from_value(json!({
            "id":"T1", "objective":"edit", "writeScope":["a","b","c"]
        }))
        .unwrap();
        svc.execute(
            &id,
            Command::AddTasks {
                plan_version: 1,
                tasks: vec![task],
            },
            "user",
            None,
        )
        .unwrap();
        svc.execute(&id, Command::Start, "user", None).unwrap();
        Self { forge, root, id }
    }

    fn start_attempt(&self, forge: &Arc<Forge>) -> MissionService {
        let owner = MissionService::claim(forge, &self.id).unwrap().unwrap();
        owner
            .execute(
                &self.id,
                Command::StartAttempt {
                    attempt_id: ATTEMPT.into(),
                    run_id: None,
                    snap_start: None,
                },
                "runner",
                None,
            )
            .unwrap();
        owner
    }

    /// Stand-in for an isolated workspace: apply `edit` to a copy of the tree and
    /// pin `paths` against what the project held when the copy was made.
    fn prepare(&self, paths: &[String], edit: impl Fn(&std::path::Path)) -> (WorkspaceMerge, fs::File) {
        let copy = self.forge.data_dir.join("attempt");
        fs::create_dir_all(&copy).unwrap();
        let root = self.root.canonicalize().unwrap();
        for entry in fs::read_dir(&root).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
        let files: Vec<_> = paths
            .iter()
            .map(|path| (path.clone(), file_version(&root.join(path)).unwrap()))
            .collect();
        edit(&copy);
        let prepared = self.workspace().prepare(&copy, &root, &files).unwrap();
        // Recovery must work even when the attempt's workspace is gone.
        fs::remove_dir_all(copy).unwrap();
        prepared
    }

    fn submit(&self, owner: &MissionService) -> MissionMerge {
        let paths = vec!["a".into(), "b".into(), "c".into()];
        let (workspace, gc_guard) = self.prepare(&paths, |copy| {
            fs::write(copy.join("a"), "new").unwrap();
            fs::remove_file(copy.join("b")).unwrap();
            fs::write(copy.join("c"), [0xff, 0x00]).unwrap();
        });
        let merge = owner.submit_merge(submission(paths), workspace).unwrap();
        drop(gc_guard);
        merge
    }

    fn workspace(&self) -> MergeWorkspace {
        MergeWorkspace::new(&self.forge.data_dir, self.forge.storage.clone())
    }

    fn edit(&self, command: Command) -> MissionState {
        MissionService::new(&self.forge)
            .execute(&self.id, command, "user", None)
            .unwrap()
    }

    fn assert_result(&self) {
        assert_eq!(fs::read(self.root.join("a")).unwrap(), b"new");
        assert!(!self.root.join("b").exists());
        assert_eq!(fs::read(self.root.join("c")).unwrap(), [0xff, 0x00]);
        let state = MissionService::new(&self.forge).state(&self.id).unwrap();
        assert_eq!(state.attempts.len(), 1);
        assert_eq!(state.attempts[0].status, "accepted");
        assert_eq!(state.tasks[0].status, "merged");
        assert_eq!(state.budget_ledger.spent_tokens, 7);
        assert!(self
            .forge
            .storage
            .mission_merge(&self.id, ATTEMPT)
            .unwrap()
            .is_none());
        let digest = state.attempts[0].merge_id.as_ref().unwrap();
        assert!(self
            .forge
            .storage
            .list_cas_references_for_owner("mission_merge", digest)
            .unwrap()
            .is_empty());
    }
}

#[test]
fn runner_policy_rejection_pauses_with_the_guard_reason_and_no_manifest() {
    for isolated in [true, false] {
        let (test, owner) = Fixture::new();
        let command = submission(vec!["outside".into()]);
        let result = if isolated {
            let (workspace, gc_guard) = test.prepare(&["outside".into()], |copy| {
                fs::write(copy.join("outside"), "denied").unwrap();
            });
            let result = owner.submit_merge(command, workspace);
            drop(gc_guard);
            result.map(|_| owner.state(&test.id).unwrap())
        } else {
            owner.execute(&test.id, command, "runner", None)
        };
        let error = result.unwrap_err();
        assert!(error.contains("out of write scope: outside"), "{error}");
        let user = MissionService::new(&test.forge);
        let state = user.state(&test.id).unwrap();
        assert_eq!(state.status, "paused");
        assert_eq!(state.pause_reason.as_deref(), Some(error.as_str()));
        assert_eq!(state.attempts[0].status, "rejected");
        assert_eq!(state.tasks[0].status, "failed");
        assert_eq!(state.budget_ledger.reserved_tokens, 0);
        let events = user.events(&test.id, 0).unwrap();
        let rejection = events
            .iter()
            .find(|e| e.event_type == "attempt.rejected")
            .unwrap();
        let pause = events.last().unwrap();
        assert_eq!(pause.event_type, "mission.paused");
        assert_eq!(rejection.causation, pause.causation);
        assert!(test
            .forge
            .storage
            .mission_merge(&test.id, ATTEMPT)
            .unwrap()
            .is_none());
        assert!(!test.root.join("outside").exists());
        assert_eq!(test.edit(Command::Resume).attempts[1].status, "queued");
    }
}

#[test]
fn manual_submissions_without_a_manifest_can_still_be_rejected() {
    let (test, _owner) = Fixture::new();
    test.edit(submission(vec!["a".into()]));
    let state = test.edit(Command::RejectAttempt {
        attempt_id: ATTEMPT.into(),
        reason: "manual review".into(),
    });
    assert_eq!(state.attempts[0].status, "rejected");
    assert_eq!(state.attempts[0].reason.as_deref(), Some("manual review"));
    assert_eq!(state.status, "running");
}

#[test]
fn pending_merge_survives_manual_commands_and_late_plan_approval() {
    let test = Fixture::queued(1);
    let user = MissionService::new(&test.forge);
    let child = user
        .fork(&test.id, None, "plan_override".into(), None)
        .unwrap();
    let owner = test.start_attempt(&test.forge);
    let proposal = |kind: &str| Command::ProposePlanChange {
        proposal: serde_json::from_value(json!({
            "kind":kind, "target":"T1", "scope":["a"], "dependsOn":[]
        }))
        .unwrap(),
    };
    let before = test.edit(proposal("change_scope"));
    let merge = test.submit(&owner);
    let pending = user.state(&test.id).unwrap();
    for command in [
        Command::RejectAttempt {
            attempt_id: ATTEMPT.into(),
            reason: "failed".into(),
        },
        Command::Rollback {
            target_stage_id: before.stages[0].id.clone(),
            reason: None,
        },
        Command::DecidePlanChange {
            proposal_id: before.plan_proposals[0].id.clone(),
            approved: true,
            feedback: None,
        },
        proposal("change_scope"),
        proposal("change_deps"),
        Command::FailFollowUp {
            reason: "cannot replan".into(),
        },
    ] {
        let error = user.execute(&test.id, command, "user", None).unwrap_err();
        assert!(error.contains("pending workspace merge"), "{error}");
    }
    assert!(user
        .fork(&test.id, None, "plan_override".into(), None)
        .is_err());
    assert!(user.adopt_fork(&child.id).is_err());
    assert!(user.archive(&test.id).is_err());
    assert_eq!(user.state(&test.id).unwrap(), pending);
    assert_eq!(
        test.forge
            .storage
            .list_cas_references_for_owner("mission_merge", &merge.id().unwrap().to_hex())
            .unwrap()
            .len(),
        2
    );
    finish_merge(&test.forge, &owner, &test.id, ATTEMPT).unwrap();
    test.assert_result();
}

#[test]
fn adopting_a_fork_rechecks_the_child_in_the_parent_transaction() {
    let mut test = Fixture::queued(2);
    let user = MissionService::new(&test.forge);
    let child = user
        .fork(&test.id, None, "plan_override".into(), None)
        .unwrap();
    let _owner = test.start_attempt(&test.forge);
    assert!(user
        .fork(&test.id, None, "plan_override".into(), None)
        .is_err());
    assert!(user.adopt_fork(&child.id).is_err());
    let parent = test.edit(Command::Pause { reason: None });
    test.id = child.id.clone();
    let peer = Arc::new(Forge::open(&test.forge.data_dir).unwrap());
    let worker = test.start_attempt(&peer);
    assert!(user.adopt_fork(&child.id).is_err());
    test.submit(&worker);
    assert!(user
        .adopt_fork(&child.id)
        .unwrap_err()
        .contains("pending workspace merge"));
    // Another caller prepared the adoption before the worker submitted.
    let stale = Command::AdoptFork {
        child_id: child.id.clone(),
        snapshot: json!(child),
    };
    let error = user.execute(&parent.id, stale, "user", None).unwrap_err();
    assert!(error.contains("changed while adopting"), "{error}");
    assert_eq!(user.state(&parent.id).unwrap(), parent);
    assert!(test
        .forge
        .storage
        .mission_get(&child.id)
        .unwrap()
        .unwrap()
        .archived_at
        .is_none());
    finish_merge(&test.forge, &worker, &child.id, ATTEMPT).unwrap();
    test.assert_result();
    let adopted = user.adopt_fork(&child.id).unwrap();
    assert_eq!(adopted.tasks[0].status, "merged");
    let later = user
        .execute(
            &parent.id,
            Command::SetConfirmMode {
                mode: "strict".into(),
            },
            "user",
            None,
        )
        .unwrap();
    assert_eq!(user.adopt_fork(&child.id).unwrap(), later);
    user.archive(&child.id).unwrap();
    assert!(user
        .execute(
            &child.id,
            Command::SetConfirmMode {
                mode: "auto".into()
            },
            "user",
            None
        )
        .is_err());
    let other = user
        .fork(&parent.id, None, "plan_override".into(), None)
        .unwrap();
    user.archive(&other.id).unwrap();
    assert!(user.adopt_fork(&other.id).is_err());
}

#[test]
fn inbox_cancellation_aborts_pending_while_pause_and_resume_retain_it() {
    let (test, owner) = Fixture::new();
    test.submit(&owner);
    for action in ["pause", "cancel"] {
        let state = test.edit(Command::OpenInbox {
            kind: "triage".into(),
            blocking: true,
            payload: json!({}),
        });
        let state = test.edit(Command::AnswerInbox {
            item_id: state.inbox.last().unwrap().id.clone(),
            answer: json!({"action":action}),
        });
        if action == "pause" {
            assert_eq!(state.status, "paused");
            assert!(test.edit(Command::Resume).attempts[0].pending_merge());
        } else {
            assert_eq!(state.status, "cancelled");
            assert_eq!(state.attempts[0].status, "aborted");
            assert!(test
                .forge
                .storage
                .mission_merge(&test.id, ATTEMPT)
                .unwrap()
                .is_none());
        }
    }
}

#[tokio::test]
async fn interrupted_batch_recovers_from_pinned_contents_without_restarting_worker() {
    let (test, owner) = Fixture::new();
    let merge = test.submit(&owner);
    let mut installed = Vec::new();
    assert!(test
        .workspace()
        .apply_with_progress(
            &merge,
            || {
                if fs::read(test.root.join("a")).unwrap() == b"new" {
                    return Err("interrupted after first file".into());
                }
                Ok(())
            },
            || Ok(()),
            |path| installed.push(path.to_owned()),
        )
        .is_err());
    assert_eq!(installed, ["a"]);
    assert_eq!(fs::read(test.root.join("a")).unwrap(), b"new");
    assert!(test.root.join("b").exists());
    assert_eq!(
        test.forge
            .storage
            .list_cas_references_for_owner("mission_merge", &merge.id().unwrap().to_hex())
            .unwrap()
            .len(),
        2
    );
    drop(owner);
    // Simulate a new host taking a lease and losing power before it can replay.
    test.forge
        .storage
        .acquire_mission_lease(&test.id, 1)
        .unwrap()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let peer = Arc::new(Forge::open(&test.forge.data_dir).unwrap());
    let runner = MissionRunner::new(Arc::new(TestHooks));
    runner
        .recover_on(&tokio::runtime::Handle::current(), &peer, false)
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while active_worker_count(&test.id) != 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    test.assert_result();
}

#[test]
fn all_files_installed_before_crash_only_require_acceptance() {
    let (test, owner) = Fixture::new();
    let merge = test.submit(&owner);
    assert!(test
        .workspace()
        .apply(
            &merge,
            || Ok(()),
            || Err::<(), _>("acceptance transaction failed".into())
        )
        .is_err());
    drop(owner);
    assert!(test
        .forge
        .storage
        .mission_recovery_ids(false)
        .unwrap()
        .contains(&test.id));
    let owner = MissionService::claim(&test.forge, &test.id)
        .unwrap()
        .unwrap();
    test.workspace()
        .apply(
            &merge,
            || panic!("an installed file was rewritten"),
            || owner.accept_merge(&merge),
        )
        .unwrap();
    test.assert_result();
}

#[test]
fn external_edit_pauses_entire_batch_and_resume_keeps_same_attempt() {
    let (test, owner) = Fixture::new();
    test.submit(&owner);
    fs::write(test.root.join("c"), "external").unwrap();
    assert!(finish_merge(&test.forge, &owner, &test.id, ATTEMPT).is_err());
    let state = MissionService::new(&test.forge).state(&test.id).unwrap();
    assert_eq!(state.status, "paused");
    assert!(state.attempts[0].pending_merge());
    assert_eq!(fs::read(test.root.join("a")).unwrap(), b"old");
    assert_eq!(fs::read(test.root.join("c")).unwrap(), b"external");
    fs::remove_file(test.root.join("c")).unwrap();
    test.edit(Command::Resume);
    let next = MissionService::claim(&test.forge, &test.id)
        .unwrap()
        .unwrap();
    assert!(finish_merge(&test.forge, &owner, &test.id, ATTEMPT).is_err());
    assert_eq!(fs::read(test.root.join("a")).unwrap(), b"old");
    finish_merge(&test.forge, &next, &test.id, ATTEMPT).unwrap();
    test.assert_result();
}

#[test]
fn cancellation_fences_pending_merge_and_releases_blobs() {
    let (test, owner) = Fixture::new();
    let merge = test.submit(&owner);
    let user = MissionService::new(&test.forge);
    assert!(user
        .execute(
            &test.id,
            Command::AcceptAttempt {
                attempt_id: ATTEMPT.into()
            },
            "user",
            None
        )
        .is_err());
    test.edit(Command::Cancel { reason: None });
    assert!(finish_merge(&test.forge, &owner, &test.id, ATTEMPT).is_err());
    assert!(owner.accept_merge(&merge).is_err());
    assert!(test
        .forge
        .storage
        .mission_merge(&test.id, ATTEMPT)
        .unwrap()
        .is_none());
    assert!(test
        .forge
        .storage
        .list_cas_references_for_owner("mission_merge", &merge.id().unwrap().to_hex())
        .unwrap()
        .is_empty());
    assert_eq!(fs::read(test.root.join("a")).unwrap(), b"old");
}

#[test]
fn missing_content_pauses_before_any_file_is_changed() {
    let (test, owner) = Fixture::new();
    let merge = test.submit(&owner);
    let blob = merge.workspace.files[2].after.unwrap().content.to_hex();
    fs::remove_file(
        test.forge
            .data_dir
            .join("objects/b3")
            .join(&blob[..2])
            .join(&blob[2..]),
    )
    .unwrap();
    assert!(finish_merge(&test.forge, &owner, &test.id, ATTEMPT).is_err());
    let state = MissionService::new(&test.forge).state(&test.id).unwrap();
    assert_eq!(state.status, "paused");
    assert!(state.attempts[0].pending_merge());
    assert_eq!(fs::read(test.root.join("a")).unwrap(), b"old");
    assert!(test.root.join("b").exists());
}

fn expect_paused_takeover(test: &Fixture, owner: MissionService) -> MissionState {
    drop(owner);
    test.forge
        .storage
        .acquire_mission_lease(&test.id, 1)
        .unwrap()
        .unwrap();
    std::thread::sleep(Duration::from_millis(5));
    assert!(MissionService::claim(&test.forge, &test.id)
        .unwrap()
        .is_none());
    let state = MissionService::new(&test.forge).state(&test.id).unwrap();
    assert_eq!(state.status, "paused");
    assert_eq!(state.attempts.len(), 1);
    assert_eq!(fs::read(test.root.join("a")).unwrap(), b"old");
    state
}

#[test]
fn legacy_written_submission_needs_confirmation_on_takeover() {
    let (test, owner) = Fixture::new();
    owner
        .execute(&test.id, submission(vec!["a".into()]), "runner", None)
        .unwrap();
    let state = expect_paused_takeover(&test, owner);
    assert_eq!(state.attempts[0].status, "aborted");
}

#[test]
fn interrupted_manual_merge_waits_for_resume_and_reuses_the_same_attempt() {
    for level in [0, 1] {
        let test = Fixture::queued(level);
        let owner = test.start_attempt(&test.forge);
        test.submit(&owner);
        let state = expect_paused_takeover(&test, owner);
        assert!(state.attempts[0].pending_merge());
        test.edit(Command::Resume);
        let next = MissionService::claim(&test.forge, &test.id)
            .unwrap()
            .unwrap();
        finish_merge(&test.forge, &next, &test.id, ATTEMPT).unwrap();
        test.assert_result();
    }
}
