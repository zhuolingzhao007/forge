#!/usr/bin/env python3
"""Unit and integration tests for scripts/ci-affected.py (stdlib only, runs in <1s)."""

import importlib.util
import os
import pathlib
import sys
import subprocess
import tempfile
import unittest

sys.dont_write_bytecode = True

SCRIPT = pathlib.Path(__file__).resolve().with_name("ci-affected.py")
spec = importlib.util.spec_from_file_location("ci_affected", SCRIPT)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

ALL = {"rust": "true", "runtime": "true", "ui": "true"}
NONE = {"rust": "false", "runtime": "false", "ui": "false"}


def flags(*jobs: str) -> dict[str, str]:
    return {j: ("true" if j in jobs else "false") for j in mod.JOBS}


class SelectJobsTests(unittest.TestCase):
    def test_pure_markdown_docs(self):
        self.assertEqual(mod.select_jobs(["README.md", "CONTRIBUTING.md", "docs/guide.md"]), set())

    def test_doc_images_under_assets(self):
        self.assertEqual(mod.select_jobs(["README.md", ".github/assets/forge-workbench-en.png", "docs/a.jpg"]), set())

    def test_github_markdown_is_conservative(self):
        self.assertEqual(mod.select_jobs([".github/pull_request_template.md"]), set(mod.JOBS))

    def test_frontend_tsx_only_runs_ui(self):
        self.assertEqual(mod.select_jobs(["apps/desktop/ui/src/components/Composer.tsx", "apps/desktop/ui/theme.json"]), {"ui"})

    def test_native_bridge_rust_runs_ui_only(self):
        self.assertEqual(mod.select_jobs(["apps/desktop/ui/ext/ui-native/src/lib.rs"]), {"ui"})

    def test_crate_change_runs_rust_and_ui_not_pi(self):
        # ext/ui-native path-depends on forge-store, so UI native bridge must also build/test it.
        self.assertEqual(mod.select_jobs(["crates/forge-store/src/projects.rs"]), {"rust", "ui"})

    def test_shared_protocol_runs_all_three(self):
        self.assertEqual(mod.select_jobs(["crates/forge-protocol/src/desktop.rs"]), set(mod.JOBS))

    def test_pi_change_runs_runtime_and_rust(self):
        self.assertEqual(mod.select_jobs(["runtime/pi/src/main.ts"]), {"runtime", "rust"})

    def test_migrations_and_cargo_lock(self):
        self.assertEqual(mod.select_jobs(["migrations/0040_x.sql"]), {"rust", "ui"})
        self.assertEqual(mod.select_jobs(["Cargo.lock"]), {"rust", "ui"})

    def test_workflow_and_unknown_files_run_all(self):
        self.assertEqual(mod.select_jobs([".github/workflows/ci.yml"]), set(mod.JOBS))
        self.assertEqual(mod.select_jobs(["scripts/ci-affected.py"]), set(mod.JOBS))
        self.assertEqual(mod.select_jobs(["benchmarks/new.json"]), set(mod.JOBS))

    def test_mixed_docs_and_frontend_only_runs_ui(self):
        self.assertEqual(mod.select_jobs(["README.md", "apps/desktop/ui/src/App.tsx"]), {"ui"})


class EventAndGitIntegrationTests(unittest.TestCase):
    def run_cli(self, cwd: str, env_extra: dict[str, str]) -> dict[str, str]:
        with tempfile.NamedTemporaryFile("w+", delete=False) as fh:
            out_path = fh.name
        try:
            env = dict(os.environ, GITHUB_OUTPUT=out_path, **env_extra)
            subprocess.run(["python3", str(SCRIPT)], cwd=cwd, env=env, check=True, capture_output=True)
            result = {}
            for line in pathlib.Path(out_path).read_text().splitlines():
                k, v = line.split("=", 1)
                result[k] = v
            return result
        finally:
            os.unlink(out_path)

    def test_non_pr_events_always_full(self):
        for event in ("push", "schedule", "merge_group", "workflow_dispatch"):
            self.assertEqual(mod.compute(event, "a", "b")[0], ALL)

    def test_pr_behind_master_with_only_docs_skips_tests(self):
        with tempfile.TemporaryDirectory() as d:
            run = lambda *a: subprocess.run(a, cwd=d, check=True, capture_output=True, text=True).stdout.strip()
            run("git", "init", "-q", "-b", "master")
            pathlib.Path(d, "crates_dummy.rs").write_text("v1")
            run("git", "add", "-A")
            run("git", "-c", "user.email=a@b", "-c", "user.name=a", "commit", "-qm", "init")
            run("git", "checkout", "-qb", "docs")
            pathlib.Path(d, "README.md").write_text("docs")
            run("git", "add", "-A")
            run("git", "-c", "user.email=a@b", '-c', "user.name=a", "commit", "-qm", "docs")
            head = run("git", "rev-parse", "HEAD")
            run("git", "checkout", "-q", "master")
            pathlib.Path(d, "crates_dummy.rs").write_text("master changed code")
            run("git", "add", "-A")
            run("git", "-c", "user.email=a@b", "-c", "user.name=a", "commit", "-qm", "code on master")
            base_tip = run("git", "rev-parse", "HEAD")

            flags = self.run_cli(d, {
                "EVENT_NAME": "pull_request", "BASE_SHA": base_tip, "HEAD_SHA": head,
            })
            self.assertEqual(flags, NONE)

    def test_diff_unavailable_falls_back_to_full(self):
        with tempfile.TemporaryDirectory() as d:
            subprocess.run(["git", "init", "-q", d], check=True, capture_output=True)
            flags = self.run_cli(d, {
                "EVENT_NAME": "pull_request", "BASE_SHA": "0" * 40, "HEAD_SHA": "1" * 40,
            })
            self.assertEqual(flags, ALL)


if __name__ == "__main__":
    unittest.main(verbosity=1)
