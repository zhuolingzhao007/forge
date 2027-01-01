#!/usr/bin/env python3
"""Check tracked project instructions and inspect OMP context without a model call."""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import sys
from urllib.parse import unquote, urlsplit

ENTRYPOINTS = ("AGENTS.md", "CLAUDE.md", "CONTRIBUTING.md")
LINK = re.compile(r"\]\((<[^>]+>|[^\s)]+)(?:\s+[^)]*)?\)")


def rule_files(root: pathlib.Path) -> tuple[dict[str, str], list[str]]:
    tracked = subprocess.run(
        ["git", "ls-files", "-z"], cwd=root, text=True, capture_output=True, check=True,
    ).stdout.split("\0")
    tracked = set(tracked)
    pending = list(ENTRYPOINTS)
    documents: dict[str, str] = {}
    errors: list[str] = []
    while pending:
        relative = pending.pop()
        if relative in documents:
            continue
        path = root / relative
        if relative not in tracked or not path.is_file():
            errors.append(f"Agent rules require a tracked file: {relative}")
            continue
        text = path.read_text(encoding="utf-8")
        documents[relative] = text
        without_code = re.sub(r"```[\s\S]*?```", "", text)
        for match in LINK.finditer(without_code):
            link = match.group(1).strip("<>")
            parsed = urlsplit(link)
            if parsed.scheme or parsed.netloc or not parsed.path:
                continue
            target = (path.parent / unquote(parsed.path)).resolve()
            if not target.is_relative_to(root):
                errors.append(f"{relative}: reference leaves the repository: {link}")
                continue
            target_name = target.relative_to(root).as_posix()
            if target.is_dir() and any(p.startswith(target_name + "/") for p in tracked):
                continue
            if target_name not in tracked or not target.is_file():
                errors.append(f"{relative}: reference must exist and be tracked: {link}")
            elif target.suffix.lower() in (".md", ".markdown"):
                pending.append(target_name)
    if "@AGENTS.md" not in documents.get("CLAUDE.md", ""):
        errors.append("CLAUDE.md must include the shared rules through @AGENTS.md")
    return documents, errors


def check_rules(root: pathlib.Path) -> list[str]:
    try:
        return rule_files(root.resolve())[1]
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        return [f"Cannot inspect agent rules: {error}"]


def verify_omp(root: pathlib.Path, documents: dict[str, str]) -> dict:
    rendered = subprocess.run(
        ["omp", "render-system", "--no-skills", "--no-rules"],
        cwd=root, text=True, capture_output=True, check=True, timeout=60,
    ).stdout
    actual = ""
    for path, content in re.findall(r'<file path="([^"]+)">\n([\s\S]*?)\n</file>', rendered):
        if pathlib.Path(path).resolve() == root / "AGENTS.md":
            actual = re.sub(r"[ \t]*\|[ \t]*", "|", content.strip())
            break
    expected = re.sub(r"[ \t]*\|[ \t]*", "|", documents["AGENTS.md"].strip())
    if actual != expected:
        raise ValueError("OMP did not load the complete repository AGENTS.md")
    return {
        "root": str(root),
        "context": "AGENTS.md",
        "files": {name: hashlib.sha256(text.encode()).hexdigest()
                  for name, text in sorted(documents.items())},
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parents[1])
    parser.add_argument("--verify-omp", action="store_true", help="Inspect omp render-system without calling a model")
    args = parser.parse_args()
    root = args.root.resolve()
    try:
        documents, errors = rule_files(root)
        if errors:
            print("\n".join(errors), file=sys.stderr)
            return 1
        if args.verify_omp:
            print(json.dumps(verify_omp(root, documents), ensure_ascii=False, indent=2))
        else:
            print(f"Agent rules OK ({len(documents)} tracked documents)")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Agent rules failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
