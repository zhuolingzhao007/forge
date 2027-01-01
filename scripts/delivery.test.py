#!/usr/bin/env python3
"""Delivery regression tests using temporary Git repositories and a controlled GitHub API."""

import copy
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("delivery", Path(__file__).with_name("delivery.py"))
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


class DeliveryTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name).resolve()
        self.root = self.folder / "task"
        self.root.mkdir()
        self.origin = self.folder / "origin.git"
        mod.run(["git", "init", "--bare", "--initial-branch=master", str(self.origin)], self.folder)
        self.git("init", "--initial-branch=master")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.invalid")
        self.git("config", "core.hooksPath", "/dev/null")
        self.write("README.md", "Initial documentation\n")
        self.write(".gitignore", "ignored.txt\n")
        self.write("crates/forge-domain/src/lib.rs", "pub struct Example;\n")
        self.write("scripts/check-arch.py", "print('Architecture fixture passed')\n")
        self.write("scripts/agent-test.sh", "printf 'scope %s\\n' \"$*\"\n")
        shutil.copy(Path(__file__).with_name("ci-affected.py"), self.root / "scripts/ci-affected.py")
        self.commit()
        self.git("remote", "add", "origin", str(self.origin))
        self.git("push", "origin", "master")
        self.git("switch", "-c", "feat/delivery")
        self.delivery = mod.Delivery(self.root)
        self.delivery.directory.mkdir()
        self.delivery.state = {
            "version": 1, "root": str(self.root), "branch": "feat/delivery",
            "repository": "fixture/forge", "pr": 7,
            "authorization": {"merge": False, "cleanup": False},
        }
        self.head = self.git("rev-parse", "HEAD")
        self.pr = {
            "number": 7, "state": "OPEN", "url": "https://example.invalid/pull/7",
            "headRefName": "feat/delivery", "headRefOid": self.head, "baseRefName": "master",
            "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN",
            "isCrossRepository": False, "mergeCommit": {"oid": self.head},
        }
        self.runs = [{
            "id": 100, "run_attempt": 1, "head_sha": self.head, "head_branch": "feat/delivery",
            "status": "completed", "conclusion": "success", "html_url": "https://example.invalid/run/100",
        }]
        self.gates = [{"name": "CI gate", "conclusion": "success"}]
        self.comparison = "ahead"
        self.delivery.read_pr = mock.Mock(side_effect=lambda _number=None: copy.deepcopy(self.pr))
        self.delivery.api = mock.Mock(side_effect=self.api)
        self.delivery.failed_logs = mock.Mock()

    def git(self, *args, cwd=None):
        return mod.run(["git", *args], cwd or self.root).stdout.strip()

    def write(self, name, content):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        return path

    def commit(self):
        self.git("add", ".")
        self.git("commit", "-qm", "fixture change")

    def api(self, suffix, *_args):
        if suffix.startswith("actions/workflows/"):
            return {"workflow_runs": copy.deepcopy(self.runs)}
        if suffix.startswith("actions/runs/"):
            return [{"jobs": copy.deepcopy(self.gates)}]
        if suffix.startswith("commits/"):
            return {"sha": self.git("rev-parse", "origin/master")}
        if suffix.startswith("compare/"):
            return {"status": self.comparison}
        if suffix.startswith("git/matching-refs/"):
            return []
        self.fail(suffix)

    def test_local_validation_remains_valid_after_committing_the_same_source(self):
        self.write("README.md", "Updated documentation\n")
        state = self.delivery.verify()
        self.assertEqual(state["validation"]["scopes"], [])
        self.commit()
        self.delivery.require_validation()
        self.assertFalse((self.root / "scripts/__pycache__").exists())

    def test_new_scripts_select_all_affected_scopes_and_keep_logs(self):
        self.write("scripts/new.py", "print('new')\n")
        validation = self.delivery.verify()["validation"]
        self.assertEqual(validation["scopes"], ["scripts", "runtime", "rust", "ui"])
        self.assertTrue(all(Path(log).is_file() for log in validation["logs"]))

    def test_a_cross_directory_rename_includes_the_removed_source_scope(self):
        (self.root / "docs").mkdir()
        self.git("mv", "crates/forge-domain/src/lib.rs", "docs/example.md")
        scopes = self.delivery.verify()["validation"]["scopes"]
        self.assertEqual(scopes, ["rust", "ui"])

    def test_failed_checks_invalidate_earlier_validation_and_preserve_the_log(self):
        self.delivery.verify()
        self.write("scripts/agent-test.sh", "echo regression failure\nexit 9\n")
        with self.assertRaisesRegex(mod.DeliveryError, r"failed \(9\)"):
            self.delivery.verify()
        state = json.loads(self.delivery.path.read_text())
        self.assertEqual(state["status"], "local_failed")
        self.assertIsNone(state["validation"])
        self.assertIn("regression failure", Path(state["failed_log"]).read_text())

    def test_edits_during_verification_invalidate_the_result(self):
        def edit_source(_command, _name):
            self.write("README.md", "Changed during checks\n")
            return "fixture.log"
        with mock.patch.object(self.delivery, "logged", side_effect=edit_source):
            with self.assertRaisesRegex(mod.DeliveryError, "Source changed"):
                self.delivery.verify()
        self.assertIsNone(json.loads(self.delivery.path.read_text())["validation"])

    def test_edits_after_validation_block_publication(self):
        self.delivery.verify()
        self.write("README.md", "Changed after checks\n")
        self.commit()
        body = self.folder / "body.md"
        body.write_text("PR description")
        self.delivery.gh = mock.Mock(side_effect=AssertionError("GitHub must not be called"))
        with self.assertRaisesRegex(mod.DeliveryError, "no successful local validation"):
            self.delivery.publish("fixture", body)

    def test_ignored_build_outputs_do_not_invalidate_source(self):
        self.delivery.verify()
        self.write("ignored.txt", "generated output")
        self.delivery.require_validation()

    def test_new_base_commit_requires_sync_before_tests(self):
        self.git("switch", "master")
        self.write("upstream.md", "new upstream\n")
        self.commit()
        self.git("push", "origin", "master")
        self.git("switch", "feat/delivery")
        with mock.patch.object(self.delivery, "logged") as logged:
            with self.assertRaisesRegex(mod.DeliveryError, "Sync origin/master"):
                self.delivery.verify()
            logged.assert_not_called()

    def test_base_changes_after_validation_require_revalidation(self):
        self.delivery.verify()
        self.git("switch", "master")
        self.write("upstream.md", "new upstream\n")
        self.commit()
        self.git("push", "origin", "master")
        self.git("switch", "feat/delivery")
        with self.assertRaisesRegex(mod.DeliveryError, "base branch changed"):
            self.delivery.require_validation()

    def test_master_cannot_be_validated_as_a_task(self):
        self.git("switch", "master")
        with mod.Delivery(self.root).locked() as _lock:
            with self.assertRaisesRegex(mod.DeliveryError, "feature branch"):
                mod.Delivery(self.root).require_task_worktree()

    def test_checkpoint_survives_recreation_and_excludes_concurrent_writers(self):
        with self.delivery.locked():
            self.delivery.state.update(pr=7, status="pending")
            self.delivery.save()
            with self.assertRaisesRegex(mod.DeliveryError, "Another delivery"):
                with mod.Delivery(self.root).locked():
                    self.fail("Concurrent command obtained the lock")
        recovered = mod.Delivery(self.root)
        with recovered.locked(7):
            self.assertEqual(recovered.state["status"], "pending")
            self.assertFalse(recovered.state["authorization"]["merge"])

    def test_repeated_publish_reuses_the_existing_pull_request(self):
        self.write("README.md", "Ready for review\n")
        self.delivery.verify()
        self.commit()
        self.pr["headRefOid"] = self.git("rev-parse", "HEAD")
        body = self.folder / "body with spaces.md"
        body.write_text("Review this change\n")
        created = []
        original_run = mod.run

        def run(args, cwd, **kwargs):
            if args[:3] == ["gh", "pr", "create"]:
                created.append(args)
                return subprocess.CompletedProcess(args, 0, "", "")
            return original_run(args, cwd, **kwargs)

        def gh(*args):
            if args[:2] == ("repo", "view"):
                return {"nameWithOwner": "fixture/forge"}
            self.assertEqual(args[:2], ("pr", "list"))
            return [{"number": 7}] if created else []

        self.delivery.gh = gh
        with mock.patch.object(mod, "run", side_effect=run):
            self.delivery.publish("fixture title", body)
            self.delivery.publish("fixture title", body)
        self.assertEqual(len(created), 1)
        self.assertIn(str(body), created[0])
        self.assertEqual(self.git("rev-parse", "--abbrev-ref", "@{upstream}"), "origin/feat/delivery")

    def test_other_heads_and_other_branches_never_supply_a_green_gate(self):
        for changes in ({"head_sha": "0" * 40}, {"head_branch": "feat/other"}):
            with self.subTest(changes=changes):
                self.runs[0].update(head_sha=self.head, head_branch="feat/delivery")
                self.runs[0].update(changes)
                self.assertEqual(self.delivery.refresh()["status"], "pending")

    def test_a_new_running_workflow_supersedes_an_older_success(self):
        self.runs.append(dict(self.runs[0], id=101, status="in_progress", conclusion=None))
        state = self.delivery.refresh()
        self.assertEqual(state["status"], "pending")
        self.assertEqual(state["ci"]["id"], 101)

    def test_only_the_current_attempts_successful_gate_is_accepted(self):
        self.runs[0]["run_attempt"] = 2
        self.gates[0]["conclusion"] = "failure"
        self.assertEqual(self.delivery.refresh()["status"], "ci_failed")
        paths = [call.args[0] for call in self.delivery.api.call_args_list]
        self.assertTrue(any("/attempts/2/jobs" in path for path in paths))
        self.delivery.failed_logs.assert_called_once()

    def test_unsuccessful_workflows_and_missing_or_duplicate_gates_block_merge(self):
        for conclusion in ("failure", "cancelled", "skipped", "timed_out", None):
            with self.subTest(conclusion=conclusion):
                self.runs[0]["conclusion"] = conclusion
                self.assertEqual(self.delivery.refresh()["status"], "ci_failed")
        self.runs[0]["conclusion"] = "success"
        for gates in ([], self.gates * 2):
            with self.subTest(gates=gates):
                self.gates = gates
                self.assertEqual(self.delivery.refresh()["status"], "ci_failed")

    def test_green_ci_requires_a_synchronized_mergeable_branch(self):
        self.assertEqual(self.delivery.refresh()["status"], "ready")
        self.comparison = "diverged"
        self.assertEqual(self.delivery.refresh()["status"], "needs_sync")
        self.comparison = "ahead"
        self.pr["mergeStateStatus"] = "BLOCKED"
        self.assertEqual(self.delivery.refresh()["status"], "blocked")

    def test_github_mergeability_still_being_computed_keeps_watching(self):
        self.pr["mergeable"] = "UNKNOWN"
        self.pr["mergeStateStatus"] = "UNKNOWN"
        self.assertEqual(self.delivery.refresh()["status"], "pending")

    def test_status_before_tracking_returns_the_local_checkpoint(self):
        with mod.Delivery(self.root).locked():
            fresh = mod.Delivery(self.root)
            fresh.state = {"status": "untracked"}
            self.assertEqual(fresh.refresh()["status"], "untracked")

    def test_test_runner_serializes_worktrees_and_preserves_an_aged_live_lock(self):
        shutil.copy(Path(__file__).with_name("agent-test.sh"), self.root / "scripts/agent-test.sh")
        self.write("scripts/agent-test.conf", "hold|mkdir active && sleep 1 && rmdir active\n")
        self.commit()
        linked = self.folder / "linked"
        self.git("worktree", "add", "-b", "feat/linked", str(linked))
        environment = dict(os.environ, AGENT_TEST_NO_SCCACHE="1")
        environment.pop("AGENT_TEST_LOCK", None)
        environment.pop("AGENT_TEST_NO_LOCK", None)
        environment.pop("AGENT_TEST_CONF", None)
        command = ["bash", "scripts/agent-test.sh", "--force", "run", "hold"]
        first = subprocess.Popen(command, cwd=self.root, env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.addCleanup(lambda: first.poll() is None and first.kill())
        deadline = time.monotonic() + 5
        while not (self.root / "active").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertTrue((self.root / "active").exists())
        lock = self.delivery.common / "forge-agent-test.lock"
        os.utime(lock, (time.time() - 3600, time.time() - 3600))
        second = subprocess.run(command, cwd=linked, env=environment, capture_output=True, text=True, timeout=10)
        output, _ = first.communicate(timeout=5)
        self.assertEqual(first.returncode, 0, output)
        self.assertEqual(second.returncode, 0, second.stdout + second.stderr)
        self.assertIn("等待 agent-test 锁", second.stderr)
        self.assertNotIn("回收陈锁", second.stderr)

    def test_head_change_during_refresh_discards_the_old_gate(self):
        latest = dict(self.pr, headRefOid="1" * 40)
        self.delivery.read_pr.side_effect = [copy.deepcopy(self.pr), latest]
        state = self.delivery.refresh()
        self.assertEqual(state["status"], "pending")
        self.assertIsNone(state["ci"])

    def test_merge_and_cleanup_require_recorded_task_authorization(self):
        for action in (self.delivery.merge, self.delivery.cleanup):
            with self.assertRaisesRegex(mod.DeliveryError, "authorization"):
                action()
        self.delivery.api.assert_not_called()

    def test_merge_matches_the_validated_head(self):
        self.delivery.verify()
        self.delivery.state["authorization"]["merge"] = True
        self.delivery.refresh = mock.Mock(side_effect=[dict(self.delivery.state, status="ready", head=self.head), {"status": "merged"}])
        original_run = mod.run
        commands = []

        def run(args, cwd, **kwargs):
            if args[:3] == ["gh", "pr", "merge"]:
                commands.append(args)
                return subprocess.CompletedProcess(args, 0, "", "")
            return original_run(args, cwd, **kwargs)

        self.delivery.state["head"] = self.head
        with mock.patch.object(mod, "run", side_effect=run):
            self.assertEqual(self.delivery.merge()["status"], "merged")
        self.assertEqual(commands[0][-2:], ["--match-head-commit", self.head])
        self.assertNotIn("--admin", commands[0])

    def test_cleanup_preserves_main_worktree_and_rejects_unmerged_tasks(self):
        self.delivery.state["authorization"]["cleanup"] = True
        with self.assertRaisesRegex(mod.DeliveryError, "merged PR"):
            self.delivery.cleanup()
        self.pr["state"] = "MERGED"
        with self.assertRaisesRegex(mod.DeliveryError, "another worktree"):
            self.delivery.cleanup()

    def test_cleanup_is_resumable_and_removes_only_the_merged_worktree(self):
        self.write("README.md", "Merged task\n")
        self.commit()
        head = self.git("rev-parse", "HEAD")
        keeper = self.root
        target = self.folder / "feature-worktree"
        self.git("switch", "master")
        self.git("worktree", "add", str(target), "feat/delivery")
        self.git("merge", "--no-ff", "--no-edit", "feat/delivery")
        self.git("push", "origin", "master")
        cleaner = mod.Delivery(keeper)
        cleaner.path = self.delivery.path
        cleaner.state = copy.deepcopy(self.delivery.state)
        cleaner.state["root"] = str(target)
        cleaner.state["authorization"]["cleanup"] = True
        merged_pr = dict(self.pr, state="MERGED", headRefOid=head, mergeCommit={"oid": self.git("rev-parse", "HEAD", cwd=keeper)})
        cleaner.read_pr = lambda: merged_pr
        cleaner.api = lambda *_args: []
        original_run = mod.run

        def run(args, cwd, **kwargs):
            if args[0] == "lsof":
                return subprocess.CompletedProcess(args, 0, "", "")
            return original_run(args, cwd, **kwargs)

        (target / "uncommitted.txt").write_text("Keep this work\n")
        with mock.patch.object(mod, "run", side_effect=run):
            with self.assertRaisesRegex(mod.DeliveryError, "uncommitted or untracked"):
                cleaner.cleanup()
            (target / "uncommitted.txt").unlink()
            self.git("switch", "-c", "feat/other", cwd=target)
            with self.assertRaisesRegex(mod.DeliveryError, "changed its branch or HEAD"):
                cleaner.cleanup()
            self.assertTrue(target.is_dir())
            self.git("switch", "feat/delivery", cwd=target)
            self.assertEqual(cleaner.cleanup()["status"], "cleaned")
            self.assertEqual(cleaner.cleanup()["status"], "cleaned")
        self.assertTrue(keeper.is_dir())
        self.assertFalse(target.exists())


if __name__ == "__main__":
    unittest.main()
