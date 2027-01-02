#!/usr/bin/env python3
"""Architecture and modularity gate for Forge (stdlib only, runs in <1s).

Checks:
1. Rust crate layer boundaries (`crates/*/Cargo.toml`):
   - `forge-domain` must not depend on any other `forge-*` crate.
   - `forge-protocol` must only depend on `forge-domain` among `forge-*` crates.
   - `forge-store` must only depend on `forge-domain` among `forge-*` crates.
   - Workspace crates stay inside their explicit allowed internal dependency sets.
   - `forge-application` must not depend on outer shells (`forge-host`, `forge-nsh`,
     `forge-mission`, `forge-mission-runner`).
   - Production dependencies between workspace crates must be acyclic.
   - Production (`[dependencies]`) dependencies on `forge-store` are frozen to `scripts/arch-baseline.json`
     (`rust_store_deps`) so new modules depend on narrow traits/services instead.
2. Frontend unidirectional layering and cycles (`apps/desktop/ui/src/`, `App.tsx`):
   - `components/**` and `App.tsx` must not runtime-import `api` or `state/**`.
   - `components/**` and `App.tsx` must not mutate state/store signals through
     `.set` / `.update`; they call domain actions supplied by `store.ts`.
   - `state/**` must not runtime-import `components/**`, `ui/**`, or `store`.
   - `lib/**` must not runtime-import `components/**`, `state/**`, `api`, `ui/**`, or `store`.
   - `ui/**` must not runtime-import `components/**`, `state/**`, `api`, or `store`.
   - Relative imports within `apps/desktop/ui/src/` and `App.tsx` must be acyclic.
   (Type-only `import type` / `export type` / `{ type X }` imports are allowed for layering.)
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

# Exact allowlists for every current workspace crate. A new internal dependency
# is an explicit architecture decision instead of an accidental transitive edge.
ALLOWED_RUST_DEPS: dict[str, set[str]] = {
    "forge-application": {
        "forge-artifacts",
        "forge-codegraph",
        "forge-domain",
        "forge-environment",
        "forge-evaluation",
        "forge-knowledge",
        "forge-observability",
        "forge-plugins",
        "forge-project",
        "forge-protocol",
        "forge-store",
        "forge-verification",
        "forge-workspace",
    },
    "forge-artifacts": {"forge-domain"},
    "forge-codegraph": {"forge-domain", "forge-protocol"},
    "forge-context": set(),
    "forge-domain": set(),
    "forge-environment": set(),
    "forge-evaluation": {"forge-domain"},
    "forge-host": {"forge-application", "forge-domain", "forge-nsh", "forge-protocol"},
    "forge-intelligence": {"forge-domain"},
    "forge-knowledge": {"forge-domain", "forge-store"},
    "forge-mission": {"forge-application", "forge-domain", "forge-protocol", "forge-store"},
    "forge-mission-runner": {
        "forge-application",
        "forge-codegraph",
        "forge-context",
        "forge-domain",
        "forge-knowledge",
        "forge-mission",
        "forge-observability",
        "forge-plugins",
        "forge-protocol",
        "forge-runtime",
        "forge-tools",
        "forge-verification",
        "forge-workspace",
    },
    "forge-nsh": {"forge-application", "forge-domain", "forge-protocol"},
    "forge-observability": {"forge-domain"},
    "forge-plugins": set(),
    "forge-project": {"forge-domain"},
    "forge-protocol": {"forge-domain"},
    "forge-provider-sdk": set(),
    "forge-runtime": {"forge-protocol"},
    "forge-store": {"forge-domain"},
    "forge-tools": {
        "forge-codegraph",
        "forge-domain",
        "forge-environment",
        "forge-intelligence",
        "forge-knowledge",
        "forge-observability",
        "forge-plugins",
        "forge-project",
        "forge-protocol",
        "forge-store",
    },
    "forge-verification": {
        "forge-codegraph",
        "forge-domain",
        "forge-environment",
        "forge-intelligence",
        "forge-provider-sdk",
    },
    "forge-workspace": {"forge-artifacts", "forge-domain"},
}

FORBIDDEN_RUST_EDGES: dict[str, set[str]] = {
    "forge-application": {"forge-host", "forge-nsh", "forge-mission", "forge-mission-runner"},
}

COMMENT_RE = re.compile(r"//[^\n]*|/\*.*?\*/", re.S)
IMPORT_STMT_RE = re.compile(
    r"(?:^|[;\n])\s*(?:import|export)\s+([^;]*?)(?:\s+from\s+)?(['\"])([^'\"]+)\2",
    re.S,
)
DYNAMIC_IMPORT_RE = re.compile(r"\bimport\s*\(\s*(['\"])([^'\"]+)\1\s*\)")
CJK_RE = re.compile(r"[\u4e00-\u9fff]")
LOCALE_KEY_RE = re.compile(r'^\s*"([^"]+)":\s*', re.M)
STORE_ROOTS = ("props.s", "props.state", "s")
UI_PROP_SIGNAL_WRITE_RE = re.compile(
    r"\bprops\.(?P<field>[A-Za-z_$][\w$]*)\.(?:set|update)\b"
)
UI_STORE_ALIAS_RE = re.compile(
    r"\b(?:const|let|var)\s+(?P<alias>[A-Za-z_$][\w$]*)"
    r"(?:\s*:\s*[^=;\n]+)?\s*=\s*"
    r"(?P<root>props\.(?:s|state)|s)(?:\s+as\s+[^;]+)?\s*;"
)
UI_CREATE_APP_STATE_RE = re.compile(
    r"\b(?:const|let|var)\s+(?P<alias>[A-Za-z_$][\w$]*)"
    r"(?:\s*:\s*[^=;\n]+)?\s*=\s*createAppState\s*\(\s*\)"
)
UI_PROPS_STORE_DESTRUCTURE_RE = re.compile(
    r"\b(?:const|let|var)\s*\{(?P<fields>[^}]*)\}"
    r"(?:\s*:\s*[^=;\n]+)?\s*=\s*props\s*;",
    re.S,
)
UI_COMMAND_WRITE_RE = re.compile(
    r"\b(?:core\.)?commands\.(?P<field>[A-Za-z_$][\w$]*)\.(?:set|update)\b"
)
UI_COMMAND_ALIAS_RE = re.compile(
    r"\b(?:const|let|var)\s+(?P<alias>[A-Za-z_$][\w$]*)"
    r"(?:\s*:\s*[^=;\n]+)?\s*=\s*core\.commands\.(?P<field>[A-Za-z_$][\w$]*)\s*;"
)
UI_COMMAND_DESTRUCTURE_RE = re.compile(
    r"\b(?:const|let|var)\s*\{(?P<fields>[^}]*)\}"
    r"(?:\s*:\s*[^=;\n]+)?\s*=\s*core\.commands\s*;",
    re.S,
)


def normalize_spec(spec: str) -> str:
    return re.sub(r"\.(?:tsx?|jsx?|mjs|cjs)$", "", spec)


def is_api_spec(spec: str) -> bool:
    return bool(re.search(r"(^|/)api($|/)", normalize_spec(spec)))


def is_components_spec(spec: str) -> bool:
    norm = normalize_spec(spec)
    return bool(re.search(r"(^|/)components($|/)", norm))


def is_state_spec(spec: str) -> bool:
    norm = normalize_spec(spec)
    return bool(re.search(r"(^|/)state($|/)", norm))


def is_ui_spec(spec: str) -> bool:
    norm = normalize_spec(spec)
    return bool(re.search(r"(^|/)ui($|/)", norm))


def is_store_spec(spec: str) -> bool:
    return bool(re.search(r"(^|/)store$", normalize_spec(spec)))


def is_type_only_clause(clause: str) -> bool:
    stripped = re.sub(r"\s*from\s*$", "", clause.strip())
    if stripped.startswith("type ") or stripped.startswith("type{") or stripped.startswith("type *"):
        return True
    if stripped.startswith("{") and stripped.endswith("}"):
        inner = stripped[1:-1].strip()
        if not inner:
            return True
        items = [part.strip() for part in inner.split(",") if part.strip()]
        return all(item.startswith("type ") for item in items)
    return False


def runtime_import_specs(cleaned: str) -> list[str]:
    specs: list[str] = []
    for match in IMPORT_STMT_RE.finditer(cleaned):
        clause = match.group(1)
        spec = match.group(3)
        if not is_type_only_clause(clause):
            specs.append(spec)
    specs.extend(match.group(2) for match in DYNAMIC_IMPORT_RE.finditer(cleaned))
    return specs


def ui_source_files(root: pathlib.Path) -> list[pathlib.Path]:
    ui_root = root / "apps/desktop/ui"
    ui_src = ui_root / "src"
    files: list[pathlib.Path] = []
    app_tsx = ui_root / "App.tsx"
    if app_tsx.is_file():
        files.append(app_tsx)
    if ui_src.is_dir():
        for path in sorted(ui_src.rglob("*.ts*")):
            if path.is_file() and ".test." not in path.name:
                files.append(path)
    return files


def resolve_ui_import(source: pathlib.Path, spec: str) -> pathlib.Path | None:
    base = (source.parent / spec).resolve()
    candidates = [
        base,
        base.with_suffix(".ts"),
        base.with_suffix(".tsx"),
        base / "index.ts",
        base / "index.tsx",
    ]
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    return None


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


def rust_crate_graph(root: pathlib.Path) -> dict[str, set[str]]:
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    cargo_files = sorted(crates_dir.glob("*/Cargo.toml"))
    crate_names = {path.parent.name for path in cargo_files}
    return {
        path.parent.name: parse_crate_internal_deps(path) & crate_names
        for path in cargo_files
    }


def check_rust_cycles(root: pathlib.Path) -> list[str]:
    graph = rust_crate_graph(root)
    errors: list[str] = []
    for crate, deps in sorted(graph.items()):
        if crate in deps:
            errors.append(
                f"[rust-cycle] crates/{crate}/Cargo.toml depends on itself."
            )

    index = 0
    indices: dict[str, int] = {}
    lowlink: dict[str, int] = {}
    stack: list[str] = []
    on_stack: set[str] = set()
    cycles: list[list[str]] = []

    def strongconnect(node: str) -> None:
        nonlocal index
        indices[node] = index
        lowlink[node] = index
        index += 1
        stack.append(node)
        on_stack.add(node)

        for dep in sorted(graph.get(node, set())):
            if dep not in indices:
                strongconnect(dep)
                lowlink[node] = min(lowlink[node], lowlink[dep])
            elif dep in on_stack:
                lowlink[node] = min(lowlink[node], indices[dep])

        if lowlink[node] == indices[node]:
            component: list[str] = []
            while True:
                item = stack.pop()
                on_stack.remove(item)
                component.append(item)
                if item == node:
                    break
            if len(component) > 1:
                cycles.append(sorted(component))

    for node in sorted(graph):
        if node not in indices:
            strongconnect(node)
    for cycle in sorted(cycles):
        errors.append(
            f"[rust-cycle] Cargo dependency cycle detected among: {', '.join(cycle)}."
        )
    return errors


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

        if crate in ALLOWED_RUST_DEPS:
            allowed = ALLOWED_RUST_DEPS[crate]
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
                    f"[rust-store-boundary] {crate}/Cargo.toml adds a new production dependency on `forge-store`. "
                    f"Depend on a narrow trait/service interface instead of `forge-store` directly."
                )

    for stale in sorted(allowed_store_deps - actual_store_deps):
        warnings.append(
            f"[baseline-stale] rust_store_deps entry `{stale}` no longer depends on `forge-store`; "
            f"remove it from {BASELINE_REL.as_posix()}."
        )
    return errors, warnings


def ui_state_write_violations(cleaned: str) -> list[tuple[int, str, str]]:
    roots: dict[str, str] = {root: root for root in STORE_ROOTS}
    for match in UI_STORE_ALIAS_RE.finditer(cleaned):
        roots[match.group("alias")] = match.group("root")
    for match in UI_CREATE_APP_STATE_RE.finditer(cleaned):
        roots[match.group("alias")] = match.group("alias")
    for match in UI_PROPS_STORE_DESTRUCTURE_RE.finditer(cleaned):
        for item in match.group("fields").split(","):
            entry = item.strip()
            if not entry or entry.startswith("..."):
                continue
            if ":" in entry:
                field, alias = entry.split(":", 1)
            else:
                field = alias = entry
            field = field.strip().split("=", 1)[0].strip()
            alias = alias.strip().split("=", 1)[0].strip()
            if field in {"s", "state"} and re.fullmatch(
                r"[A-Za-z_$][\w$]*", alias
            ):
                roots[alias] = f"props.{field}"
    aliases: dict[str, str] = {}
    # Follow local aliases such as `const pipeline = s.teamPipeline` and
    # `const name = store.roleDraftName` before looking for mutations.
    while True:
        before = (len(roots), len(aliases))
        for root, source_root in list(roots.items()):
            escaped = re.escape(root)
            signal_alias_re = re.compile(
                rf"\b(?:const|let|var)\s+(?P<alias>[A-Za-z_$][\w$]*)"
                rf"(?:\s*:\s*[^=;\n]+)?\s*=\s*"
                rf"{escaped}\.(?P<field>[A-Za-z_$][\w$]*)"
                rf"(?:\s+as\s+[^;]+)?\s*;"
            )
            for match in signal_alias_re.finditer(cleaned):
                aliases[match.group("alias")] = f"{source_root}.{match.group('field')}"

            destructure_re = re.compile(
                rf"\b(?:const|let|var)\s*\{{(?P<fields>[^}}]*)\}}"
                rf"(?:\s*:\s*[^=;\n]+)?\s*=\s*{escaped}"
                rf"(?:\s+as\s+[^;]+)?\s*;",
                re.S,
            )
            for match in destructure_re.finditer(cleaned):
                for item in match.group("fields").split(","):
                    entry = item.strip()
                    if not entry or entry.startswith("..."):
                        continue
                    if ":" in entry:
                        field, alias = entry.split(":", 1)
                    else:
                        field = alias = entry
                    field = field.strip().split("=", 1)[0].strip()
                    alias = alias.strip().split("=", 1)[0].strip()
                    if re.fullmatch(r"[A-Za-z_$][\w$]*", alias) and re.fullmatch(
                        r"[A-Za-z_$][\w$]*", field
                    ):
                        aliases[alias] = f"{source_root}.{field}"
        if (len(roots), len(aliases)) == before:
            break

    violations: list[tuple[int, str, str]] = []
    seen: set[tuple[int, str, str]] = set()

    def add(offset: int, root: str, field: str) -> None:
        item = (cleaned.count("\n", 0, offset) + 1, root, field)
        if item not in seen:
            seen.add(item)
            violations.append(item)

    for root, source_root in sorted(roots.items()):
        escaped = re.escape(root)
        direct_write_re = re.compile(
            rf"(?<![\w$.]){escaped}\.(?P<field>[A-Za-z_$][\w$]*)\.(?:set|update)\b"
        )
        for match in direct_write_re.finditer(cleaned):
            owner, _, prefix = source_root.partition(".")
            field = f"{prefix}.{match.group('field')}" if prefix else match.group("field")
            add(match.start(), owner, field)
    for match in UI_PROP_SIGNAL_WRITE_RE.finditer(cleaned):
        add(match.start(), "props", match.group("field"))
    for alias, source in sorted(aliases.items()):
        pattern = re.compile(rf"\b{re.escape(alias)}\.(?:set|update)\b")
        for match in pattern.finditer(cleaned):
            owner, _, field = source.partition(".")
            add(match.start(), owner, field or source)
    return violations


def check_ui_state_writes(root: pathlib.Path) -> list[str]:
    errors: list[str] = []
    ui_root = root / "apps/desktop/ui"
    for path in ui_source_files(root):
        if path == ui_root / "App.tsx":
            pass
        else:
            rel = path.relative_to(ui_root / "src").as_posix()
            if not rel.startswith("components/"):
                continue
        rel_root = path.relative_to(root).as_posix()
        cleaned = strip_comments(path.read_text(encoding="utf-8"))
        for line, owner, field in ui_state_write_violations(cleaned):
            errors.append(
                f"[ui-state-write] {rel_root}:{line} directly mutates `{owner}.{field}`. "
                "Components must call a semantic action owned by the state module instead of `.set` / `.update`."
            )
    return errors


def ui_command_writes(cleaned: str) -> set[str]:
    fields = {match.group("field") for match in UI_COMMAND_WRITE_RE.finditer(cleaned)}
    for match in UI_COMMAND_ALIAS_RE.finditer(cleaned):
        alias = re.escape(match.group("alias"))
        if re.search(rf"\b{alias}\.(?:set|update)\b", cleaned):
            fields.add(match.group("field"))
    for match in UI_COMMAND_DESTRUCTURE_RE.finditer(cleaned):
        for item in match.group("fields").split(","):
            entry = item.strip()
            if not entry or entry.startswith("..."):
                continue
            if ":" in entry:
                field, alias = entry.split(":", 1)
            else:
                field = alias = entry
            field = field.strip().split("=", 1)[0].strip()
            alias = alias.strip().split("=", 1)[0].strip()
            if re.fullmatch(r"[A-Za-z_$][\w$]*", alias) and re.search(
                rf"\b{re.escape(alias)}\.(?:set|update)\b", cleaned
            ):
                fields.add(field)
    return fields


def check_ui_command_owners(root: pathlib.Path) -> list[str]:
    state_root = root / "apps/desktop/ui/src/state"
    if not state_root.is_dir():
        return []
    writers: dict[str, set[str]] = {}
    for path in sorted(state_root.glob("*.ts")):
        if path.name == "publicState.ts":
            continue
        cleaned = strip_comments(path.read_text(encoding="utf-8"))
        for field in ui_command_writes(cleaned):
            writers.setdefault(field, set()).add(path.name)
    errors: list[str] = []
    for field, files in sorted(writers.items()):
        if len(files) <= 1:
            continue
        names = ", ".join(sorted(files))
        errors.append(
            f"[ui-state-owner] `commands.{field}` is mutated by multiple state modules ({names}). "
            "Keep one writer module and expose a semantic command from its owner."
        )
    return errors


def check_ui_layers(root: pathlib.Path) -> list[str]:
    errors: list[str] = []
    ui_root = root / "apps/desktop/ui"
    ui_src = ui_root / "src"
    if not ui_src.is_dir():
        return errors

    for path in ui_source_files(root):
        rel_root = path.relative_to(root).as_posix()
        if path == ui_root / "App.tsx":
            top = "components"
        else:
            rel = path.relative_to(ui_src).as_posix()
            top = rel.split("/", 1)[0]
        if top not in ("components", "state", "lib", "ui"):
            continue

        cleaned = strip_comments(path.read_text(encoding="utf-8"))
        for spec in runtime_import_specs(cleaned):
            if top == "components" and is_api_spec(spec):
                errors.append(
                    f"[ui-layer] {rel_root} runtime-imports `{spec}`. "
                    f"Route API calls through `src/state/<domain>.ts` (type-only `import type` is allowed)."
                )
            elif top == "components" and is_state_spec(spec):
                errors.append(
                    f"[ui-layer] {rel_root} runtime-imports `{spec}`. "
                    f"Pass state/actions from `store.ts` or move pure helpers into `src/lib/`."
                )
            elif top == "state" and (is_components_spec(spec) or is_ui_spec(spec) or is_store_spec(spec)):
                errors.append(
                    f"[ui-layer] {rel_root} runtime-imports `{spec}`. "
                    f"`src/state/` must not depend on `components/`, `ui/`, or `store`."
                )
            elif top == "lib" and (
                is_components_spec(spec)
                or is_state_spec(spec)
                or is_api_spec(spec)
                or is_ui_spec(spec)
                or is_store_spec(spec)
            ):
                errors.append(
                    f"[ui-layer] {rel_root} runtime-imports `{spec}`. "
                    f"`src/lib/` must stay pure and not depend on `components/`, `state/`, `ui/`, `api`, or `store`."
                )
            elif top == "ui" and (
                is_components_spec(spec)
                or is_state_spec(spec)
                or is_api_spec(spec)
                or is_store_spec(spec)
            ):
                errors.append(
                    f"[ui-layer] {rel_root} runtime-imports `{spec}`. "
                    f"`src/ui/` must stay pure and not depend on `components/`, `state/`, `api`, or `store`."
                )
    return errors


def check_ui_cycles(root: pathlib.Path) -> list[str]:
    root = root.resolve()
    files = ui_source_files(root)
    if not files:
        return []
    resolved_set = {path.resolve() for path in files}
    graph: dict[pathlib.Path, list[pathlib.Path]] = {}
    for path in files:
        src = path.resolve()
        cleaned = strip_comments(src.read_text(encoding="utf-8"))
        edges: set[pathlib.Path] = set()
        specs = [match.group(3) for match in IMPORT_STMT_RE.finditer(cleaned)]
        specs += [match.group(2) for match in DYNAMIC_IMPORT_RE.finditer(cleaned)]
        for spec in specs:
            if not spec.startswith("."):
                continue
            target = resolve_ui_import(src, spec)
            if target and target in resolved_set and target != src:
                edges.add(target)
        graph[src] = sorted(edges)

    index = 0
    indices: dict[pathlib.Path, int] = {}
    lowlink: dict[pathlib.Path, int] = {}
    stack: list[pathlib.Path] = []
    on_stack: set[pathlib.Path] = set()
    cycles: list[list[str]] = []

    def strongconnect(node: pathlib.Path) -> None:
        nonlocal index
        indices[node] = index
        lowlink[node] = index
        index += 1
        stack.append(node)
        on_stack.add(node)

        for dep in graph.get(node, []):
            if dep not in indices:
                strongconnect(dep)
                lowlink[node] = min(lowlink[node], lowlink[dep])
            elif dep in on_stack:
                lowlink[node] = min(lowlink[node], indices[dep])

        if lowlink[node] == indices[node]:
            component: list[pathlib.Path] = []
            while True:
                item = stack.pop()
                on_stack.remove(item)
                component.append(item)
                if item == node:
                    break
            if len(component) > 1:
                cycles.append(sorted(item.relative_to(root).as_posix() for item in component))

    for node in sorted(graph):
        if node not in indices:
            strongconnect(node)

    return [
        f"[ui-cycle] Import cycle detected among: {', '.join(cycle)}."
        for cycle in sorted(cycles)
    ]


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
    errors.extend(check_rust_cycles(root))

    errors.extend(check_ui_layers(root))
    errors.extend(check_ui_cycles(root))
    errors.extend(check_ui_state_writes(root))
    errors.extend(check_ui_command_owners(root))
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
