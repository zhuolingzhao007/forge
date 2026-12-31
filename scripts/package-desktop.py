#!/usr/bin/env python3
"""Stage and verify the macOS Forge desktop bundle for CI releases.

`nsh package` produces `Forge.app` with the native binary and compiled JS bundle.
This script embeds the production Pi runtime and `resources/` inside
`Contents/Resources/` so `Forge.app` is self-contained (movable to `/Applications`),
re-signs ad hoc after staging, verifies the bundle, and writes a zip + SHA256 file.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

INSTALL_NOTES_MD = """
## macOS 安装与运行说明

- 包格式：Apple Silicon（arm64）原生 `.app` ZIP，已内置 Pi 运行时和 `resources/`，**解压后是一个独立的 `Forge.app`，可直接移动到「应用程序」**。
- 运行依赖：macOS 14+，本机已安装 Node.js（推荐 24；Homebrew、`/usr/local/bin` 或 mise/volta/asdf 安装的位置均可自动找到）。
- 签名说明：CI 使用无证书的 ad-hoc 自签名（未经过 Apple Developer 公证）。首次打开如被 Gatekeeper 拦截，请右键 `Forge.app` →「打开」，或执行：

  ```bash
  xattr -dr com.apple.quarantine Forge.app
  ```

- 多代理文件隔离为可选项：未安装 LayerFS 时写任务直接作用于项目目录（无槽位隔离），需要隔离请在机器上安装 `layerfs`。
- 每个 ZIP 附带 `.sha256` 校验文件（`shasum -a 256 -c <文件>.sha256` 可校验）。
"""

VERSION_RE = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$")
BUNDLE_VERSION_KEY = "CFBundleShortVersionString"
REQUIRED_BUNDLE_FILES = (
    "Contents/Resources/runtime/pi/dist/main.js",
    "Contents/Resources/resources/file-icons/material.json",
    "Contents/Resources/LICENSE",
)


def run_cmd(args: list[str], **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(args, check=True, **kwargs)


def workspace_version(repo_root: Path) -> str:
    text = (repo_root / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r"(?m)^\[workspace\.package\]\s*\n(.*?)(?=^\[|\Z)", text, re.S)
    if not match:
        raise ValueError("Cargo.toml is missing [workspace.package]")
    ver_match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', match.group(1))
    if not ver_match or not VERSION_RE.match(ver_match.group(1)):
        raise ValueError("Cargo.toml [workspace.package] has no valid version")
    return ver_match.group(1)


def verify_tag(tag: str, version: str) -> None:
    if not tag.startswith("v") or tag[1:] != version:
        raise ValueError(
            f"Tag '{tag}' does not match Cargo.toml version '{version}'. "
            f"Expected tag 'v{version}' (bump [workspace.package] version first)."
        )


def find_app_bundle(package_dir: Path) -> Path:
    if not package_dir.is_dir():
        raise ValueError(f"Package directory does not exist: {package_dir}")
    apps = sorted(p for p in package_dir.iterdir() if p.is_dir() and p.suffix == ".app")
    if len(apps) != 1:
        raise ValueError(f"Expected exactly one .app in {package_dir}, found {len(apps)}: {apps}")
    return apps[0]


def verify_bundle(bundle: Path, version: str) -> None:
    plist_path = bundle / "Contents" / "Info.plist"
    if not plist_path.is_file():
        raise ValueError(f"Missing Info.plist in {bundle}")
    info = plistlib.loads(plist_path.read_bytes())
    exe_name = info.get("CFBundleExecutable")
    if not exe_name or not (bundle / "Contents" / "MacOS" / exe_name).is_file():
        raise ValueError(f"Missing CFBundleExecutable '{exe_name}' in {bundle}/Contents/MacOS")
    bundle_version = info.get(BUNDLE_VERSION_KEY)
    if str(bundle_version) != version:
        raise ValueError(f"Bundle {BUNDLE_VERSION_KEY} is {bundle_version!r}, expected {version!r}")
    for rel in REQUIRED_BUNDLE_FILES:
        if not (bundle / rel).is_file():
            raise ValueError(f"Bundle is missing required file: {rel}")
    pi_modules = bundle / "Contents" / "Resources" / "runtime" / "pi" / "node_modules" / "@mariozechner" / "pi-coding-agent"
    if not pi_modules.is_dir():
        raise ValueError(f"Bundle is missing production Pi dependencies: {pi_modules}")
    broken_links = [
        str(p.relative_to(bundle))
        for p in bundle.rglob("*")
        if p.is_symlink() and not os.path.exists(p)
    ]
    if broken_links:
        raise ValueError(f"Bundle contains dangling symlinks: {broken_links[:5]}")


def _strip_external_or_broken_links(root: Path) -> int:
    """Remove symlinks that point outside `root` or to a missing target.

    `pnpm deploy` leaves a workspace self-link (`@forge/pi-runtime`) pointing at an
    absolute path on the build machine. Such links break codesign and user machines.
    """
    root_real = root.resolve()
    removed = 0
    for p in sorted(root.rglob("*"), key=lambda x: len(x.parts), reverse=True):
        if not p.is_symlink():
            continue
        target = p.resolve()
        if not target.exists() or not target.is_relative_to(root_real):
            p.unlink()
            removed += 1
    return removed


def _zip_app(bundle: Path, zip_path: Path, run=run_cmd) -> None:
    if shutil.which("ditto"):
        run(["ditto", "-c", "-k", "--keepParent", bundle.name, zip_path.name], cwd=bundle.parent)
        return
    # Cross-platform fallback for non-macOS test environments; preserves unix modes and symlinks.
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for root, dirs, files in os.walk(bundle):
            root_path = Path(root)
            for d in dirs:
                p = root_path / d
                rel = p.relative_to(bundle.parent).as_posix()
                st = p.lstat()
                if stat.S_ISLNK(st.st_mode):
                    zi = zipfile.ZipInfo(rel + "/")
                    zi.external_attr = (stat.S_IFLNK | 0o755) << 16
                    zf.writestr(zi, os.readlink(p))
                else:
                    zi = zipfile.ZipInfo.from_file(p, rel + "/")
                    zf.writestr(zi, b"")
            for f in files:
                p = root_path / f
                rel = p.relative_to(bundle.parent).as_posix()
                st = p.lstat()
                zi = zipfile.ZipInfo(rel)
                if stat.S_ISLNK(st.st_mode):
                    zi.external_attr = (stat.S_IFLNK | 0o755) << 16
                    zf.writestr(zi, os.readlink(p))
                else:
                    zi.external_attr = (stat.S_IMODE(st.st_mode) | stat.S_IFREG) << 16
                    zf.writestr(zi, p.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)


def _sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def build_release_notes(tag: str, generated_body: str) -> str:
    return f"{generated_body.rstrip()}\n{INSTALL_NOTES_MD}"


def extract_zip(zip_path: Path, dest_dir: Path, run=run_cmd) -> Path:
    dest_dir.mkdir(parents=True, exist_ok=True)
    if shutil.which("ditto"):
        run(["ditto", "-x", "-k", str(zip_path), str(dest_dir)])
    else:
        with zipfile.ZipFile(zip_path) as zf:
            for info in zf.infolist():
                target = dest_dir / info.filename
                if info.is_dir():
                    target.mkdir(parents=True, exist_ok=True)
                    continue
                target.parent.mkdir(parents=True, exist_ok=True)
                mode = (info.external_attr >> 16) & 0xFFFF
                if stat.S_ISLNK(mode):
                    os.symlink(zf.read(info).decode("utf-8"), target)
                else:
                    target.write_bytes(zf.read(info))
                    if mode & 0o111:
                        target.chmod(mode & 0o777)
    apps = [p for p in dest_dir.iterdir() if p.is_dir() and p.suffix == ".app"]
    if len(apps) != 1:
        raise ValueError(f"Expected one .app after extracting {zip_path}, found {apps}")
    return apps[0]


def find_pi_child(ps_output: str, expected_entry: Path) -> str | None:
    needle = str(expected_entry)
    for line in ps_output.splitlines():
        if "node" in line and needle in line:
            return line.strip()
    return None


def pi_handshake(proc: subprocess.Popen, timeout_seconds: float = 20.0) -> None:
    """Send runtime.initialize and runtime.health over NDJSON stdio and verify replies."""
    import json
    import select

    assert proc.stdin is not None and proc.stdout is not None

    def call(req_id: str, method: str, params: dict) -> dict:
        payload = json.dumps({"jsonrpc": "2.0", "id": req_id, "method": method, "params": params}) + "\n"
        proc.stdin.write(payload.encode("utf-8"))
        proc.stdin.flush()
        deadline = time.monotonic() + timeout_seconds
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise ValueError(f"Timed out waiting for {method} response")
            ready, _, _ = select.select([proc.stdout], [], [], remaining)
            if not ready:
                raise ValueError(f"Timed out waiting for {method} response")
            line = proc.stdout.readline()
            if not line:
                raise ValueError(f"Pi runtime closed stdout during {method} (exit={proc.poll()})")
            try:
                msg = json.loads(line)
            except ValueError:
                continue
            if msg.get("id") == req_id:
                if "error" in msg:
                    raise ValueError(f"Pi {method} returned error: {msg['error']}")
                result = msg.get("result")
                if not isinstance(result, dict):
                    raise ValueError(f"Pi {method} returned non-object result: {msg}")
                return result

    call(
        "smoke-init",
        "runtime.initialize",
        {"protocolVersion": "1.0", "client": "forge", "clientVersion": "package-smoke"},
    )
    health = call("smoke-health", "runtime.health", {})
    if health.get("ok") is not True:
        raise ValueError(f"Pi runtime.health did not report ok: {health}")


def _ps_snapshot(run=run_cmd) -> str:
    out = subprocess.run(["ps", "-Ao", "pid=,ppid=,args="], check=True, capture_output=True, text=True).stdout
    return out


def _terminate_tree(root_pid: int, ps_output: str) -> None:
    children: dict[int, list[int]] = {}
    for line in ps_output.splitlines():
        parts = line.strip().split(None, 2)
        if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
            children.setdefault(int(parts[1]), []).append(int(parts[0]))
    stack = [root_pid]
    pids = []
    while stack:
        cur = stack.pop()
        pids.append(cur)
        stack.extend(children.get(cur, []))
    for pid in reversed(pids):
        try:
            os.kill(pid, 15)
        except ProcessLookupError:
            pass
    time.sleep(1)
    for pid in reversed(pids):
        try:
            os.kill(pid, 9)
        except ProcessLookupError:
            pass


def smoke_test_zip(zip_path: Path, timeout_seconds: float = 45.0, run=run_cmd) -> str:
    if not zip_path.is_file():
        raise ValueError(f"ZIP not found for smoke test: {zip_path}")
    # Verify SHA256 sidecar next to zip if present.
    sha_path = Path(str(zip_path) + ".sha256")
    if sha_path.is_file():
        expected_hash = sha_path.read_text(encoding="utf-8").split()[0]
        actual = _sha256(zip_path)
        if actual != expected_hash:
            raise ValueError(f"SHA256 mismatch for {zip_path.name}: {actual} != {expected_hash}")

    with tempfile.TemporaryDirectory(prefix="forge-smoke-") as tmp:
        tmp_path = Path(tmp)
        bundle = extract_zip(zip_path, tmp_path / "unzipped", run=run)
        info = plistlib.loads((bundle / "Contents" / "Info.plist").read_bytes())
        exe = bundle / "Contents" / "MacOS" / info["CFBundleExecutable"]
        data_dir = tmp_path / "data"
        home_dir = tmp_path / "home"
        home_dir.mkdir(parents=True)
        pi_dir = bundle / "Contents" / "Resources" / "runtime" / "pi"
        expected_pi_entry = pi_dir / "dist" / "main.js"

        # Phase 1: the packaged native app itself boots and initializes its SQLite store.
        env = {
            "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
            "HOME": str(home_dir),
            "FORGE_DATA_DIR": str(data_dir),
            "LANG": "en_US.UTF-8",
        }
        proc = subprocess.Popen([str(exe)], cwd=str(tmp_path), env=env)
        try:
            deadline = time.monotonic() + timeout_seconds
            while time.monotonic() < deadline and not (data_dir / "forge.db").is_file():
                if proc.poll() is not None:
                    raise ValueError(f"Packaged app exited during startup with code {proc.returncode}")
                time.sleep(1.0)
            if not (data_dir / "forge.db").is_file():
                raise ValueError(f"Packaged app did not create forge.db within {timeout_seconds}s")
            if proc.poll() is not None:
                raise ValueError(f"Packaged app exited during startup with code {proc.returncode}")
        finally:
            try:
                snapshot = _ps_snapshot()
            except Exception:
                snapshot = ""
            _terminate_tree(proc.pid, snapshot)

        # Phase 2: the Pi runtime embedded inside this .app starts and completes the RPC handshake
        # under a minimal Finder-like environment (no shell PATH or API keys needed).
        node_bin = shutil.which("node")
        if not node_bin:
            for candidate in (
                "/opt/homebrew/bin/node",
                "/usr/local/bin/node",
            ):
                if os.path.isfile(candidate):
                    node_bin = candidate
                    break
        if not node_bin:
            raise ValueError("Node.js binary not found to smoke test embedded Pi runtime")
        pi_env = {
            "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
            "HOME": str(home_dir),
            "PI_CODING_AGENT_DIR": str(tmp_path / "pi-agent"),
        }
        pi_proc = subprocess.Popen(
            [node_bin, str(expected_pi_entry)],
            cwd=str(pi_dir),
            env=pi_env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            pi_handshake(pi_proc, timeout_seconds=20.0)
        except ValueError as exc:
            stderr_tail = b""
            if pi_proc.stderr is not None and pi_proc.poll() is not None:
                stderr_tail = pi_proc.stderr.read()[-2000:]
            raise ValueError(f"{exc}; stderr={stderr_tail.decode('utf-8', errors='replace')}") from exc
        finally:
            try:
                snapshot = _ps_snapshot()
            except Exception:
                snapshot = ""
            _terminate_tree(pi_proc.pid, snapshot)
        return f"Pi handshake ok ({expected_pi_entry})"


def deploy_pi_runtime(repo_root: Path, dest_dir: Path, run=run_cmd) -> None:
    run(
        ["pnpm", "--filter", "@forge/pi-runtime", "deploy", "--prod", "--legacy", str(dest_dir)],
        cwd=repo_root,
    )


def stage_bundle(
    app_src: Path,
    deploy_src: Path,
    resources_src: Path,
    license_src: Path,
    out_dir: Path,
    version: str,
    arch: str,
    sign: bool = False,
    run=run_cmd,
) -> tuple[Path, Path]:
    if not VERSION_RE.match(version):
        raise ValueError(f"Invalid version: {version!r}")
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle = out_dir / app_src.name
    if bundle.exists():
        shutil.rmtree(bundle)
    shutil.copytree(app_src, bundle, symlinks=True)

    contents_res = bundle / "Contents" / "Resources"
    contents_res.mkdir(parents=True, exist_ok=True)
    pi_dest = contents_res / "runtime" / "pi"
    if pi_dest.exists():
        shutil.rmtree(pi_dest)
    pi_dest.parent.mkdir(parents=True, exist_ok=True)
    deploy_root = deploy_src.resolve()

    def _ignore_deploy_root(directory: str, names: list[str]) -> set[str]:
        if Path(directory).resolve() == deploy_root:
            return {"src", "test", "tsconfig.json"} & set(names)
        return set()

    shutil.copytree(deploy_src, pi_dest, symlinks=True, ignore=_ignore_deploy_root)
    _strip_external_or_broken_links(pi_dest)

    res_dest = contents_res / "resources"
    if res_dest.exists():
        shutil.rmtree(res_dest)
    shutil.copytree(resources_src, res_dest, symlinks=True)
    shutil.copy2(license_src, contents_res / "LICENSE")

    verify_bundle(bundle, version)

    if sign:
        run(["codesign", "--force", "--deep", "--sign", "-", str(bundle)])
        run(["codesign", "--verify", "--deep", "--strict", str(bundle)])

    zip_path = out_dir / f"forge-desktop-{version}-macos-{arch}.zip"
    if zip_path.exists():
        zip_path.unlink()
    _zip_app(bundle, zip_path, run=run)

    sha_path = Path(str(zip_path) + ".sha256")
    sha_path.write_text(f"{_sha256(zip_path)}  {zip_path.name}\n", encoding="utf-8")
    return zip_path, sha_path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)

    v_p = sub.add_parser("check-version", help="Print Cargo version and optionally verify tag match")
    v_p.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parents[1])
    v_p.add_argument("--tag", default=None)

    s_p = sub.add_parser("stage", help="Stage self-contained Forge.app into a zip + sha256")
    s_p.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parents[1])
    s_p.add_argument("--package-dir", type=Path, required=True)
    s_p.add_argument("--out-dir", type=Path, required=True)
    s_p.add_argument("--version", default=None)
    s_p.add_argument("--arch", default="arm64")
    s_p.add_argument("--no-sign", action="store_true")

    sm_p = sub.add_parser("smoke", help="Extract staged ZIP and verify app + bundled Pi runtime start")
    sm_p.add_argument("--out-dir", type=Path, required=True)
    sm_p.add_argument("--timeout", type=float, default=45.0)

    rn_p = sub.add_parser("release-notes", help="Write GitHub release notes with install instructions")
    rn_p.add_argument("--tag", required=True)
    rn_p.add_argument("--output", type=Path, required=True)

    args = parser.parse_args()
    try:
        if args.cmd == "release-notes":
            body = run_cmd(
                [
                    "gh", "api",
                    f"repos/{os.environ.get('GITHUB_REPOSITORY', 'zhuolingzhao007/forge')}/releases/generate-notes",
                    "-f", f"tag_name={args.tag}", "--jq", ".body",
                ],
                capture_output=True,
                text=True,
            ).stdout
            args.output.write_text(build_release_notes(args.tag, body), encoding="utf-8")
            return
        if args.cmd == "smoke":
            zips = sorted(args.out_dir.glob("forge-desktop-*.zip"))
            if len(zips) != 1:
                raise ValueError(f"Expected one forge-desktop-*.zip in {args.out_dir}, found {zips}")
            line = smoke_test_zip(zips[0], timeout_seconds=args.timeout)
            print(f"Smoke test passed: app and bundled Pi runtime started ({line[:160]})")
            return
        version = workspace_version(args.repo_root)
        if args.cmd == "check-version":
            if args.tag is not None:
                verify_tag(args.tag, version)
            print(version)
            return
        target_version = args.version or version
        verify_tag(f"v{target_version}", version)
        app_src = find_app_bundle(args.package_dir)
        sign = sys.platform == "darwin" and not args.no_sign
        with tempfile.TemporaryDirectory(prefix="forge-pi-deploy-") as tmp:
            deploy_dir = Path(tmp) / "pi"
            deploy_pi_runtime(args.repo_root, deploy_dir)
            zip_path, sha_path = stage_bundle(
                app_src=app_src,
                deploy_src=deploy_dir,
                resources_src=args.repo_root / "resources",
                license_src=args.repo_root / "LICENSE",
                out_dir=args.out_dir,
                version=target_version,
                arch=args.arch,
                sign=sign,
            )
        size_mb = zip_path.stat().st_size / (1024 * 1024)
        print(f"Staged {zip_path} ({size_mb:.1f} MB), checksum {sha_path}")
    except (ValueError, subprocess.CalledProcessError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
