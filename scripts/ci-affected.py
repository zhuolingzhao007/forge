#!/usr/bin/env python3
"""Select CI test jobs (rust / runtime / ui) for an event.

- pull_request: map changed files (merge-base...head) to affected CI jobs. Docs-only
  changes skip all test jobs (manual review; `CI gate` reports success).
- push (to master/tags), schedule (weekly full regression), merge_group, workflow_dispatch:
  run the full test matrix.

Cross-layer edges are grounded in build dependencies:
- `apps/desktop/ui` (frontend TSX or standalone Cargo bridge `ext/ui-native`) -> `ui` only.
- `crates/**` -> `rust` + `ui`, because `ext/ui-native` path-depends on 17 crates in `crates/`
  and `ui` (`nsh check` + `nsh test`) compiles and tests that bridge.
- `forge-protocol` / `forge-runtime` / `forge-tools` also run `runtime` (Pi shared protocol/tools).
- `runtime/pi/**` runs `runtime` + `rust` (aligned with scripts/agent-test.conf).
- CI workflows, agent-test scripts, root package/lockfiles, and unrecognized files run all jobs
  conservatively so unknown impact never silently skips coverage.
"""

import os
import subprocess

JOBS = ("rust", "runtime", "ui")
DOC_IMAGE_EXT = (".png", ".jpg", ".jpeg", ".gif", ".webp")


def is_pure_doc_file(path: str) -> bool:
    lower = path.lower()
    if lower.endswith((".md", ".markdown")) and not path.startswith(".github/"):
        return True
    if lower.endswith(DOC_IMAGE_EXT) and (path.startswith("docs/") or path.startswith(".github/assets/")):
        return True
    return False


def jobs_for_file(path: str) -> set[str]:
    if is_pure_doc_file(path):
        return set()
    if path.startswith("apps/desktop/ui/"):
        return {"ui"}
    if path.startswith("runtime/pi/"):
        return {"runtime", "rust"}
    if path.startswith("runtime/"):
        return set(JOBS)
    if path.startswith(("crates/forge-protocol/", "crates/forge-runtime/", "crates/forge-tools/")):
        return {"rust", "ui", "runtime"}
    if path.startswith("crates/"):
        return {"rust", "ui"}
    if path.startswith(("migrations/", "resources/")):
        return {"rust", "ui"}
    if path in ("Cargo.toml", "Cargo.lock"):
        return {"rust", "ui"}
    # CI workflows, scripts/, root package/lockfiles, and anything unrecognized -> full matrix.
    return set(JOBS)


def select_jobs(files: list[str]) -> set[str]:
    selected: set[str] = set()
    for path in files:
        selected |= jobs_for_file(path)
    return selected


def changed_pr_files(base_sha: str, head_sha: str) -> list[str] | None:
    try:
        out = subprocess.run(
            ["git", "diff", "--name-only", f"{base_sha}...{head_sha}"],
            check=True, capture_output=True, text=True,
        ).stdout
    except subprocess.CalledProcessError:
        return None
    return [line.strip() for line in out.splitlines() if line.strip()]


def compute(event_name: str, base_sha: str, head_sha: str) -> tuple[dict[str, str], str]:
    if event_name == "pull_request":
        files = changed_pr_files(base_sha, head_sha)
        if files is None:
            return {job: "true" for job in JOBS}, "PR diff unavailable; running full test matrix."
        selected = select_jobs(files)
        flags = {job: ("true" if job in selected else "false") for job in JOBS}
        if not selected:
            summary = f"Docs-only PR ({len(files)} file(s)); test jobs skipped for manual review."
        else:
            summary = f"Affected test jobs: {', '.join(sorted(selected))} ({len(files)} changed file(s))."
        return flags, summary
    return (
        {job: "true" for job in JOBS},
        f"Full test matrix for `{event_name}` (push / weekly schedule / merge_group / manual run).",
    )


def main() -> None:
    flags, summary = compute(
        os.environ.get("EVENT_NAME", ""),
        os.environ.get("BASE_SHA", ""),
        os.environ.get("HEAD_SHA", ""),
    )
    github_output = os.environ.get("GITHUB_OUTPUT")
    if github_output:
        with open(github_output, "a", encoding="utf-8") as fh:
            for job in JOBS:
                fh.write(f"{job}={flags[job]}\n")
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with open(summary_path, "a", encoding="utf-8") as fh:
            fh.write("### CI job selection\n\n" + summary + "\n\n")
            for job in JOBS:
                fh.write(f"- `{job}`: {flags[job]}\n")
    print(summary)
    for job in JOBS:
        print(f"{job}={flags[job]}")


if __name__ == "__main__":
    main()
