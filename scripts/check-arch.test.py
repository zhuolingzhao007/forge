#!/usr/bin/env python3
"""Unit tests for scripts/check-arch.py (stdlib only, runs in <1s)."""

from __future__ import annotations

import importlib.util
import json
import pathlib
import sys
import tempfile
import unittest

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


if __name__ == "__main__":
    unittest.main()
