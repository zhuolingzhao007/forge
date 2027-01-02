#!/usr/bin/env python3
"""Architecture and modularity gate for Forge (stdlib only, runs in <1s).

Checks:
1. Rust crate layer boundaries (`crates/*/Cargo.toml`):
   - `forge-domain` must not depend on any other `forge-*` crate.
   - `forge-protocol` must only depend on `forge-domain` among `forge-*` crates.
   - `forge-store` must only depend on `forge-domain` among `forge-*` crates.
   - `forge-application` must not depend on outer shells (`forge-host`, `forge-nsh`,
     `forge-mission`, `forge-mission-runner`).
   - Direct dependencies on `forge-store` are frozen to `scripts/arch-baseline.json`
     (`rust_store_deps`) so new modules depend on narrow traits/services instead.
2. Frontend unidirectional layering (`apps/desktop/ui/src/`):
   - `components/**` must not runtime-import `api` (`src/api.ts` or `src/api/*`).
   - `state/**` must not runtime-import `components/**`.
   - `lib/**` and `ui/**` must not runtime-import `components/**`, `state/**`, or `api`.
   (Type-only `import type` / `export type` imports are allowed.)
3. i18n integrity (`apps/desktop/ui/src/i18n/`):
   - `locales/zh/*.ts` and `locales/en/*.ts` must share identical namespaces and keys.
   - Outside `i18n/`, new bare CJK literals are blocked against `i18n_bare_cjk` baseline.
4. Source file size ratchet:
   - Non-test, non-generated `.rs`/`.ts`/`.tsx` files must stay <= `DEFAULT_MAX_LINES` (800).
   - Review files over 500 lines; cover Rust crates, desktop entry/state/native bridge, and Pi.
   - Existing oversized files are frozen at their recorded line ceiling in `file_size`.
5. Native bridge modules declare their top-level imports explicitly; only the
   native framework prelude is allowed as a wildcard. Independent test files
   and imports inside inline test modules are outside this rule.

Existing debt is tracked by exact location in `scripts/arch-baseline.json` (never by count).
Stale baseline entries print warnings so contributors can tighten the baseline when debt shrinks.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import sys
import tomllib

from agent_rules import check_rules

DEFAULT_MAX_LINES = 800
REVIEW_LINES = 500
SOURCE_ROOTS = (
    "crates",
    "apps/desktop/ui/src",
    "apps/desktop/ui/ext/ui-native/src",
    "runtime/pi/src",
)
BUILD_DIRS = {"target", "node_modules", "dist", ".nsh", ".git"}
BASELINE_REL = pathlib.Path("scripts/arch-baseline.json")

FORBIDDEN_RUST_DEPS: dict[str, set[str] | None] = {
    # None means "no forge-* deps allowed except the allowset below".
    "forge-domain": set(),
    "forge-protocol": {"forge-domain"},
    "forge-store": {"forge-domain"},
}

FORBIDDEN_RUST_EDGES: dict[str, set[str]] = {
    "forge-application": {"forge-host", "forge-nsh", "forge-mission", "forge-mission-runner"},
}

COMMENT_RE = re.compile(r"//[^\n]*|/\*.*?\*/", re.S)
RUNTIME_IMPORT_RE = re.compile(
    r"(?:^|\n)\s*(?:import|export)\s+(?!type\b)(?:[^;'\"`]*?\s+from\s+)?['\"]([^'\"]+)['\"]",
    re.S,
)
CJK_RE = re.compile(r"[\u4e00-\u9fff]")
LOCALE_KEY_RE = re.compile(r'^\s*"([^"]+)":\s*', re.M)


def is_api_spec(spec: str) -> bool:
    return bool(re.search(r"(^|/)api($|/)", spec))


def is_components_spec(spec: str) -> bool:
    return "components/" in spec or spec.endswith("/components")


def is_state_spec(spec: str) -> bool:
    return "state/" in spec or spec.endswith("/state")


def is_ignored_source_for_size(rel: str) -> bool:
    return any(
        token in rel
        for token in (
            "/tests/",
            "_tests.rs",
            "/tests.rs",
            ".test.",
            "/i18n/locales/",
            "/api/generated.ts",
        )
    )


def strip_comments(text: str) -> str:
    # Preserve line count when stripping block comments.
    def _repl(match: re.Match[str]) -> str:
        s = match.group(0)
        return "\n" * s.count("\n")

    return COMMENT_RE.sub(_repl, text)


def parse_crate_internal_deps(cargo_toml: pathlib.Path) -> set[str]:
    data = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
    deps = data.get("dependencies", {})
    if not isinstance(deps, dict):
        return set()
    return {name for name in deps if name.startswith("forge-")}


def check_rust_layers(root: pathlib.Path, baseline: dict) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return errors, warnings

    allowed_store_deps = set(baseline.get("rust_store_deps", []))
    actual_store_deps: set[str] = set()

    for cargo_toml in sorted(crates_dir.glob("*/Cargo.toml")):
        crate = cargo_toml.parent.name
        deps = parse_crate_internal_deps(cargo_toml)

        if crate in FORBIDDEN_RUST_DEPS:
            allowed = FORBIDDEN_RUST_DEPS[crate] or set()
            bad = sorted(deps - allowed)
            for dep in bad:
                errors.append(
                    f"[rust-layer] {crate}/Cargo.toml must not depend on `{dep}` "
                    f"(allowed forge-* deps: {sorted(allowed) or 'none'})."
                )

        if crate in FORBIDDEN_RUST_EDGES:
            bad = sorted(deps & FORBIDDEN_RUST_EDGES[crate])
            for dep in bad:
                errors.append(
                    f"[rust-layer] {crate}/Cargo.toml must not depend on outer shell `{dep}`."
                )

        if "forge-store" in deps:
            actual_store_deps.add(crate)
            if crate not in allowed_store_deps:
                errors.append(
                    f"[rust-store-boundary] {crate}/Cargo.toml adds a new direct dependency on `forge-store`. "
                    f"Depend on a narrow trait/service interface instead of `forge-store` directly."
                )

    for stale in sorted(allowed_store_deps - actual_store_deps):
        warnings.append(
            f"[baseline-stale] rust_store_deps entry `{stale}` no longer depends on `forge-store`; "
            f"remove it from {BASELINE_REL.as_posix()}."
        )
    return errors, warnings


def check_ui_layers(root: pathlib.Path) -> list[str]:
    errors: list[str] = []
    ui_src = root / "apps/desktop/ui/src"
    if not ui_src.is_dir():
        return errors

    for path in sorted(ui_src.rglob("*.ts*")):
        if not path.is_file() or ".test." in path.name:
            continue
        rel = path.relative_to(ui_src).as_posix()
        top = rel.split("/", 1)[0]
        if top not in ("components", "state", "lib", "ui"):
            continue

        cleaned = strip_comments(path.read_text(encoding="utf-8"))
        for match in RUNTIME_IMPORT_RE.finditer(cleaned):
            spec = match.group(1)
            if top == "components" and is_api_spec(spec):
                errors.append(
                    f"[ui-layer] apps/desktop/ui/src/{rel} runtime-imports `{spec}`. "
                    f"Route API calls through `src/state/<domain>.ts` (type-only `import type` is allowed)."
                )
            elif top == "state" and is_components_spec(spec):
                errors.append(
                    f"[ui-layer] apps/desktop/ui/src/{rel} runtime-imports `{spec}`. "
                    f"`src/state/` must not depend on `src/components/`."
                )
            elif top in ("lib", "ui") and (
                is_components_spec(spec) or is_state_spec(spec) or is_api_spec(spec)
            ):
                errors.append(
                    f"[ui-layer] apps/desktop/ui/src/{rel} runtime-imports `{spec}`. "
                    f"`src/{top}/` must stay pure and not depend on `components/`, `state/`, or `api`."
                )
    return errors


def check_native_imports(root: pathlib.Path) -> list[str]:
    errors: list[str] = []
    source = root / "apps/desktop/ui/ext/ui-native/src"
    # Module-level imports start in column zero; inline test imports are indented.
    imports = re.compile(r"^(?:pub(?:\([^)]*\))?\s+)?use\s+([^;]+);", re.M)
    for path in sorted(source.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if is_ignored_source_for_size(rel):
            continue
        text = strip_comments(path.read_text(encoding="utf-8"))
        for match in imports.finditer(text):
            spec = match.group(1).strip()
            if "*" in spec and spec != "nsh_core::prelude::*":
                errors.append(
                    f"[native-import] {rel} imports `{spec}`. "
                    "Import each dependency from its owning module instead of a parent wildcard."
                )
    return errors


def collect_bare_cjk(root: pathlib.Path) -> dict[str, set[str]]:
    ui_src = root / "apps/desktop/ui/src"
    found: dict[str, set[str]] = {}
    if not ui_src.is_dir():
        return found
    for path in sorted(ui_src.rglob("*.ts*")):
        if not path.is_file() or ".test." in path.name:
            continue
        rel = path.relative_to(ui_src).as_posix()
        if rel.startswith("i18n/"):
            continue
        cleaned = strip_comments(path.read_text(encoding="utf-8"))
        lines = {line.strip() for line in cleaned.splitlines() if CJK_RE.search(line)}
        if lines:
            found[rel] = lines
    return found


def check_i18n(root: pathlib.Path, baseline: dict) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    locales_dir = root / "apps/desktop/ui/src/i18n/locales"
    if locales_dir.is_dir():
        def load_lang(lang: str) -> dict[str, set[str]]:
            result: dict[str, set[str]] = {}
            lang_dir = locales_dir / lang
            if not lang_dir.is_dir():
                return result
            for p in sorted(lang_dir.glob("*.ts")):
                txt = p.read_text(encoding="utf-8")
                result[p.name] = set(LOCALE_KEY_RE.findall(txt))
            return result

        zh_map = load_lang("zh")
        en_map = load_lang("en")
        for ns in sorted(set(zh_map) | set(en_map)):
            if ns not in zh_map:
                errors.append(f"[i18n-parity] missing zh locale namespace `locales/zh/{ns}`.")
                continue
            if ns not in en_map:
                errors.append(f"[i18n-parity] missing en locale namespace `locales/en/{ns}`.")
                continue
            only_zh = sorted(zh_map[ns] - en_map[ns])
            only_en = sorted(en_map[ns] - zh_map[ns])
            if only_zh:
                sample = ", ".join(only_zh[:5])
                errors.append(
                    f"[i18n-parity] `{ns}` has {len(only_zh)} key(s) in zh missing from en (e.g. {sample})."
                )
            if only_en:
                sample = ", ".join(only_en[:5])
                errors.append(
                    f"[i18n-parity] `{ns}` has {len(only_en)} key(s) in en missing from zh (e.g. {sample})."
                )

    raw_baseline = baseline.get("i18n_bare_cjk", {})
    allowed = {rel: set(lines) for rel, lines in raw_baseline.items()}
    actual = collect_bare_cjk(root)
    for rel, lines in sorted(actual.items()):
        new_lines = sorted(lines - allowed.get(rel, set()))
        for line in new_lines:
            snippet = line if len(line) <= 100 else line[:97] + "..."
            errors.append(
                f"[i18n-bare-cjk] apps/desktop/ui/src/{rel} adds bare CJK text: `{snippet}`. "
                f"Move user-facing text to `src/i18n/locales/` and reference it via `t(...)` / `msgKey(...)`."
            )
    for rel, lines in sorted(allowed.items()):
        stale = sorted(lines - actual.get(rel, set()))
        if stale:
            warnings.append(
                f"[baseline-stale] i18n_bare_cjk has {len(stale)} resolved line(s) in `{rel}`; "
                f"tighten {BASELINE_REL.as_posix()}."
            )
    return errors, warnings


def count_lines(path: pathlib.Path) -> int:
    with path.open(encoding="utf-8") as fh:
        return sum(1 for _ in fh)


def collect_oversized_files(root: pathlib.Path, max_lines: int) -> dict[str, int]:
    found: dict[str, int] = {}
    paths = [root / "apps/desktop/ui/App.tsx"]
    for source_root in SOURCE_ROOTS:
        for directory, dirs, names in os.walk(root / source_root):
            dirs[:] = sorted(name for name in dirs if name not in BUILD_DIRS)
            paths.extend(pathlib.Path(directory) / name for name in sorted(names))
    for path in paths:
        if not path.is_file() or path.suffix not in (".rs", ".ts", ".tsx"):
            continue
        rel = path.relative_to(root).as_posix()
        if is_ignored_source_for_size(rel):
            continue
        line_count = count_lines(path)
        if line_count > max_lines:
            found[rel] = line_count
    return found


def check_file_sizes(root: pathlib.Path, baseline: dict) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    max_lines = int(baseline.get("default_max_lines", DEFAULT_MAX_LINES))
    ceilings: dict[str, int] = {
        rel: int(val) for rel, val in baseline.get("file_size", {}).items()
    }
    actual = collect_oversized_files(root, max_lines)
    review = collect_oversized_files(root, REVIEW_LINES)
    if review:
        largest = sorted(review.items(), key=lambda item: (-item[1], item[0]))[:5]
        sample = ", ".join(f"{path} ({lines})" for path, lines in largest)
        warnings.append(
            f"[file-size-review] {len(review)} source file(s) exceed {REVIEW_LINES} lines. "
            f"Review responsibility boundaries; use --size-report for the full list. Largest: {sample}."
        )

    for rel, line_count in sorted(actual.items()):
        ceiling = ceilings.get(rel, max_lines)
        if line_count > ceiling:
            if rel in ceilings:
                errors.append(
                    f"[file-size] {rel} grew to {line_count} lines (baselined ceiling: {ceiling}). "
                    f"Split cohesive responsibilities into a new module instead of growing this file."
                )
            else:
                errors.append(
                    f"[file-size] {rel} is {line_count} lines (limit: {max_lines}). "
                    f"Split it into focused modules."
                )

    for rel, ceiling in sorted(ceilings.items()):
        path = root / rel
        if not path.is_file():
            warnings.append(
                f"[baseline-stale] file_size entry `{rel}` no longer exists; tighten {BASELINE_REL.as_posix()}."
            )
            continue
        line_count = count_lines(path)
        if line_count <= max_lines:
            warnings.append(
                f"[baseline-stale] file_size entry `{rel}` is now {line_count} lines (<= {max_lines}); "
                f"remove it from {BASELINE_REL.as_posix()}."
            )
    return errors, warnings


def build_baseline(root: pathlib.Path, max_lines: int = DEFAULT_MAX_LINES) -> dict:
    store_deps: list[str] = []
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        for cargo_toml in sorted(crates_dir.glob("*/Cargo.toml")):
            if "forge-store" in parse_crate_internal_deps(cargo_toml):
                store_deps.append(cargo_toml.parent.name)

    bare_cjk = {
        rel: sorted(lines) for rel, lines in sorted(collect_bare_cjk(root).items())
    }
    oversized = dict(sorted(collect_oversized_files(root, max_lines).items()))
    return {
        "default_max_lines": max_lines,
        "rust_store_deps": sorted(store_deps),
        "i18n_bare_cjk": bare_cjk,
        "file_size": oversized,
    }


def run_checks(root: pathlib.Path, baseline: dict) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []

    e, w = check_rust_layers(root, baseline)
    errors.extend(e)
    warnings.extend(w)

    errors.extend(check_ui_layers(root))
    errors.extend(check_native_imports(root))

    e, w = check_i18n(root, baseline)
    errors.extend(e)
    warnings.extend(w)

    e, w = check_file_sizes(root, baseline)
    errors.extend(e)
    warnings.extend(w)

    return errors, warnings


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Forge architecture & modularity gate")
    parser.add_argument("--root", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parents[1])
    parser.add_argument("--write-baseline", action="store_true", help="Write current violations to baseline file")
    parser.add_argument("--max-lines", type=int, default=DEFAULT_MAX_LINES)
    parser.add_argument("--size-report", action="store_true", help="List source files over the 500-line review threshold")
    args = parser.parse_args(argv)

    root = args.root.resolve()
    baseline_path = root / BASELINE_REL

    if args.write_baseline:
        data = build_baseline(root, args.max_lines)
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(
            f"Wrote {baseline_path}: "
            f"{len(data['rust_store_deps'])} rust_store_deps, "
            f"{sum(len(v) for v in data['i18n_bare_cjk'].values())} bare CJK lines, "
            f"{len(data['file_size'])} oversized files."
        )
        return 0

    if not baseline_path.is_file():
        print(f"ERROR: baseline file missing: {baseline_path}", file=sys.stderr)
        return 1

    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    if args.size_report:
        for path, lines in sorted(collect_oversized_files(root, REVIEW_LINES).items()):
            print(f"{lines:5d} {path}")
    errors, warnings = run_checks(root, baseline)
    errors.extend(check_rules(root))

    for warning in warnings:
        print(f"WARN: {warning}", file=sys.stderr)
    if errors:
        for error in errors:
            print(f"ERROR: {error}", file=sys.stderr)
        print(f"\ncheck-arch FAILED with {len(errors)} violation(s).", file=sys.stderr)
        return 1

    print(
        f"check-arch OK "
        f"(baselined: {len(baseline.get('rust_store_deps', []))} rust_store_deps, "
        f"{sum(len(v) for v in baseline.get('i18n_bare_cjk', {}).values())} bare CJK lines, "
        f"{len(baseline.get('file_size', {}))} oversized files; "
        f"{len(warnings)} review/stale note(s))."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
