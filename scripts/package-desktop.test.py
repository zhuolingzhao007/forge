#!/usr/bin/env python3
"""Unit tests for scripts/package-desktop.py."""

from __future__ import annotations

import importlib.util
import hashlib
import plistlib
import stat
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.dont_write_bytecode = True

SCRIPT = Path(__file__).with_name("package-desktop.py")
spec = importlib.util.spec_from_file_location("package_desktop", SCRIPT)
assert spec and spec.loader
pkg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pkg)


class VersionTests(unittest.TestCase):
    def test_reads_real_workspace_version(self) -> None:
        root = Path(__file__).resolve().parents[1]
        version = pkg.workspace_version(root)
        self.assertRegex(version, r"^\d+\.\d+\.\d+")

    def test_tag_must_match_version(self) -> None:
        pkg.verify_tag("v0.1.0", "0.1.0")
        pkg.verify_tag("v0.1.0-rc.1", "0.1.0-rc.1")
        for bad_tag in ("0.1.0", "v0.2.0", "v0.1.0-rc.2", "release-0.1.0"):
            with self.assertRaises(ValueError, msg=bad_tag):
                pkg.verify_tag(bad_tag, "0.1.0")

    def test_find_app_bundle_rejects_missing_or_multiple(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            with self.assertRaises(ValueError):
                pkg.find_app_bundle(base / "missing")
            (base / "empty").mkdir()
            with self.assertRaises(ValueError):
                pkg.find_app_bundle(base / "empty")
            (base / "two" / "A.app").mkdir(parents=True)
            (base / "two" / "B.app").mkdir()
            with self.assertRaises(ValueError):
                pkg.find_app_bundle(base / "two")


def make_fake_inputs(root: Path, version: str = "0.1.0") -> tuple[Path, Path, Path, Path]:
    pkg_src = root / "raw-pkg"
    app = pkg_src / "Forge.app"
    exe = app / "Contents" / "MacOS" / "Forge"
    exe.parent.mkdir(parents=True)
    exe.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
    exe.chmod(0o755)
    plist = {"CFBundleExecutable": "Forge", "CFBundleShortVersionString": version}
    (app / "Contents" / "Info.plist").write_bytes(plistlib.dumps(plist))

    deploy = root / "deploy"
    (deploy / "dist").mkdir(parents=True)
    (deploy / "dist" / "main.js").write_text("export {};\n", encoding="utf-8")
    pi_dep = deploy / "node_modules" / "@mariozechner" / "pi-coding-agent"
    pi_dep.mkdir(parents=True)
    (pi_dep / "package.json").write_text("{}", encoding="utf-8")
    (deploy / "src").mkdir()
    (deploy / "src" / "main.ts").write_text("source", encoding="utf-8")
    (deploy / "test").mkdir()
    (deploy / "tsconfig.json").write_text("{}", encoding="utf-8")
    # Nested packages' own src/ directories are runtime code (e.g. debug/src/index.js) and must stay.
    nested_src = deploy / "node_modules" / "debug" / "src"
    nested_src.mkdir(parents=True)
    (nested_src / "index.js").write_text("module.exports = {};\n", encoding="utf-8")

    resources = root / "resources"
    (resources / "file-icons").mkdir(parents=True)
    (resources / "file-icons" / "material.json").write_text("{}", encoding="utf-8")

    license_file = root / "LICENSE"
    license_file.write_text("MIT\n", encoding="utf-8")
    return pkg_src, deploy, resources, license_file


class StageTests(unittest.TestCase):
    def test_stages_self_contained_signed_and_zipped_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pkg_src, deploy, resources, license_file = make_fake_inputs(root)
            out_dir = root / "dist"
            calls: list[list[str]] = []

            def fake_run(args: list[str], **kwargs) -> None:
                calls.append(args)
                if args[0] == "ditto":
                    pkg.run_cmd(args, **kwargs)

            zip_path, sha_path = pkg.stage_bundle(
                app_src=pkg.find_app_bundle(pkg_src),
                deploy_src=deploy,
                resources_src=resources,
                license_src=license_file,
                out_dir=out_dir,
                version="0.1.0",
                arch="arm64",
                sign=True,
                run=fake_run,
            )
            codesign_calls = [c for c in calls if c[0] == "codesign"]
            self.assertEqual(len(codesign_calls), 2)
            self.assertEqual(codesign_calls[0][:4], ["codesign", "--force", "--deep", "--sign"])
            self.assertEqual(zip_path.name, "forge-desktop-0.1.0-macos-arm64.zip")
            self.assertEqual(
                sha_path.read_text(encoding="utf-8"),
                f"{hashlib.sha256(zip_path.read_bytes()).hexdigest()}  {zip_path.name}\n",
            )

            with zipfile.ZipFile(zip_path) as zf:
                names = set(zf.namelist())
                self.assertIn("Forge.app/Contents/Resources/runtime/pi/dist/main.js", names)
                self.assertIn("Forge.app/Contents/Resources/runtime/pi/node_modules/debug/src/index.js", names)
                self.assertIn("Forge.app/Contents/Resources/resources/file-icons/material.json", names)
                self.assertNotIn("Forge.app/Contents/Resources/runtime/pi/src/main.ts", names)
                exe_info = zf.getinfo("Forge.app/Contents/MacOS/Forge")
                self.assertTrue(stat.S_IMODE(exe_info.external_attr >> 16) & stat.S_IXUSR)
            pkg.verify_bundle(out_dir / "Forge.app", "0.1.0")

    def test_rejects_missing_required_assets(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pkg_src, deploy, resources, license_file = make_fake_inputs(root)
            (deploy / "dist" / "main.js").unlink()
            with self.assertRaises(ValueError):
                pkg.stage_bundle(
                    app_src=pkg.find_app_bundle(pkg_src),
                    deploy_src=deploy,
                    resources_src=resources,
                    license_src=license_file,
                    out_dir=root / "dist",
                    version="0.1.0",
                    arch="arm64",
                    sign=False,
                    run=lambda *a, **k: None,
                )

    def test_strips_external_and_dangling_symlinks_but_keeps_internal_ones(self) -> None:
        import os

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pkg_src, deploy, resources, license_file = make_fake_inputs(root)
            # Internal relative symlink (like .pnpm package links) must survive.
            internal_target = deploy / "node_modules" / "@mariozechner" / "pi-coding-agent" / "index.js"
            internal_target.write_text("module.exports = {};\n", encoding="utf-8")
            os.symlink("index.js", internal_target.parent / "linked-index.js")
            # Broken symlink and absolute build-machine symlink must be stripped.
            os.symlink(str(root / "does-not-exist"), deploy / "dangling")
            os.symlink(str(Path("/usr/lib")), deploy / "external-dir")
            (deploy / "package.json").write_text("{}", encoding="utf-8")

            out_dir = root / "dist"
            pkg.stage_bundle(
                app_src=pkg.find_app_bundle(pkg_src),
                deploy_src=deploy,
                resources_src=resources,
                license_src=license_file,
                out_dir=out_dir,
                version="0.1.0",
                arch="arm64",
                sign=False,
                run=lambda args, **kw: (pkg.run_cmd(args, **kw) if args[0] != "codesign" else None),
            )
            pi_out = out_dir / "Forge.app" / "Contents" / "Resources" / "runtime" / "pi"
            self.assertTrue((pi_out / "node_modules" / "@mariozechner" / "pi-coding-agent" / "linked-index.js").is_symlink())
            self.assertFalse((pi_out / "dangling").exists())
            self.assertFalse((pi_out / "external-dir").is_symlink())

    def test_release_notes_include_install_and_gatekeeper_guidance(self) -> None:
        notes = pkg.build_release_notes("v0.1.0", "## What's Changed\n- feat: demo\n")
        self.assertNotIn("# v0.1.0\n", notes)
        self.assertIn("- feat: demo", notes)
        self.assertIn("xattr -dr com.apple.quarantine", notes)
        self.assertIn("Node.js", notes)
        self.assertIn("ad-hoc", notes)

    def test_find_pi_child_matches_exact_bundle_entry(self) -> None:
        entry = Path("/tmp/smoke-abc/Forge.app/Contents/Resources/runtime/pi/dist/main.js")
        out = (
            "100 1 /usr/sbin/cron\n"
            "101 100 /opt/homebrew/bin/node /tmp/other/runtime/pi/dist/main.js\n"
            f"102 100 /opt/homebrew/bin/node {entry}\n"
        )
        self.assertEqual(pkg.find_pi_child(out, entry), f"102 100 /opt/homebrew/bin/node {entry}")
        self.assertIsNone(pkg.find_pi_child("100 1 node other.js\n", entry))

    def test_pi_handshake_success_and_error(self) -> None:
        import subprocess

        ok_script = (
            "import sys, json\n"
            "for line in sys.stdin:\n"
            "    m = json.loads(line)\n"
            "    res = {'protocolVersion': '1.0'} if m['method'] == 'runtime.initialize' else {'ok': True, 'sessions': 0}\n"
            "    sys.stdout.write(json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'result': res}) + '\\n')\n"
            "    sys.stdout.flush()\n"
        )
        proc = subprocess.Popen(
            [sys.executable, "-u", "-c", ok_script],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        try:
            pkg.pi_handshake(proc, timeout_seconds=5.0)
        finally:
            proc.kill()
            proc.wait(timeout=5)
            proc.communicate(timeout=5)

        err_script = (
            "import sys, json\n"
            "for line in sys.stdin:\n"
            "    m = json.loads(line)\n"
            "    sys.stdout.write(json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'error': {'code': -1, 'message': 'bad'}}) + '\\n')\n"
            "    sys.stdout.flush()\n"
        )
        proc2 = subprocess.Popen(
            [sys.executable, "-u", "-c", err_script],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        try:
            with self.assertRaises(ValueError):
                pkg.pi_handshake(proc2, timeout_seconds=5.0)
        finally:
            proc2.kill()
            proc2.wait(timeout=5)
            proc2.communicate(timeout=5)


if __name__ == "__main__":
    unittest.main()
