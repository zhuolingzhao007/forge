#!/usr/bin/env python3
"""Unit tests for scripts/check-arch.py (stdlib only, runs in <1s)."""

from __future__ import annotations

import importlib.util
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import agent_rules

sys.dont_write_bytecode = True

SCRIPT = pathlib.Path(__file__).resolve().with_name("check-arch.py")
spec = importlib.util.spec_from_file_location("check_arch", SCRIPT)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


def write(path: pathlib.Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


class CheckArchTests(unittest.TestCase):
    def make_repo(self) -> tuple[tempfile.TemporaryDirectory[str], pathlib.Path]:
        tmp = tempfile.TemporaryDirectory()
        root = pathlib.Path(tmp.name)
        write(root / "crates/forge-domain/Cargo.toml", '[package]\nname = "forge-domain"\n[dependencies]\n')
        write(
            root / "crates/forge-store/Cargo.toml",
            '[package]\nname = "forge-store"\n[dependencies]\nforge-domain = { path = "../forge-domain" }\n',
        )
        write(
            root / "crates/forge-clean/Cargo.toml",
            '[package]\nname = "forge-clean"\n[dependencies]\nforge-domain = { path = "../forge-domain" }\n',
        )
        write(
            root / "apps/desktop/ui/src/i18n/locales/zh/common.ts",
            'export const commonZh = {\n  "common.ok": "确定",\n};\n',
        )
        write(
            root / "apps/desktop/ui/src/i18n/locales/en/common.ts",
            'export const commonEn = {\n  "common.ok": "OK",\n};\n',
        )
        write(root / "apps/desktop/ui/src/components/Panel.tsx", 'import type { Foo } from "../api/generated";\n')
        write(root / "apps/desktop/ui/src/state/app.ts", 'import { api } from "../api";\n')
        write(root / "apps/desktop/ui/src/lib/util.ts", "export const x = 1;\n")
        return tmp, root

    def test_clean_repo_passes(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root, max_lines=50)
            errors, warnings = mod.run_checks(root, baseline)
            self.assertEqual(errors, [])
            self.assertEqual(warnings, [])

    def test_rust_domain_layer_violation_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "crates/forge-domain/Cargo.toml",
                '[package]\nname = "forge-domain"\n[dependencies]\nforge-store = { path = "../forge-store" }\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("[rust-layer]" in e and "forge-domain" in e for e in errors))

    def test_new_rust_store_dependency_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "crates/forge-clean/Cargo.toml",
                '[package]\nname = "forge-clean"\n[dependencies]\nforge-store = { path = "../forge-store" }\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("[rust-store-boundary]" in e and "forge-clean" in e for e in errors))

    def test_rust_crate_dependency_cycle_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            write(
                root / "crates/forge-a/Cargo.toml",
                '[package]\nname = "forge-a"\n[dependencies]\nforge-b = { path = "../forge-b" }\n',
            )
            write(
                root / "crates/forge-b/Cargo.toml",
                '[package]\nname = "forge-b"\n[dependencies]\nforge-a = { path = "../forge-a" }\n',
            )
            errors, _ = mod.run_checks(root, mod.build_baseline(root))
            self.assertTrue(
                any("[rust-cycle]" in e and "forge-a" in e and "forge-b" in e for e in errors),
                errors,
            )

    def test_rust_low_level_crate_outside_allowed_dependencies_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            write(
                root / "crates/forge-context/Cargo.toml",
                '[package]\nname = "forge-context"\n[dependencies]\nforge-domain = { path = "../forge-domain" }\n',
            )
            errors, _ = mod.run_checks(root, mod.build_baseline(root))
            self.assertTrue(
                any("[rust-layer]" in e and "forge-context" in e and "forge-domain" in e for e in errors),
                errors,
            )

    def test_ui_component_store_mutations_fail_with_aliases_and_prop_signals(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "apps/desktop/ui/src/components/BadWrites.tsx",
                'export function BadWrites(props: { state: Store; draft: Signal<string>; s: Store }) {\n'
                '  const s = props.state;\n'
                '  const store = props.s;\n'
                '  const pipeline = s.teamPipeline;\n'
                '  const { roleDraftName: name } = s;\n'
                '  s.draft.set("x");\n'
                '  store.settingsOpen.update((v) => !v);\n'
                '  pipeline.set("quick");\n'
                '  name.set("agent");\n'
                '  props.draft.set("y");\n'
                '  const roleCallback = s.roleDraftInstructions.set;\n'
                '  // s.commentWrite.set("ignored");\n'
                '  return [roleCallback];\n'
                '}\n',
            )
            write(
                root / "apps/desktop/ui/App.tsx",
                'export function App(props: { state: Store }) {\n'
                '  const state = createAppState();\n'
                '  props.state.nav.set("chat");\n'
                '  state.draft.set("from-app");\n'
                '}\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            state_errors = [e for e in errors if "[ui-state-write]" in e]
            self.assertEqual(len(state_errors), 8, state_errors)
            for field in (
                "draft",
                "settingsOpen",
                "teamPipeline",
                "roleDraftName",
                "roleDraftInstructions",
                "nav",
            ):
                self.assertTrue(any(field in e for e in state_errors), state_errors)
            self.assertTrue(any("App.tsx" in e for e in state_errors), state_errors)
            self.assertFalse(any("commentWrite" in e for e in state_errors), state_errors)

    def test_ui_components_may_call_actions_and_mutate_local_signals(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "apps/desktop/ui/src/components/GoodWrites.tsx",
                'import { signal } from "nsh";\n'
                'export function GoodWrites(props: { state: Store }) {\n'
                '  const s = props.state;\n'
                '  const local = signal("");\n'
                '  const open = () => {\n'
                '    local.set("ok");\n'
                '    s.openSettings("models");\n'
                '    const current = s.draft();\n'
                '    return current;\n'
                '  };\n'
                '  return open;\n'
                '}\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertFalse(any("[ui-state-write]" in e for e in errors), errors)

    def test_ui_generic_command_must_have_one_writer_module(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            write(
                root / "apps/desktop/ui/src/state/chat.ts",
                'const commands = core.commands;\ncommands.draft.set("x");\n',
            )
            write(
                root / "apps/desktop/ui/src/state/mission.ts",
                'const { draft: draftCommand } = core.commands;\ndraftCommand.update((value) => value);\n',
            )
            errors, _ = mod.run_checks(root, mod.build_baseline(root))
            owner_errors = [error for error in errors if "[ui-state-owner]" in error]
            self.assertEqual(len(owner_errors), 1, owner_errors)
            self.assertIn("commands.draft", owner_errors[0])
            self.assertIn("chat.ts", owner_errors[0])
            self.assertIn("mission.ts", owner_errors[0])

    def test_ui_component_typed_store_aliases_and_props_destructuring_fail(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "apps/desktop/ui/src/components/TypedWrites.tsx",
                'export function TypedWrites(props: { state: Store }) {\n'
                '  const typed: Store = props.state as Store;\n'
                '  const { state: destructured } = props;\n'
                '  const typedDraft: Signal<string> = typed.draft as Signal<string>;\n'
                '  typed.settingsOpen.set(true);\n'
                '  destructured.nav.set("chat");\n'
                '  typedDraft.update((value) => value + "!");\n'
                '}\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            state_errors = [e for e in errors if "[ui-state-write]" in e]
            self.assertEqual(len(state_errors), 3, state_errors)
            for field in ("settingsOpen", "nav", "draft"):
                self.assertTrue(any(field in e for e in state_errors), state_errors)

    def test_ui_component_runtime_api_import_fails_but_type_import_passes(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            # Multiline runtime import from api must fail.
            write(
                root / "apps/desktop/ui/src/components/Bad.tsx",
                'import {\n  api,\n} from "../api";\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("[ui-layer]" in e and "Bad.tsx" in e for e in errors))

    def test_ui_state_importing_component_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(root / "apps/desktop/ui/src/state/bad.ts", 'import { Panel } from "../components/Panel";\n')
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("[ui-layer]" in e and "state/bad.ts" in e for e in errors))

    def test_ui_lib_importing_state_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(root / "apps/desktop/ui/src/lib/bad.ts", 'import { api } from "../state/app";\n')
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("[ui-layer]" in e and "lib/bad.ts" in e for e in errors))

    def test_dev_dependency_on_forge_store_is_allowed(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "crates/forge-clean/Cargo.toml",
                '[package]\nname = "forge-clean"\n[dependencies]\nforge-domain = { path = "../forge-domain" }\n[dev-dependencies]\nforge-store = { path = "../forge-store" }\n',
            )
            errors, warnings = mod.run_checks(root, baseline)
            self.assertEqual(errors, [])
            self.assertEqual(warnings, [])

    def test_ui_same_line_extension_and_app_imports_fail(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "apps/desktop/ui/src/components/SameLine.tsx",
                'import type { Foo } from "../types"; import { api } from "../api.ts";\n'
                'import { type Bar } from "../api";\n',
            )
            write(
                root / "apps/desktop/ui/App.tsx",
                'import { api } from "./src/api";\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("SameLine.tsx" in e and "../api.ts" in e for e in errors), errors)
            self.assertFalse(any("SameLine.tsx" in e and '"../api"' in e for e in errors), errors)
            self.assertTrue(any("App.tsx" in e and "./src/api" in e for e in errors), errors)

    def test_ui_components_state_and_lib_ui_boundaries_fail(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(root / "apps/desktop/ui/src/components/UseState.tsx", 'import { x } from "../state/app";\n')
            write(root / "apps/desktop/ui/src/lib/useUi.ts", 'import { fmt } from "../ui/format";\n')
            write(root / "apps/desktop/ui/src/state/useUi.ts", 'import { fmt } from "../ui/format";\n')
            write(root / "apps/desktop/ui/src/state/useStore.ts", 'import { s } from "../store.ts";\n')
            errors, _ = mod.run_checks(root, baseline)
            for marker in ("UseState.tsx", "lib/useUi.ts", "state/useUi.ts", "state/useStore.ts"):
                self.assertTrue(any("[ui-layer]" in e and marker in e for e in errors), errors)

    def test_ui_import_cycle_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(root / "apps/desktop/ui/src/lib/a.ts", 'import { b } from "./b";\nexport const a = b;\n')
            write(root / "apps/desktop/ui/src/lib/b.ts", 'import type { A } from "./a";\nexport const b = 1;\n')
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(
                any("[ui-cycle]" in e and "lib/a.ts" in e and "lib/b.ts" in e for e in errors),
                errors,
            )

    def test_native_modules_require_explicit_imports_from_parent(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            source = root / "apps/desktop/ui/ext/ui-native/src"
            write(source / "route.rs", "use super::*;\n")
            write(source / "lib.rs", "pub(crate) use crate::handlers::*;\n")
            errors, _ = mod.run_checks(root, mod.build_baseline(root))
            for path in ("route.rs", "lib.rs"):
                self.assertTrue(any("[native-import]" in error and path in error for error in errors), errors)

    def test_native_explicit_imports_and_test_globs_are_allowed(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            source = root / "apps/desktop/ui/ext/ui-native/src"
            write(source / "route.rs", 'use crate::host_runtime::forge_for;\n'
                  'use serde_json::{Value, json};\n'
                  '// use super::*;\n'
                  '#[cfg(test)]\nmod tests {\n    use super::*;\n}\n')
            write(source / "route_tests.rs", "use super::*;\n")
            self.assertEqual(mod.run_checks(root, mod.build_baseline(root))[0], [])

    def test_i18n_key_mismatch_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            write(
                root / "apps/desktop/ui/src/i18n/locales/zh/common.ts",
                'export const commonZh = {\n  "common.ok": "确定",\n  "common.new": "新增",\n};\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("[i18n-parity]" in e and "common.new" in e for e in errors))

    def test_new_bare_cjk_fails_while_comments_and_baseline_pass(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            write(root / "apps/desktop/ui/src/components/Legacy.tsx", 'const old = "旧文案";\n')
            baseline = mod.build_baseline(root)
            write(
                root / "apps/desktop/ui/src/components/Legacy.tsx",
                '// 中文注释允许\nconst old = "旧文案";\nconst added = "新增裸中文";\n',
            )
            errors, _ = mod.run_checks(root, baseline)
            self.assertEqual(len(errors), 1)
            self.assertIn("[i18n-bare-cjk]", errors[0])
            self.assertIn("新增裸中文", errors[0])

    def test_file_size_ratchet_blocks_new_large_file_and_growth(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            write(root / "crates/forge-clean/src/big.rs", "fn a() {}\n" * 60)
            baseline = mod.build_baseline(root, max_lines=50)
            # Shrinking or unchanged passes.
            self.assertEqual(mod.run_checks(root, baseline)[0], [])
            # Growing baselined file fails.
            write(root / "crates/forge-clean/src/big.rs", "fn a() {}\n" * 61)
            # New file over limit fails.
            write(root / "crates/forge-clean/src/new_big.rs", "fn b() {}\n" * 51)
            errors, _ = mod.run_checks(root, baseline)
            self.assertTrue(any("big.rs" in e and "61" in e for e in errors))
            self.assertTrue(any("new_big.rs" in e and "51" in e for e in errors))

    def test_cli_against_missing_baseline_fails(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            code = mod.main(["--root", str(root)])
            self.assertEqual(code, 1)

    def test_file_size_covers_native_runtime_and_desktop_entrypoint(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root, max_lines=50)
            paths = (
                "apps/desktop/ui/ext/ui-native/src/bridge.rs",
                "runtime/pi/src/runtime.ts",
                "apps/desktop/ui/App.tsx",
            )
            for path in paths:
                write(root / path, "// source\n" * 51)
            errors, _ = mod.check_file_sizes(root, baseline)
            for path in paths:
                with self.subTest(path=path):
                    self.assertTrue(any(path in error for error in errors), errors)

    def test_file_size_ignores_tests_generated_sources_and_build_outputs(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root, max_lines=50)
            for path in (
                "crates/forge-clean/target/debug/build/output.rs",
                "crates/forge-clean/src/tests.rs",
                "apps/desktop/ui/ext/ui-native/src/bridge_tests.rs",
                "runtime/pi/src/runtime.test.ts",
                "apps/desktop/ui/src/api/generated.ts",
            ):
                write(root / path, "// excluded\n" * 801)
            self.assertEqual(mod.check_file_sizes(root, baseline), ([], []))

    def test_file_size_review_warns_at_501_without_rejecting(self) -> None:
        tmp, root = self.make_repo()
        with tmp:
            baseline = mod.build_baseline(root)
            path = "crates/forge-clean/src/review.rs"
            write(root / path, "// source\n" * 500)
            self.assertEqual(mod.check_file_sizes(root, baseline), ([], []))
            write(root / path, "// source\n" * 501)
            errors, warnings = mod.check_file_sizes(root, baseline)
            self.assertEqual(errors, [])
            self.assertTrue(any("[file-size-review]" in warning and path in warning for warning in warnings))


class AgentRulesTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = pathlib.Path(self.tmp.name).resolve()
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        write(self.root / "AGENTS.md", "[guide](docs/guide.md)\n")
        write(self.root / "CLAUDE.md", "@AGENTS.md\n")
        write(self.root / "CONTRIBUTING.md", "# Workflow\n")
        write(self.root / "docs/guide.md", "[source](../src/module.ts#entry)\n")
        write(self.root / "src/module.ts", "export const entry = 1;\n")
        self.stage()

    def stage(self) -> None:
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def test_clean_worktree_has_complete_reference_graph(self) -> None:
        self.assertEqual(agent_rules.check_rules(self.root), [])

    def test_untracked_entrypoint_fails(self) -> None:
        subprocess.run(["git", "rm", "--cached", "-q", "AGENTS.md"], cwd=self.root, check=True)
        self.assertIn("tracked file: AGENTS.md", "\n".join(agent_rules.check_rules(self.root)))

    def test_nested_missing_reference_fails(self) -> None:
        (self.root / "src/module.ts").unlink()
        self.assertIn("docs/guide.md: reference must exist", "\n".join(agent_rules.check_rules(self.root)))

    def test_external_links_fragments_and_code_examples_are_ignored(self) -> None:
        write(self.root / "docs/guide.md", '[web](https://example.com) [heading](#example)\n'
              '\x60\x60\x60md\n[sample](missing.md)\n\x60\x60\x60\n')
        self.assertEqual(agent_rules.check_rules(self.root), [])

    def test_reference_outside_repository_fails(self) -> None:
        write(self.root / "docs/guide.md", "[outside](../../outside.md)\n")
        self.assertIn("leaves the repository", "\n".join(agent_rules.check_rules(self.root)))

    def test_claude_uses_single_shared_rules_source(self) -> None:
        write(self.root / "CLAUDE.md", "Independent instructions\n")
        self.assertIn("@AGENTS.md", "\n".join(agent_rules.check_rules(self.root)))

    def test_omp_context_requires_complete_rules(self) -> None:
        documents, _ = agent_rules.rule_files(self.root)
        with mock.patch.object(agent_rules.subprocess, "run", return_value=mock.Mock(stdout="truncated")):
            with self.assertRaisesRegex(ValueError, "complete repository AGENTS.md"):
                agent_rules.verify_omp(self.root, documents)
        rendered = f'<file path="{self.root / "AGENTS.md"}">\n{documents["AGENTS.md"]}\n</file>'
        with mock.patch.object(agent_rules.subprocess, "run", return_value=mock.Mock(stdout=rendered)):
            manifest = agent_rules.verify_omp(self.root, documents)
        self.assertEqual(set(manifest["files"]), set(documents))

    def test_omp_table_whitespace_is_normalized(self) -> None:
        documents = {"AGENTS.md": "| Rule | Check |\n| --- | --- |\n| Shared rules | Required |"}
        content = documents["AGENTS.md"].replace(" | ", "|")
        rendered = f'<file path="{self.root / "AGENTS.md"}">\n{content}\n</file>'
        with mock.patch.object(agent_rules.subprocess, "run", return_value=mock.Mock(stdout=rendered)):
            agent_rules.verify_omp(self.root, documents)

    def test_omp_ancestor_rules_cannot_substitute_project_rules(self) -> None:
        documents, _ = agent_rules.rule_files(self.root)
        rendered = f'<file path="/another/project/AGENTS.md">\n{documents["AGENTS.md"]}\n</file>'
        with mock.patch.object(agent_rules.subprocess, "run", return_value=mock.Mock(stdout=rendered)):
            with self.assertRaisesRegex(ValueError, "complete repository AGENTS.md"):
                agent_rules.verify_omp(self.root, documents)

    def test_omp_context_accepts_worktree_path_alias(self) -> None:
        alias = self.root / "alias"
        alias.symlink_to(self.root, target_is_directory=True)
        documents, _ = agent_rules.rule_files(self.root)
        rendered = f'<file path="{alias / "AGENTS.md"}">\n{documents["AGENTS.md"]}\n</file>'
        with mock.patch.object(agent_rules.subprocess, "run", return_value=mock.Mock(stdout=rendered)):
            agent_rules.verify_omp(self.root, documents)


if __name__ == "__main__":
    unittest.main()
