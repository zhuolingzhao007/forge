#!/usr/bin/env python3
"""Validate, publish and resume one Forge pull request using Git and gh."""

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import fcntl
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote

sys.dont_write_bytecode = True


class DeliveryError(Exception):
    pass


def run(args, cwd, *, check=True):
    result = subprocess.run(args, cwd=cwd, capture_output=True, text=True)
    if check and result.returncode:
        raise DeliveryError(result.stderr.strip() or result.stdout.strip() or str(args))
    return result


def now():
    return datetime.now(timezone.utc).isoformat()


class Delivery:
    def __init__(self, cwd):
        self.root = Path(run(["git", "rev-parse", "--show-toplevel"], cwd).stdout.strip()).resolve()
        self.common = Path(self.git("rev-parse", "--path-format=absolute", "--git-common-dir")).resolve()
        self.directory = self.common / "forge-delivery"
        self.branch = self.git("branch", "--show-current")
        self.path = self.directory / (quote(self.branch, safe="") + ".json")
        self.state = {}

    def git(self, *args, check=True):
        return run(["git", *args], self.root, check=check).stdout.strip()

    def gh(self, *args):
        return json.loads(run(["gh", *args], self.root).stdout)

    def api(self, suffix, *args):
        return self.gh("api", f"repos/{self.state['repository']}/{suffix}", *args)

    @contextmanager
    def locked(self, pr=None):
        self.directory.mkdir(parents=True, exist_ok=True)
        if pr is not None:
            matches = [p for p in self.directory.glob("*.json")
                       if json.loads(p.read_text()).get("pr") == pr]
            if len(matches) != 1:
                raise DeliveryError(f"Expected one tracked task for PR #{pr}, found {len(matches)}")
            self.path = matches[0]
        with self.path.with_suffix(".lock").open("a") as handle:
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise DeliveryError("Another delivery command is using this task") from error
            self.state = json.loads(self.path.read_text()) if self.path.exists() else {
                "version": 1, "root": str(self.root), "branch": self.branch,
                "status": "untracked",
                "authorization": {"merge": False, "cleanup": False},
            }
            yield

    def save(self):
        self.state["updated_at"] = now()
        with tempfile.NamedTemporaryFile(mode="w", dir=self.directory, delete=False) as handle:
            json.dump(self.state, handle, ensure_ascii=False, indent=2)
            handle.write("\n")
        os.replace(handle.name, self.path)

    def require_task_worktree(self):
        if not self.branch or self.branch in ("master", "main"):
            raise DeliveryError("Use a checked-out feature branch")
        if self.state["root"] != str(self.root) or self.state["branch"] != self.branch:
            raise DeliveryError("Run this command in the tracked task's worktree")

    def fingerprint(self):
        paths = run(["git", "ls-files", "-co", "--exclude-standard", "-z"], self.root).stdout
        digest = hashlib.sha256()
        for name in sorted(set(paths.split("\0")) - {""}):
            path = self.root / name
            digest.update(os.fsencode(name) + b"\0")
            if path.is_symlink():
                content = b"symlink:" + os.fsencode(os.readlink(path))
            elif path.is_file():
                content = str(path.stat().st_mode & 0o111).encode() + b":" + path.read_bytes()
            elif not path.exists():
                content = b"deleted"
            else:
                raise DeliveryError(f"Unsupported source entry: {name}")
            digest.update(hashlib.sha256(content).digest())
        return digest.hexdigest()

    def logged(self, command, name):
        folder = self.directory / "logs" / self.path.stem
        folder.mkdir(parents=True, exist_ok=True)
        log = folder / f"{time.time_ns()}-{name}.log"
        print(f"Running {name}, log {log}", file=sys.stderr, flush=True)
        env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
        with log.open("w") as output:
            result = subprocess.run(command, cwd=self.root, env=env, stdout=output, stderr=subprocess.STDOUT)
        if result.returncode:
            self.state.update(status="local_failed", failed_log=str(log), validation=None)
            self.save()
            raise DeliveryError(f"{name} failed ({result.returncode}). See {log}")
        return str(log)

    def verify(self):
        self.require_task_worktree()
        self.git("fetch", "origin", "master")
        base = self.git("rev-parse", "origin/master")
        if run(["git", "merge-base", "--is-ancestor", base, "HEAD"], self.root, check=False).returncode:
            raise DeliveryError("Sync origin/master into the task branch before local validation")
        source = self.fingerprint()
        self.state.update(validation=None, status="validating")
        self.state.pop("failed_log", None)
        self.state.pop("log_error", None)
        self.save()
        paths = run(["git", "diff", "--no-renames", "--name-only", "-z", base], self.root).stdout.split("\0")
        paths += run(["git", "ls-files", "--others", "--exclude-standard", "-z"], self.root).stdout.split("\0")
        spec = importlib.util.spec_from_file_location("ci_affected", self.root / "scripts/ci-affected.py")
        affected = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(affected)
        scopes = sorted(affected.select_jobs([p for p in paths if p]))
        if any(p.startswith(("scripts/", ".omp/")) for p in paths):
            scopes.insert(0, "scripts")
        try:
            logs = [self.logged(["git", "diff", "--check"], "diff"),
                    self.logged(["git", "diff", "--cached", "--check"], "staged-diff"),
                    self.logged([sys.executable, "scripts/check-arch.py"], "architecture")]
            for scope in scopes:
                logs.append(self.logged(["bash", "scripts/agent-test.sh", "--force", "run", scope], scope))
            if self.fingerprint() != source:
                raise DeliveryError("Source changed during validation. Run verify again")
        except (DeliveryError, OSError, KeyboardInterrupt):
            self.state.update(status="local_failed", validation=None)
            self.save()
            raise
        self.state.update(status="validated", validation={
            "fingerprint": source, "base_sha": base, "scopes": scopes, "logs": logs, "at": now(),
        })
        self.save()
        return self.state

    def require_validation(self):
        validation = self.state.get("validation")
        if not validation or validation["fingerprint"] != self.fingerprint():
            raise DeliveryError("Current source has no successful local validation. Run verify")
        self.git("fetch", "origin", "master")
        if validation["base_sha"] != self.git("rev-parse", "origin/master"):
            raise DeliveryError("The base branch changed. Sync the task branch and run verify")
        if run(["git", "merge-base", "--is-ancestor", "origin/master", "HEAD"], self.root, check=False).returncode:
            raise DeliveryError("Sync origin/master into the task branch and run verify")

    def read_pr(self, number=None):
        return self.gh("pr", "view", str(number or self.state["pr"]),
                       "--repo", self.state["repository"], "--json",
                       "number,url,state,headRefOid,headRefName,baseRefName,mergeable,mergeStateStatus,"
                       "statusCheckRollup,mergeCommit,isCrossRepository")

    def track(self, pr, merge=False, cleanup=False):
        self.require_task_worktree()
        self.state["repository"] = self.gh("repo", "view", "--json", "nameWithOwner")["nameWithOwner"]
        remote = self.read_pr(pr)
        if remote["isCrossRepository"] or remote["headRefName"] != self.branch or remote["baseRefName"] != "master":
            raise DeliveryError("The PR must use this repository's task branch and master base")
        if self.state.get("pr") not in (None, pr):
            raise DeliveryError("This task already tracks another PR")
        self.state.update(pr=pr, url=remote["url"], head=remote["headRefOid"], status="tracking")
        self.state["authorization"]["merge"] |= merge
        self.state["authorization"]["cleanup"] |= cleanup
        self.save()
        return self.state

    def publish(self, title, body_file):
        self.require_task_worktree()
        body = Path(body_file).resolve()
        if not body.is_file():
            raise DeliveryError(f"PR body file does not exist: {body}")
        if self.git("status", "--porcelain"):
            raise DeliveryError("Commit the task changes before publishing")
        head = self.git("rev-parse", "HEAD")
        self.require_validation()
        self.state["repository"] = self.gh("repo", "view", "--json", "nameWithOwner")["nameWithOwner"]
        self.save()
        self.git("push", "origin", f"{head}:refs/heads/{self.branch}")
        self.git("branch", "--set-upstream-to", "origin/" + self.branch)
        prs = self.gh("pr", "list", "--repo", self.state["repository"], "--head", self.branch,
                      "--base", "master", "--state", "open", "--json", "number")
        if not prs:
            run(["gh", "pr", "create", "--repo", self.state["repository"], "--base", "master",
                 "--head", self.branch, "--title", title, "--body-file", str(body)], self.root)
            prs = self.gh("pr", "list", "--repo", self.state["repository"], "--head", self.branch,
                          "--base", "master", "--state", "open", "--json", "number")
        if len(prs) != 1:
            raise DeliveryError("Expected one open PR for this branch")
        return self.track(prs[0]["number"])

    def failed_logs(self, ci):
        folder = self.directory / "logs" / self.path.stem
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / f"ci-{ci['id']}-{ci['run_attempt']}.log"
        if not path.exists():
            result = run(["gh", "run", "view", str(ci["id"]), "--repo", self.state["repository"],
                          "--attempt", str(ci["run_attempt"]), "--log-failed"], self.root, check=False)
            if result.returncode:
                self.state["log_error"] = result.stderr.strip()
                return
            path.write_text(result.stdout)
        self.state["failed_log"] = str(path)

    def refresh(self):
        if "pr" not in self.state:
            return self.state
        pr = self.read_pr()
        if pr["headRefName"] != self.state["branch"] or pr["isCrossRepository"] or pr["baseRefName"] != "master":
            raise DeliveryError("The tracked PR changed its repository or branch")
        self.state.update(head=pr["headRefOid"], pr_state=pr["state"], status="pending")
        self.state.pop("failed_log", None)
        self.state.pop("log_error", None)
        self.state.pop("ci", None)
        if pr["state"] != "OPEN":
            self.state["status"] = pr["state"].lower()
            self.save()
            return self.state
        runs = self.api("actions/workflows/ci.yml/runs?event=pull_request&head_sha=" + pr["headRefOid"] + "&per_page=100")["workflow_runs"]
        runs = [ci for ci in runs if ci["head_sha"] == pr["headRefOid"]
                and ci["head_branch"] == self.state["branch"]]
        if not runs:
            self.save()
            return self.state
        ci = max(runs, key=lambda item: item["id"])
        self.state["ci"] = {"id": ci["id"], "attempt": ci["run_attempt"],
                            "head": ci["head_sha"], "status": ci["status"], "url": ci["html_url"]}
        if ci["status"] == "completed":
            pages = self.api(f"actions/runs/{ci['id']}/attempts/{ci['run_attempt']}/jobs?per_page=100", "--paginate", "--slurp")
            gates = [job for page in pages for job in page["jobs"] if job["name"] == "CI gate"]
            if ci["conclusion"] != "success" or len(gates) != 1 or gates[0]["conclusion"] != "success":
                self.state["status"] = "ci_failed"
                self.failed_logs(ci)
            else:
                base = self.api("commits/" + quote(pr["baseRefName"], safe=""))["sha"]
                comparison = self.api(f"compare/{base}...{pr['headRefOid']}")
                self.state["base_sha"] = base
                if comparison["status"] not in ("ahead", "identical") or pr["mergeable"] == "CONFLICTING":
                    self.state["status"] = "needs_sync"
                elif pr["mergeable"] == "UNKNOWN" or pr["mergeStateStatus"] == "UNKNOWN":
                    self.state["status"] = "pending"
                elif pr["mergeable"] == "MERGEABLE" and pr["mergeStateStatus"] == "CLEAN":
                    self.state["status"] = "ready"
                else:
                    self.state["status"] = "blocked"
        latest = self.read_pr()
        if latest["headRefOid"] != pr["headRefOid"] or latest["state"] != pr["state"]:
            self.state.update(head=latest["headRefOid"], status="pending", ci=None)
            self.state.pop("failed_log", None)
        self.save()
        return self.state

    def merge(self):
        if not self.state["authorization"]["merge"]:
            raise DeliveryError("This task has no merge authorization. Record the user's authorization with track --merge")
        self.require_task_worktree()
        state = self.refresh()
        if state["status"] == "merged":
            return state
        if state["status"] != "ready":
            raise DeliveryError(f"PR is {state['status']}, merge requires a synchronized branch and successful current CI gate")
        self.require_validation()
        if self.git("status", "--porcelain") or self.git("rev-parse", "HEAD") != self.state["head"]:
            raise DeliveryError("Local branch and remote PR must match the validated source")
        run(["gh", "pr", "merge", str(self.state["pr"]), "--repo", self.state["repository"],
             "--merge", "--match-head-commit", self.state["head"]], self.root)
        return self.refresh()

    def cleanup(self):
        if not self.state["authorization"]["cleanup"]:
            raise DeliveryError("This task has no cleanup authorization. Record the user's authorization with track --cleanup")
        pr = self.read_pr()
        if pr["state"] != "MERGED":
            raise DeliveryError("Cleanup requires a merged PR")
        target = Path(self.state["root"]).resolve()
        if target == self.common.parent or target == self.root:
            raise DeliveryError("Run cleanup from another worktree, keeping the main worktree")
        self.git("fetch", "origin", "master")
        if run(["git", "merge-base", "--is-ancestor", pr["mergeCommit"]["oid"], "origin/master"], self.root, check=False).returncode:
            raise DeliveryError("The merged commit is absent from origin/master")
        ref = "refs/heads/" + self.state["branch"]
        local = run(["git", "rev-parse", "--verify", ref], self.root, check=False)
        if local.returncode == 0 and local.stdout.strip() != pr["headRefOid"]:
            raise DeliveryError("The local branch has changed since the merged PR")
        refs = self.api("git/matching-refs/heads/" + quote(self.state["branch"], safe=""))
        remote = next((item for item in refs if item["ref"] == ref), None)
        if remote and remote["object"]["sha"] != pr["headRefOid"]:
            raise DeliveryError("The remote branch has changed since the merged PR")
        worktrees = self.git("worktree", "list", "--porcelain")
        if f"worktree {target}\n" in worktrees + "\n":
            branch = run(["git", "branch", "--show-current"], target).stdout.strip()
            head = run(["git", "rev-parse", "HEAD"], target).stdout.strip()
            if branch != self.state["branch"] or head != pr["headRefOid"]:
                raise DeliveryError("The task worktree changed its branch or HEAD")
            dirty = run(["git", "status", "--porcelain"], target).stdout
            if dirty:
                raise DeliveryError("The task worktree has uncommitted or untracked files")
            processes = run(["lsof", "-n", "-P", "-d", "cwd", "-Fpn"], self.root, check=False)
            if processes.returncode not in (0, 1):
                raise DeliveryError("Cannot inspect processes before worktree cleanup")
            locations = [line[1:] for line in processes.stdout.splitlines() if line.startswith("n/")]
            if any(Path(location).resolve().is_relative_to(target) for location in locations):
                raise DeliveryError("Processes are still using the task worktree")
            self.git("worktree", "remove", str(target))
        if local.returncode == 0:
            self.git("branch", "-d", self.state["branch"])
        if remote:
            self.git("push", "--force-with-lease=" + ref + ":" + pr["headRefOid"], "origin", ":" + ref)
        self.state.update(status="cleaned")
        self.save()
        return self.state

    def watch(self, seconds):
        deadline = time.monotonic() + seconds
        while True:
            state = self.refresh()
            if state["status"] == "ready" and state["authorization"]["merge"]:
                state = self.merge()
            if state["status"] != "pending" or time.monotonic() >= deadline:
                return state
            time.sleep(min(30, max(0, deadline - time.monotonic())))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("verify", help="Run static gates and affected local test scopes")
    publish = commands.add_parser("publish", help="Push validated code and create or reuse its PR")
    publish.add_argument("--title", required=True)
    publish.add_argument("--body-file", required=True)
    track = commands.add_parser("track", help="Track an existing PR and task-scoped user authorization")
    track.add_argument("--pr", type=int, required=True)
    track.add_argument("--merge", action="store_true")
    track.add_argument("--cleanup", action="store_true")
    for name in ("status", "watch", "merge", "cleanup"):
        command = commands.add_parser(name)
        command.add_argument("--pr", type=int)
        if name == "watch":
            command.add_argument("--seconds", type=int, default=55, choices=range(1, 61), metavar="1..60")
    args = parser.parse_args()
    try:
        delivery = Delivery(Path.cwd())
        lookup_pr = getattr(args, "pr", None) if args.command != "track" else None
        with delivery.locked(lookup_pr):
            if args.command == "track":
                result = delivery.track(args.pr, args.merge, args.cleanup)
            elif args.command == "publish":
                result = delivery.publish(args.title, args.body_file)
            elif args.command == "watch":
                result = delivery.watch(args.seconds)
            elif args.command == "status":
                result = delivery.refresh()
            else:
                result = getattr(delivery, args.command)()
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return 1 if result.get("status") in ("ci_failed", "local_failed", "needs_sync", "blocked") else 0
    except (DeliveryError, OSError, ValueError, KeyError) as error:
        print(json.dumps({"error": str(error)}, ensure_ascii=False))
        return 2
    except KeyboardInterrupt:
        print(json.dumps({"error": "Delivery interrupted. Resume with verify or watch"}))
        return 130


if __name__ == "__main__":
    sys.exit(main())
